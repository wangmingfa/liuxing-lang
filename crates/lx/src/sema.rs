//! 语义分析 M2：名字解析 + 类型检查 + 移动/复制语义 + 闭包捕获判定。
//!
//! 覆盖 SPEC §4（类型与复制类别）、§5.1（移动）、§4.2（fn / fn mut）、§4.3（方法解析）。
//! **未覆盖**：NLL 借用区间推断（借用目前只在语句内独占，见 README「已知限制」）。

use crate::ast::*;
use crate::diagnostics::{Diag, Span};
use std::collections::{HashMap, HashSet, VecDeque};

// ---------------------------------------------------------------------------
// 类型
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntTy {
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
}

impl IntTy {
    fn from_name(s: &str) -> Option<IntTy> {
        Some(match s {
            "i8" => IntTy::I8,
            "i16" => IntTy::I16,
            "i32" => IntTy::I32,
            "i64" => IntTy::I64,
            "isize" => IntTy::Isize,
            "u8" => IntTy::U8,
            "u16" => IntTy::U16,
            "u32" => IntTy::U32,
            "u64" => IntTy::U64,
            "usize" => IntTy::Usize,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            IntTy::I8 => "i8",
            IntTy::I16 => "i16",
            IntTy::I32 => "i32",
            IntTy::I64 => "i64",
            IntTy::Isize => "isize",
            IntTy::U8 => "u8",
            IntTy::U16 => "u16",
            IntTy::U32 => "u32",
            IntTy::U64 => "u64",
            IntTy::Usize => "usize",
        }
    }

    fn is_signed(self) -> bool {
        matches!(
            self,
            IntTy::I8 | IntTy::I16 | IntTy::I32 | IntTy::I64 | IntTy::Isize
        )
    }

    /// 位宽。`isize`/`usize` 按目标平台 64 位算（v0 只支持 64 位目标，
    /// 与 codegen 侧落成 `int64_t` 一致）。
    fn width(self) -> u32 {
        match self {
            IntTy::I8 | IntTy::U8 => 8,
            IntTy::I16 | IntTy::U16 => 16,
            IntTy::I32 | IntTy::U32 => 32,
            IntTy::I64 | IntTy::Isize | IntTy::U64 | IntTy::Usize => 64,
        }
    }

    /// 字面量允许的取值范围（两端包含）。`isize`/`usize` 按目标平台 64 位算
    /// （v0 只支持 64 位目标，与 codegen 侧落成 `int64_t` 一致）。
    fn range(self) -> (i128, i128) {
        match self {
            IntTy::I8 => (-128, 127),
            IntTy::I16 => (-32_768, 32_767),
            IntTy::I32 => (-2_147_483_648, 2_147_483_647),
            IntTy::I64 | IntTy::Isize => (i64::MIN as i128, i64::MAX as i128),
            IntTy::U8 => (0, 255),
            IntTy::U16 => (0, 65_535),
            IntTy::U32 => (0, 4_294_967_295),
            IntTy::U64 | IntTy::Usize => (0, u64::MAX as i128),
        }
    }
}

/// 把整数字面量原文解析成数值：支持 `0x`/`0o`/`0b` 前缀与 `_` 分隔。
/// 解析不了（超长）就返回 None，范围检查静默跳过——形态本身已经由词法管住。
fn parse_int_literal(raw: &str) -> Option<i128> {
    let s = raw.replace('_', "");
    let (radix, body) = if let Some(r) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        (16, r)
    } else if let Some(r) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
        (8, r)
    } else if let Some(r) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        (2, r)
    } else {
        (10, s.as_str())
    };
    i128::from_str_radix(body, radix).ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatTy {
    F32,
    F64,
}

impl FloatTy {
    fn name(self) -> &'static str {
        match self {
            FloatTy::F32 => "f32",
            FloatTy::F64 => "f64",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Unit,
    Never,
    Bool,
    Char,
    Int(IntTy),
    Float(FloatTy),
    Str,
    /// 名义类型：struct / enum / 泛型实参化的内建容器（`Vec`、`Range`、`Option`、`Result`）
    Named {
        name: String,
        args: Vec<Ty>,
    },
    Ref {
        mutable: bool,
        inner: Box<Ty>,
    },
    /// FFI 指针/句柄（FFI 稿 v1.2 P8）：不透明、不可解引用、不可算术、不 Copy、不 share。
    /// 语法层复用泛型路径 `Ptr<T>`（parser 零改动），`T` 只作类型标记，C 侧统一 `void*`。
    Ptr(Box<Ty>),
    Array(Box<Ty>, usize),
    Slice(Box<Ty>),
    Tuple(Vec<Ty>),
    Fn {
        is_mut: bool,
        params: Vec<Ty>,
        ret: Box<Ty>,
    },
    /// 泛型参数占位（仅在检查泛型签名时出现）
    Param(String),
    /// 关联类型投影（`T::Item` / 约束上下文中的 `Self::Item`）：单态化前保持符号形式，
    /// 调用点把 `param` 替换成具体类型后按该类型的 trait impl 解析成实际类型。
    Projection {
        param: Box<Ty>,
        trait_name: String,
        assoc: String,
    },
    /// §16.2 匿名 Future：`async fn` 的调用结果。用户不能命名（E0401 的
    /// 类型位限制由「无法写出」保证），只能在表达式位置被 `.await` 消费。
    Future(Box<Ty>),
    /// `dyn Trait`（借用胖指针里的 trait object；`bindings` 是已解析的关联类型绑定）
    Dyn {
        trait_name: String,
        /// trait 泛型实参（与 `trait_name` 里 `<...>` 对应）；非泛型 trait 为空
        trait_args: Vec<Ty>,
        bindings: Vec<(String, Ty)>,
        /// 成员列表：单 trait 时 `[(trait_name, trait_args)]`；多 trait 交集时按规范化顺序
        /// 保存每个成员 trait 键及其泛型实参（用于 AST 还原与诊断展示）。
        parts: Vec<(String, Vec<Ty>)>,
    },
    Error,
}

/// M8：内建挂起源名单——真挂起传染与 await 判定都以此为种子。
/// codegen 侧有一份同名名单（`compute_suspending`），
/// 两边不一致时 LX0251 fail loud。
pub(crate) fn is_suspend_origin(name: &str) -> bool {
    matches!(
        name,
        "yield_now"
            | "sleep"
            | "with_timeout"
            | "race"
            | "net_async_connect"
            | "net_async_send_all"
            | "net_async_recv"
            | "net_async_accept"
            | "net_async_recv_until"
            | "net_async_recv_exact"
            | "net_async_recv_all"
            | "net_async_recv_body"
            | "net_async_tls_connect"
            | "net_async_tls_connect_with"
            | "net_async_tls_accept_fd"
            | "net_async_h2_request"
            | "net_async_h2_request_unix"
            | "net_async_udp_bind"
            | "net_async_udp_connect"
            | "net_async_udp_send"
            | "net_async_udp_send_to"
            | "net_async_udp_recv"
            | "net_async_udp_recv_from"
            | "net_async_unix_connect"
            | "net_async_unix_accept"
            | "net_async_unix_dgram_send"
            | "net_async_unix_dgram_send_to"
            | "net_async_unix_dgram_recv"
            | "net_async_unix_dgram_recv_from"
            | "net_async_unix_recv_cred"
            | "net_async_unix_dgram_recv_cred"
            | "net_async_unix_send_with_fd"
            | "net_async_unix_recv_with_fd"
            | "net_async_unix_dgram_send_with_fd"
            | "net_async_unix_dgram_send_to_with_fd"
            | "net_async_unix_dgram_recv_with_fd"
    ) || name == HANDLE_AWAIT_ORIGIN
        || name == METHOD_AWAIT_ORIGIN
}

/// M10：句柄 `.await` 的伪挂起源标记（与 codegen 侧同名常量一致；不是合法
/// 标识符，不会和函数名撞）。只在「顶层语句位置 await 了句柄」时进 await 边。
pub(crate) const HANDLE_AWAIT_ORIGIN: &str = "lx@handle-await";
/// 异步方法调用 `.await` 的伪挂起源标记（异步方法统一按状态机形态编译）
pub(crate) const METHOD_AWAIT_ORIGIN: &str = "lx@method-await";

impl Default for Ty {
    fn default() -> Ty {
        Ty::Unit
    }
}

impl Ty {
    fn named(name: &str) -> Ty {
        Ty::Named {
            name: name.to_string(),
            args: Vec::new(),
        }
    }

    fn is_error(&self) -> bool {
        matches!(self, Ty::Error)
    }

    /// 是否含未替换的泛型参数。这类类型的复制性在单态化前未知，
    /// 不能据此断言「不能从借用里移出」（§7.4 的判定要留到实例化）。
    fn has_param(&self) -> bool {
        match self {
            Ty::Param(_) => true,
            Ty::Projection { param, .. } => param.has_param(),
            Ty::Named { args, .. } => args.iter().any(|a| a.has_param()),
            Ty::Ref { inner, .. } | Ty::Ptr(inner) | Ty::Array(inner, _) | Ty::Slice(inner) => {
                inner.has_param()
            }
            Ty::Tuple(items) => items.iter().any(|i| i.has_param()),
            Ty::Fn { params, ret, .. } => params.iter().any(|p| p.has_param()) || ret.has_param(),
            Ty::Future(inner) => inner.has_param(),
            Ty::Dyn {
                trait_args,
                bindings,
                parts,
                ..
            } => {
                trait_args.iter().any(|t| t.has_param())
                    || bindings.iter().any(|(_, t)| t.has_param())
                    || parts.iter().any(|(_, ps)| ps.iter().any(|t| t.has_param()))
            }
            _ => false,
        }
    }

    fn render(&self) -> String {
        match self {
            Ty::Unit => "()".into(),
            Ty::Never => "!".into(),
            Ty::Bool => "bool".into(),
            Ty::Char => "char".into(),
            Ty::Int(k) => k.name().into(),
            Ty::Float(k) => k.name().into(),
            Ty::Str => "str".into(),
            Ty::Named { name, args } if name == "Option" && args.len() == 1 => {
                let inner = args[0].render();
                let paren = matches!(args[0], Ty::Ref { .. } | Ty::Fn { .. } | Ty::Dyn { .. })
                    || matches!(&args[0], Ty::Named { name, .. } if name == "Option");
                if paren {
                    format!("({inner})?")
                } else {
                    format!("{inner}?")
                }
            }
            Ty::Named { name, args } => {
                if args.is_empty() {
                    name.clone()
                } else {
                    let inner: Vec<String> = args.iter().map(|t| t.render()).collect();
                    format!("{name}<{}>", inner.join(", "))
                }
            }
            Ty::Ref { mutable, inner } => {
                if *mutable {
                    format!("&mut {}", inner.render())
                } else {
                    format!("&{}", inner.render())
                }
            }
            Ty::Ptr(inner) => format!("Ptr<{}>", inner.render()),
            Ty::Array(e, n) => format!("[{}; {}]", e.render(), n),
            Ty::Slice(e) => format!("[{}]", e.render()),
            Ty::Tuple(items) => {
                let inner: Vec<String> = items.iter().map(|t| t.render()).collect();
                format!("({})", inner.join(", "))
            }
            Ty::Fn {
                is_mut,
                params,
                ret,
            } => {
                let inner: Vec<String> = params.iter().map(|t| t.render()).collect();
                format!(
                    "fn{}({}): {}",
                    if *is_mut { " mut" } else { "" },
                    inner.join(", "),
                    ret.render()
                )
            }
            Ty::Future(inner) => format!("Future<Output = {}>", inner.render()),
            Ty::Dyn {
                trait_name,
                bindings,
                ..
            } => {
                let base = trait_name.split('<').next().unwrap_or(trait_name);
                let mut parts: Vec<String> = Vec::new();
                if let Some(rest) = trait_name.strip_prefix(base) {
                    if let Some(inner) = rest.strip_prefix('<').and_then(|r| r.strip_suffix('>')) {
                        if !inner.is_empty() {
                            parts.push(inner.to_string());
                        }
                    }
                }
                parts.extend(
                    bindings
                        .iter()
                        .map(|(n, t)| format!("{n} = {}", t.render())),
                );
                if parts.is_empty() {
                    format!("dyn {base}")
                } else {
                    format!("dyn {base}<{}>", parts.join(", "))
                }
            }
            Ty::Param(p) => p.clone(),
            Ty::Projection {
                param,
                trait_name: _,
                assoc,
            } => format!("{}::{assoc}", param.render()),
            Ty::Error => "<错误>".into(),
        }
    }
}

/// SPEC §4.1 的四类复制类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Copy,
    Share,
    Move,
    Unique,
}

impl Class {
    fn is_copy(self) -> bool {
        matches!(self, Class::Copy | Class::Share)
    }

    fn name(self) -> &'static str {
        match self {
            Class::Copy => "Copy",
            Class::Share => "Share",
            Class::Move => "Move",
            Class::Unique => "Unique",
        }
    }
}

// ---------------------------------------------------------------------------
// 符号表
// ---------------------------------------------------------------------------

/// M7：await 站点记录（E0408 / E0409 的后检查数据）
#[derive(Clone, Debug)]
struct AwaitSite {
    /// 内层 callee 名：`yield_now` 内建或 async fn 名（fn 值调用为 None，
    /// 保守按非挂起处理——见 §17.17.5 边界）
    callee: Option<String>,
    /// 是否处于挂起允许位置（let 初始化 / 表达式语句树根）
    stmt_site: bool,
    /// 是否在嵌套块内（while/loop/for/if/match 体内，或非语句位置的
    /// `task_group` 块内）——M7 状态机只切分顶层语句位置，嵌套位置的挂起
    /// 点无法恢复，与表达式中间同罪（E0408）
    nested: bool,
    /// 当前任务体种类（0=spawn / 1=spawn_thread / 2=spawn_blocking）；None =
    /// 不在任务体内
    task_kind: Option<u8>,
    span: Span,
}

#[derive(Clone, Debug, Default)]
struct FnInfo {
    generics: Vec<String>,
    /// 泛型参数名 -> 声明的 trait 约束
    bounds: Vec<(String, Vec<String>)>,
    params: Vec<Ty>,
    /// 形参名（与 `params` 同长；`self` 槽为 `None`），命名实参按它匹配
    param_names: Vec<Option<String>>,
    /// 形参是否带 `~`（命名参数，P2=B）
    param_labels: Vec<bool>,
    /// 形参默认值表达式（与 `params` 同长）
    param_defaults: Vec<Option<Expr>>,
    ret: Ty,
    /// 闭包/函数值：无捕获闭包与普通函数都是 `fn`
    span: Span,
    /// `blocking fn`（§17.5）：drop 内调用报 E0214
    is_blocking: bool,
    /// `async fn`（§16）：调用产出匿名 Future
    is_async: bool,
    /// `extern fn`（FFI 稿 v1.2）：外部 C 函数声明
    is_extern: bool,
    /// FFI 元数据（仅 extern fn；非 extern 为 None）
    ffi: Option<FfiInfo>,
}

/// `extern fn` 的 ABI 元数据（FFI 稿 v1.2 阶段 1/2，代码生成与调用检查共用）。
#[derive(Clone, Debug, Default)]
struct FfiInfo {
    /// C 符号名（缺省为 lx 函数名；模块前缀不进符号名，P13）
    symbol: String,
    /// 每个形参的 ABI 方式，与 `FnInfo::params` 同长
    kinds: Vec<FfiKind>,
    /// `extern fn f(a: i32, ...)`：C 变参声明
    is_variadic: bool,
}

/// 单个 FFI 形参的传递方式（FFI 稿 v1.2 §3.2 / §4 / §5.1）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FfiKind {
    /// 标量 / 纯标量 struct：按值直接传
    Value,
    /// `borrow` 标注的 `str` / `&str`：拆成 `const char*, int64_t` 两段（P4 方案 B）
    BorrowStr,
    /// `borrow` 标注的 `Ptr<T>`：只读传递，不移动
    BorrowPtr,
    /// `owned` 标注的 `Ptr<T>`：所有权移交 C 侧，按已移动处理（P10）
    OwnedPtr,
    /// 阶段 8：`borrow` 标注的 `Vec<T>`：展开为 `T *data, int64_t len`，不移动容器
    BorrowVec,
    /// RawBuf 稿阶段 C：`borrow` 标注的 `RawBuf<T>`：展开为 `T *data, int64_t len`，
    /// 不移动、不调 `lx_gc_keep`（malloc 地址稳定、非 GC 堆）
    BorrowRawBuf,
    /// 阶段 9：`borrow` 标注的 `&[T]` / `&mut [T]`：展开为 `const T*`/`T* + int64_t len`
    BorrowSlice,
    /// 阶段 3：`extern fn` 形参位置写 `fn(...)`，按 C 函数指针传递（只接受裸函数名）
    Callback,
}

#[derive(Clone, Debug, Default)]
struct MethodInfo {
    /// 方法自己声明的类型参数（`fn f<U>`）
    own_generics: Vec<String>,
    /// 来自 `impl Pair<T>` 目标类型的参数
    target_generics: Vec<String>,
    bounds: Vec<(String, Vec<String>)>,
    /// `impl<T: Ord> Vec<T>` 在 impl 头上声明的约束，调用点按接收者实参校验
    target_bounds: Vec<(String, Vec<String>)>,
    self_kind: Option<SelfKind>,
    params: Vec<Ty>,
    /// 形参名（与 `params` 同长）
    param_names: Vec<Option<String>>,
    /// 形参是否带 `~`
    param_labels: Vec<bool>,
    /// 形参默认值表达式（与 `params` 同长）
    param_defaults: Vec<Option<Expr>>,
    ret: Ty,
    span: Span,
    /// `blocking fn`（§17.5）：drop 内调用报 E0214
    is_blocking: bool,
    /// `async fn` 方法：返回 `Future<ret>`
    is_async: bool,
    /// 来自编译器预置的 `core` 模块（§6.19）：用户 impl 可以同名覆盖它
    from_core: bool,
}

#[derive(Clone, Debug, Default)]
struct StructInfo {
    generics: Vec<String>,
    fields: Vec<(String, Ty)>,
    /// 与 `fields` 平行：字段默认值（P14=B），struct 字面量缺该字段时注入。
    field_defaults: Vec<Option<Box<Expr>>>,
    is_copy: bool,
    span: Span,
}

#[derive(Clone, Debug)]
enum VarFields {
    Unit,
    Tuple(Vec<Ty>),
    Struct(Vec<(String, Ty)>),
}

#[derive(Clone, Debug, Default)]
struct EnumInfo {
    generics: Vec<String>,
    variants: Vec<(String, VarFields)>,
    is_copy: bool,
    span: Span,
}

/// 函数类型别名 `type Name = fn(...)`：登记语法形式，展开成 `Ty` 后缓存。
#[derive(Clone, Debug)]
struct AliasInfo {
    ty: Type,
    /// 定义所在模块：展开体内未限定类型名时按定义处模块解析（调用点可能在别的模块）
    module: Vec<String>,
    span: Span,
    /// 泛型参数名（`type Text[T] = Widget[T]`）；空 = 非泛型（函数类型别名）
    generics: Vec<String>,
}

#[derive(Clone, Debug)]
struct Local {
    ty: Ty,
    mutable: bool,
    /// 是否来自借用数据的模式绑定（只可读、不可移动）
    borrowed: bool,
    /// 已移出的相对路径：`[]` 表示整体，`["x"]` 表示只移出字段 x（SPEC §5.1 第 3 条）
    moved: Vec<Vec<String>>,
    moved_span: Span,
    decl_depth: usize,
    decl_span: Span,
    /// 类型实现了 `MustClose`：离开作用域前应 `close()`（§6.7）
    must_close: bool,
    /// 已 `close()`（显式调用或 `defer` 注册）
    closed_span: Option<Span>,
    /// 被 `defer` 捕获的位置；捕获后 move 出作用域报 `E0310`（§6.5）
    deferred_span: Option<Span>,
    /// 被闭包捕获的位置：值会被提升到托管堆，作用域退出不跑 `drop()`（W0111）
    captured_span: Option<Span>,
}

impl Local {
    /// 前端缓存命中时占位：保证后续函数分配到新的局部下标，不会与缓存借用日志里的
    /// 旧局部下标撞号；缓存局部本身不再参与后续检查。
    fn placeholder() -> Local {
        Local {
            ty: Ty::Error,
            mutable: false,
            borrowed: false,
            moved: Vec::new(),
            moved_span: Span::default(),
            decl_depth: 0,
            decl_span: Span::default(),
            must_close: false,
            closed_span: None,
            deferred_span: None,
            captured_span: None,
        }
    }
}

/// 一次位置访问（用于借用冲突的后置判定）
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AccessKind {
    Read,
    Write,
    Move,
}

#[derive(Clone, Debug)]
struct Access {
    point: usize,
    local: usize,
    path: Vec<String>,
    kind: AccessKind,
    /// 闭包嵌套深度：0 为函数体，外层借用不与闭包体内部访问配对
    region: usize,
    span: Span,
}

#[derive(Clone, Debug)]
struct Borr {
    local: usize,
    path: Vec<String>,
    mutable: bool,
    start: usize,
    /// 由最后一个使用点决定（NLL），`escaped` 时延伸到函数末尾
    end: usize,
    escaped: bool,
    /// 方法返回引用时登记的借用：一旦被 `let` 绑成具名变量，就按逃逸处理
    /// （NLL 追不到经 `match` 解构、解引用转手后的最后一次使用）
    escape_on_bind: bool,
    /// 借用至少存活到创建语句结束（同语句内的其它访问也算冲突）
    min_end: usize,
    /// 持有该借用的引用型局部（let 绑定后登记）
    carriers: Vec<usize>,
    span: Span,
    region: usize,
    /// 创建时的词法作用域深度：语句末尾的拉伸只在同一深度生效
    scope: usize,
}

#[derive(Clone, Default)]
struct Frame {
    base_depth: usize,
    /// (局部变量下标, 是否被可变使用)
    captures: Vec<(usize, bool)>,
}

/// 循环上下文：只有 `loop` 表达式（`is_value`）能接收带值的 `break`，
/// `ty` 累积首个（或期望的）break 值类型，供后续分支一致性检查。
#[derive(Clone)]
struct BreakTarget {
    is_value: bool,
    ty: Option<Ty>,
}

/// 局部量符号信息（供 LSP 定义跳转 / hover 用）。与 `locals` 下标一一对应。
#[derive(Clone, Debug)]
pub struct LocalSym {
    pub name: String,
    /// 声明（或模式绑定）处名字的 span
    pub decl_span: Span,
    /// 声明处的类型（已渲染）
    pub ty: String,
}

/// 一次 `check_with_locals` 的副产物：局部量声明表 + 引用表。
/// 引用表的 span 是光标所在标识符，值是 `locals` / `local_syms` 的下标。
#[derive(Clone, Debug, Default)]
pub struct LocalSyms {
    pub defs: Vec<LocalSym>,
    pub refs: Vec<(Span, usize)>,
}

#[derive(Clone)]
pub struct Checker {
    diags: Vec<Diag>,
    /// 命名实参归一的结果：调用点 span.start -> 按声明顺序排好、已补默认值的实参。
    /// `check_and_lower` 按这张表改写 AST；只读 `check` 直接忽略。
    lowered: HashMap<crate::lower::LowerKey, crate::lower::Lowered>,
    /// 泛型函数作值的候选局部：局部下标 -> (泛型参数名, `let` 语句 span)。
    /// 调用点从实参反推具体类型后，回填一条 `let` 类型标注（`inferred_let_types`）。
    fn_value_generics: HashMap<usize, (Vec<String>, Span)>,
    /// 反推得到的 `let` 类型标注：`let` 语句 span.start -> 合成类型。
    /// `check_and_lower` 把它补到原本没写标注的 `let` 上，供 codegen 单态化。
    inferred_let_types: HashMap<usize, Type>,
    /// 推断出的全局变量类型（按 GlobalLet 声明 span.start）：`check_and_lower`
    /// 在 AST 归一阶段回填到没写类型标注的全局上，codegen 才能落到 C 类型。
    inferred_global_types: HashMap<usize, Type>,
    /// 当前模块路径（空 = 包根）。符号表用全路径作键（`a::b::f`），
    /// 裸名字按「当前模块 → 祖先 → `use` 绑定 → 包根」解析。
    mod_path: Vec<String>,
    /// 直接 `lx check core/<name>.lx` 时把根文件也按标准库口径检查（豁免等）
    force_std: bool,
    /// `use @a::b::f [as g];` 绑定的名字 -> 绝对路径
    use_bindings: HashMap<String, Vec<String>>,
    /// 每个模块作用域的 `use` 绑定：模块前缀（包根为 ""）→ 绑定名 → 绝对键。
    /// 在 `declare` 之后预收集，让签名阶段（impl / 约束 / `dyn`）也能按 `use` 解析。
    module_uses: HashMap<String, HashMap<String, String>>,
    /// 标了 `pub` 的项的全路径键（跨模块可见；没标只在本模块及子模块可见）
    pub_keys: std::collections::HashSet<String>,
    /// 已登记的 FFI 符号：符号名 -> (形参 ABI 列表, 形参类型, 返回类型, 是否变参, 声明位置, lx 函数键)。
    /// P13：同一 symbol 多处声明只生成一份 C 声明；异签名映射同一 symbol 报 LX0324。
    extern_syms: HashMap<String, (Vec<FfiKind>, Vec<Ty>, Ty, bool, Span, String)>,
    /// 依赖别名（`lx.toml [deps]`）。这些名字是**别的包**的根，
    /// `@` 与裸名字向上查找都到包边界为止。
    pkg_deps: Vec<String>,
    /// C15：所有依赖包的键前缀（`json`、`json::text`），用来算「当前模块的包边界」。
    /// 入口包不在表里，所以入口包的边界是 0。
    pkg_prefixes: Vec<String>,
    fns: HashMap<String, FnInfo>,
    methods: HashMap<(String, String), MethodInfo>,
    structs: HashMap<String, StructInfo>,
    enums: HashMap<String, EnumInfo>,
    /// `extern type Name;` 外部不透明类型键（只能用于 `Ptr<Name>` 作类型标记）
    extern_types: HashSet<String>,
    /// 外部类型的泛型参数个数（`extern type Handle<T>;` → 1）
    extern_type_generics: HashMap<String, usize>,
    /// 函数类型别名：全路径键 -> 定义（解析阶段已限定 RHS 是 `fn(...)`）
    type_aliases: HashMap<String, AliasInfo>,
    /// 已展开的别名目标类型（键同 `type_aliases`）
    alias_tys: HashMap<String, Ty>,
    /// 声明顺序，供 `lower_aliases` 逐个校验
    alias_order: Vec<String>,
    /// 正在展开的别名栈（检测循环引用）
    alias_active: Vec<String>,
    consts: HashMap<String, Ty>,
    /// 顶层 `const` 的初值表达式，键与 `consts` 同一套绝对键。
    /// `[T; N]` / `[x; n]` 的编译期整数求值从这里取常量值。
    const_inits: crate::constint::ConstInits,
    globals: HashMap<String, (Ty, bool)>,
    locals: Vec<Local>,
    /// LSP 局部量符号副产物（只在 `check_with_locals` 路径填充）
    local_syms: LocalSyms,
    scopes: Vec<HashMap<String, usize>>,
    /// 与 `scopes` 同步的局部量起点：作用域退出时只看本层新增的条目。
    /// 只看 `decl_depth` 不够——不同函数的同层作用域深度相同，会互相串味。
    scope_locals: Vec<usize>,
    self_ty: Option<Ty>,
    ret_ty: Ty,
    /// 闭包无声明/期望返回类型、块体含显式 `return` 时，用首个 return 表达式推断返回类型
    infer_closure_ret: bool,
    frames: Vec<Frame>,
    /// 当前语句（或项）的 span，所有表达式级诊断用它定位
    cur_span: Span,
    /// 当前检查的字面量是否处于一元 `-` 之下：`i8` 的 `-128` 合法、`-129` 不合法
    neg_lit: bool,
    in_loop: bool,
    /// 循环栈：区分是否 `loop` 表达式（可带 `break 值`）以及已见的 break 值类型
    break_stack: Vec<BreakTarget>,
    /// 顺序点，每处理一条语句 +1
    point: usize,
    /// 当前函数已到达的最大顺序点
    fn_end: usize,
    accesses: Vec<Access>,
    borrows: Vec<Borr>,
    /// 已按单元局部解析出的借用冲突（缓存命中/局部解析路径用，不再回放整份
    /// borrow/access 日志）。
    pending_borrow_conflicts: Vec<crate::fcache::BorrowConflictData>,
    /// 局部变量 -> 它持有的借用
    carriers: HashMap<usize, Vec<usize>>,
    /// 最近一次 `&` / `&mut` 产生的借用，供 let 绑定
    pending_borrows: Vec<usize>,
    /// 最近一次闭包的可变捕获，供 let 绑定成环境借用
    pending_captures: Vec<(usize, bool)>,
    /// 声明的 trait：名字 -> 方法名
    traits: HashMap<String, Vec<String>>,
    /// trait 基键 -> 声明的泛型参数（`trait Convert<T>`）；非泛型 trait 不登记或为空。
    trait_generics: HashMap<String, Vec<GenericParam>>,
    /// trait 基键 -> 父 trait 模板（`trait Child<U>: Parent<U>` 里的 `Parent<U>`）。
    trait_super_refs: HashMap<String, Vec<TraitRef>>,
    /// trait 基键 -> 关联类型名 -> 关联类型界限模板（含 trait 泛型参数）。
    trait_assoc_bound_refs: HashMap<String, HashMap<String, Vec<TraitRef>>>,
    /// 实例化 trait 键 -> 基键（`Convert<i64>` -> `Convert`）。
    trait_base_of: HashMap<String, String>,
    /// 实例化 trait 键 -> 实例实参（`Convert<T>` -> `[Param(T)]`），供泛型推断。
    trait_inst_args: HashMap<String, Vec<Ty>>,
    /// 类型键 -> 已实现的 `(trait 基键, 实参)`，供 `&dyn Trait<T>` 反推泛型实参。
    trait_impl_refs: HashMap<String, Vec<(String, Vec<Ty>)>>,
    /// 泛型 impl 的 trait 实现模板：目标类型键 -> `(trait 基键, 泛型实参模板)`。
    /// 例：`impl<U> Convert<U> for Wrap<U>` 记 `Wrap -> (Convert, [Param(U)])`。
    generic_trait_impls: HashMap<String, Vec<(String, Vec<Ty>)>>,
    /// 用户声明 trait 的完整方法签名：trait 名 -> 方法名 -> 签名。
    /// `impl Trait for Type` 的方法必须与本表逐项一致（缺必需方法 / 签名不符 / 多出方法都报错）。
    trait_method_sigs: HashMap<String, HashMap<String, FnSig>>,
    /// trait 直接父接口：trait 名 -> 直接父 trait 名（按声明顺序、去重）。
    trait_supers: HashMap<String, Vec<String>>,
    /// trait 传递祖先（不含自身、去重保序）：`trait C: A + B` 沿着父链展开，用于约束传递与默认收敛。
    trait_ancestors: HashMap<String, Vec<String>>,
    /// 已登记的用户 trait impl 的关联类型绑定：`(impl 键, trait 名) -> 关联类型名 -> 具体类型`。
    /// 子 trait 的 impl 不再重复绑定父 trait 的关联类型，而是从这里合并父 impl 的绑定。
    trait_impl_assocs: HashMap<(String, String), HashMap<String, Ty>>,
    /// 泛型 impl 目标（`impl<T> A for W<T>`）的裸键 -> 目标类型参数名列表（用于投影单态化）。
    trait_impl_target_gens: HashMap<(String, String), Vec<String>>,
    /// 用户 trait impl 的登记点：`(impl 键, trait 名, 源码位置)`，签名登记完后统一校验父 trait 实现。
    trait_impl_sites: Vec<(String, String, Span)>,
    /// trait 方法的默认实现体：trait 名 -> 方法名 -> 含默认体的签名。impl 缺省该方法时回落到它。
    trait_defaults: HashMap<String, HashMap<String, FnSig>>,
    /// trait 声明的关联类型：trait 名 -> 关联类型名列表。
    trait_assocs: HashMap<String, Vec<String>>,
    /// trait 关联类型的默认绑定：trait 名 -> 关联类型名 -> 默认类型。impl 省略该绑定时回落。
    trait_assoc_defaults: HashMap<String, HashMap<String, Type>>,
    /// trait 关联类型的界限：trait 名 -> 关联类型名 -> 界限路径列表。impl 绑定时校验。
    trait_assoc_bounds: HashMap<String, HashMap<String, Vec<String>>>,
    /// 代码里出现的 `&dyn Trait` / `&mut dyn Trait`（trait 名，span），签名后统一校验 trait 存在与对象安全。
    dyn_refs: Vec<(String, Vec<(String, Ty)>, Span)>,
    /// 对象安全校验过的 trait -> 是否通过（同一 trait 只诊断一次）
    dyn_trait_checked: HashMap<String, bool>,
    /// 多 trait object 交集身份 -> 规范化成员 trait 键列表（`dyn A + B` -> `[A, B]`）。
    dyn_join_members: HashMap<String, Vec<String>>,
    /// 当前 impl 块的关联类型绑定：关联类型名 -> 已降低的具体类型。`Self::Item` 按此回落。
    cur_assoc: HashMap<String, Ty>,
    /// 正在降低某条泛型约束下的 trait 方法签名时，`Self` 对应的泛型参数名。
    cur_self_param: Option<String>,
    /// 类型名 -> 该类型实现过的 trait
    trait_impls: HashMap<String, Vec<String>>,
    /// 当前正在检查的函数/方法的泛型约束
    cur_bounds: Vec<(String, Vec<String>)>,
    /// 当前函数/方法可用的类型参数名（含 impl 目标带来的，如 `impl Vec<T>` 的 `T`）
    cur_generics: Vec<String>,
    /// 规范 §8.1 P1/P2：每个具名类型的析构信息（DropKind + NeedsRelease + MustClose）
    drop_infos: HashMap<String, DropInfo>,
    /// 正在检查 `defer` 的调用表达式（§6.5）：此时求值实参的 move 属于「捕获」，
    /// 不算捕获后的 move 出作用域
    in_defer: usize,
    /// 错误路径设计稿 §5.2：已检查到的 `?` 次数，供 `errdefer` 的 `W0122`
    /// 判断「本块内有没有错误退出路径」
    try_count: usize,
    /// 正在检查 `drop()` 体（§8.1 P5）：此处的 move 检查用资源规范的 `E0301`，
    /// 而不是核心语言的 `LX0201`——两者的判定条件相同，只是分属两套编号
    in_drop_body: usize,
    /// async 上下文深度（§16 E0520；async fn 体检查期间 >0）
    in_async: usize,
    /// 见到过的 `.await` 次数。`catch` 用它判断左侧是否跨挂起点（§4.2 表）。
    awaits_seen: usize,
    /// 正在检查 `#[derive(Eq)]` 展开出来的 `eq` 方法体：字段不可比较的错误
    /// 已由 `check_derive_eq_impls` 带字段名报过，这里不重复报 `LX0244`。
    in_derived_eq_body: bool,
    /// 当前正在检查的 async fn 名（§16.2 E0402 直接递归检查）
    cur_async_fn: Option<String>,
    /// §16.6/§17.3：executor 任务闭包（spawn/spawn_blocking/spawn_thread 体）
    /// 深度——任务体是 async 上下文（可 await Future），但不触发 E0520
    ///（任务内直接调 blocking fn 是 §17.1 的既定语义，见 M5）
    task_body_depth: usize,
    /// async fn 体内记录的挂起点（point, span）：借用来做 E0406/E0407 的
    /// 跨挂起点后检查；只在顶层函数体（非闭包内）记录
    await_points: Vec<(usize, Span)>,
    /// M7（§16.3 真挂起）：await 内层的调用边（caller async fn → callee 名）。
    /// 检查期间收集，检查完后做不动点传染：`yield_now` 是唯一挂起源，await
    /// 链上可达它的 async fn 才会真挂起（codegen 据此选 poll 形态）。
    suspend_edges: HashMap<String, Vec<String>>,
    /// M7：检查中收集的 await 站点（语句位置/嵌套位置、任务体种类、内层
    /// callee 名）。传染是前向不确定的（callee 可能后定义），E0408 / E0409
    /// 统一放在检查完后的判定里报（与 E0406/E0407 后检查同模式）。
    await_sites: Vec<AwaitSite>,
    /// 当前语句位置是否允许顶层 await（let 初始化 / 表达式语句的树根）。
    /// 在 block() 的语句臂按 AST 形状设置，表达式递归不触碰。
    await_stmt_site: bool,
    /// §16.6 + §16.3：当前语句的树根是否就是 `task_group { .. }`。
    /// 只有这种形态会展平进外层状态机（codegen 同判据），组体顶层语句
    /// 才与函数体顶层同级；`let v = task_group { .. }` 仍按嵌套处理。
    group_stmt_root: bool,
    /// M7：任务体种类栈（0=spawn 工作池 / 1=spawn_thread / 2=spawn_blocking）。
    /// 真挂起任务化支持工作池与阻塞池任务（各自回到自己的队列）；
    /// spawn_thread 线程体没有可回的队列，挂起报 E0409。
    task_kind_stack: Vec<u8>,
    /// M7：控制流嵌套深度——挂起点只允许出现在函数体/闭包体的顶层语句位置。
    /// 只统计 if/while/for/loop/裸块/task_group 的块体（它们的语句不是
    /// 顶层语句）；函数体与闭包体（含闭包体本身的包裹块）不计。
    nest_depth: usize,
    /// §17.2：`unsafe share` 显式声明的类型（键与 `structs`/`enums` 一致，全路径）。
    /// 这是唯一的手写 share 入口；推导遇这些类型直接判 share，不再看字段。
    unsafe_share: std::collections::HashSet<String>,
    /// §17.2：share 推导缓存（键 = `Ty::render()`）。递归类型（经由容器间接引用
    /// 自己，如链表）以「进行中 → 乐观 share」处理：无裸指针的语言里，
    /// 环内只可能经容器中转，环本身不引入不可 share 的成员。
    share_cache: std::cell::RefCell<HashMap<String, bool>>,
    share_visiting: std::cell::RefCell<std::collections::HashSet<String>>,
    /// §16.6：task_group 嵌套深度。> 0 才允许 `spawn`（E0410）
    task_group_depth: usize,
    /// 刚分析完的那个块「不落回」：块内所有路径都到不了下一句。
    /// `if` / `match` 用它做分支合并：不落回的分支到不了汇合点，
    /// 它里面的 move 记账不该带出来（否则 `if k > 0 { return out }`
    /// 之后的 `out.push(x)` 会误报 `LX0201`）。
    last_block_no_ft: bool,
    /// 刚分析完的那个块「所有路径都退出函数」（`return`，或各分支都退出函数的
    /// `if` / `match`）。循环体合并只看这一项：`break` / `continue` 确实不落回
    /// 块尾，但它们会回到循环外/循环头，循环语句本身仍可能落回。
    last_block_exits_fn: bool,
    /// 当前嵌套的循环体里，经 `break` / `continue` 离体那一刻的移动记账累加器。
    /// `if c { let g = v; break }` 里 `if` 的分支合并只服务于「`if` 之后」那段代码，
    /// 这条路径的移动会在循环之后被看见（`break` 走的是循环外），所以必须单独记到
    /// 循环这一层，循环语句收尾时并进合并。
    loop_exit: Vec<Vec<Vec<Vec<String>>>>,
    /// 冻结基线里已经检查过的类型键（`structs` ∪ `enums`）：`thaw` 出来的分层检查
    /// 用它把 prelude 项从后置阶段里跳过去（普通 `new` 为空 → 全部照查）。
    base_keys: std::collections::HashSet<String>,
    /// 基线 `trait_impl_sites` 的条数：`check_trait_supertrait_impls` 只看这条之后的。
    base_trait_impl_sites: usize,
    /// M7 挂起传染分析的冻结结果（判为 suspending 的函数名）。基线检查完留下，
    /// 分层检查时作不动点种子；普通 `new` 为空，行为不变。
    suspending: std::collections::HashSet<String>,
}

/// 从 AST 形参表抽出（名字, 是否标签, 默认值）三元组，供命名实参匹配与默认值注入。
/// 与 `FnInfo::params` / `MethodInfo::params` 一样跳过 `self` 槽（接收者另记）。
fn param_meta(ps: &[Param]) -> (Vec<Option<String>>, Vec<bool>, Vec<Option<Expr>>) {
    let mut names = Vec::with_capacity(ps.len());
    let mut labels = Vec::with_capacity(ps.len());
    let mut defaults = Vec::with_capacity(ps.len());
    for p in ps {
        if p.self_kind.is_some() {
            continue;
        }
        names.push(p.name.clone());
        labels.push(p.label);
        defaults.push(p.default.as_deref().cloned());
    }
    (names, labels, defaults)
}

/// 调用目标声明的形参元信息（按声明顺序、不含 `self`）。
struct CallMeta<'a> {
    names: &'a [Option<String>],
    labels: &'a [bool],
    defaults: &'a [Option<Expr>],
    types: &'a [Ty],
}

/// 命名实参归一的检查结果。
enum NormOutcome {
    /// 该调用没有标签也没有默认值，按原路径走（既有代码零改动）。
    NotApplicable,
    /// 已经报错，调用方只做一遍宽松求值即可，不要再逐参检查（避免级联）。
    Failed,
    /// 归一完成：`args` 按声明顺序补齐（含默认值），`pre[i]` 非空表示该位置的
    /// 实参来自默认值、已在这里检查过类型（调用方不要再查一遍）。
    Done {
        args: Vec<Expr>,
        pre: Vec<Option<Ty>>,
        lowered: crate::lower::Lowered,
    },
}

/// `T?`（= `Option<T>`）形参：带 `~` 时缺省即 `None`，不需要写默认值。
fn is_option_ty(t: &Ty) -> bool {
    matches!(t, Ty::Named { name, args } if name == "Option" && args.len() == 1)
}

/// `Ty` → AST `Type`：给承接临时量写类型标注用（`let _np0_0: i64 = 8`）。
///
/// 不标注的话字面量默认值会被定成 `i32`（`let x = 0` 的既有口径），传给 `i64`
/// 形参就报 LX0211。类型系统里写不出来的（`Future`、泛型占位、错误类型）返回
/// `None`，交给 codegen 的推断兜底——这些类型不会以字面量形式成为默认值。
fn ty_to_type(t: &Ty) -> Option<Type> {
    let path_ty = |name: &str| Type::Path {
        path: name.split("::").map(str::to_string).collect(),
        args: Vec::new(),
    };
    Some(match t {
        Ty::Unit => Type::Tuple(Vec::new()),
        Ty::Never => Type::Never,
        Ty::Bool => path_ty("bool"),
        Ty::Char => path_ty("char"),
        Ty::Str => path_ty("str"),
        Ty::Int(k) => path_ty(k.name()),
        Ty::Float(k) => path_ty(k.name()),
        Ty::Named { name, args } => Type::Path {
            path: name.split("::").map(str::to_string).collect(),
            args: args.iter().map(ty_to_type).collect::<Option<Vec<_>>>()?,
        },
        Ty::Ref { mutable, inner } => Type::Ref {
            mutable: *mutable,
            inner: Box::new(ty_to_type(inner)?),
        },
        Ty::Ptr(inner) => Type::Path {
            path: vec!["Ptr".to_string()],
            args: vec![ty_to_type(inner)?],
        },
        Ty::Slice(inner) => Type::Slice(Box::new(ty_to_type(inner)?)),
        Ty::Dyn {
            trait_name,
            trait_args,
            bindings,
            parts,
        } => {
            let mut ast_parts = Vec::new();
            if parts.is_empty() {
                ast_parts.push(DynTrait {
                    path: trait_name
                        .split('<')
                        .next()
                        .unwrap_or(trait_name)
                        .split("::")
                        .map(str::to_string)
                        .collect(),
                    args: trait_args
                        .iter()
                        .map(ty_to_type)
                        .collect::<Option<Vec<_>>>()?,
                    bindings: bindings
                        .iter()
                        .map(|(n, t)| Some((n.clone(), ty_to_type(t)?)))
                        .collect::<Option<Vec<_>>>()?,
                });
            } else {
                for (i, (mkey, margs)) in parts.iter().enumerate() {
                    ast_parts.push(DynTrait {
                        path: mkey
                            .split('<')
                            .next()
                            .unwrap_or(mkey)
                            .split("::")
                            .map(str::to_string)
                            .collect(),
                        args: margs.iter().map(ty_to_type).collect::<Option<Vec<_>>>()?,
                        bindings: if i == 0 {
                            bindings
                                .iter()
                                .map(|(n, t)| Some((n.clone(), ty_to_type(t)?)))
                                .collect::<Option<Vec<_>>>()?
                        } else {
                            Vec::new()
                        },
                    });
                }
            }
            Type::Dyn(ast_parts)
        }
        Ty::Array(inner, n) => Type::Array {
            elem: Box::new(ty_to_type(inner)?),
            len: Box::new(Expr::new(
                ExprKind::Int {
                    raw: n.to_string(),
                    suffix: None,
                },
                Span::new(0, 0),
            )),
        },
        Ty::Tuple(items) => Type::Tuple(items.iter().map(ty_to_type).collect::<Option<Vec<_>>>()?),
        Ty::Fn {
            is_mut,
            params,
            ret,
        } => Type::Fn {
            is_mut: *is_mut,
            params: params.iter().map(ty_to_type).collect::<Option<Vec<_>>>()?,
            ret: if matches!(&**ret, Ty::Unit) {
                None
            } else {
                Some(Box::new(ty_to_type(ret)?))
            },
        },
        Ty::Projection {
            param,
            trait_name: _,
            assoc,
        } => match &**param {
            Ty::Param(p) => Type::Path {
                path: vec![p.clone(), assoc.clone()],
                args: Vec::new(),
            },
            _ => return None,
        },
        Ty::Param(_) | Ty::Future(_) | Ty::Error => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JsonObjReq {
    Present,
    Absent,
}

/// Json 模式的覆盖摘要：用于穷尽性检查与不可达分支诊断。
#[derive(Default)]
struct JsonCover {
    wildcard: bool,
    null: bool,
    bool_true: bool,
    bool_false: bool,
    number: bool,
    string: bool,
    array_any: bool,
    array_exact: std::collections::HashSet<usize>,
    array_thresholds: Vec<usize>,
    object_any: bool,
    object_pats: Vec<Vec<(String, JsonObjReq)>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum JsonAtom {
    Null,
    Bool(bool),
    Str(String),
    Number(u64),
}

impl Checker {
    /// 命名实参归一（设计稿 §3、P1=B）。
    ///
    /// 三种结果见 [`NormOutcome`]。这里只做「标签→位置 + 补齐缺省」，**类型检查
    /// 交给调用方原来的按位置绑定循环**：显式实参照旧逐参检查，注入的默认值在声明处
    /// 已经查过（`check_param_defaults`），这里只在 `pre` 里打标记跳过。
    fn normalize_call(
        &mut self,
        meta: CallMeta<'_>,
        args: &[Expr],
        labels: &[Option<String>],
        callee: &Expr,
        call_span: Span,
        target: &str,
    ) -> NormOutcome {
        let fn_labelled = meta.labels.iter().any(|b| *b);
        let has_label = labels.iter().any(|l| l.is_some());
        if !fn_labelled {
            if has_label {
                self.err_at(
                    "LX0340",
                    format!("{target} 没有命名形参（形参都没带 `~`），不能按名传参"),
                    call_span,
                );
                return NormOutcome::Failed;
            }
            return NormOutcome::NotApplicable;
        }
        if labels.len() != args.len() || meta.names.len() != meta.labels.len() {
            // 内建/合成签名没有形参元信息：标签无处匹配（P5=B 的同一口径）
            if has_label {
                self.err_at(
                    "LX0345",
                    format!("{target} 没有可用的命名形参信息，不支持命名实参"),
                    call_span,
                );
                return NormOutcome::Failed;
            }
            return NormOutcome::NotApplicable;
        }
        let n = meta.names.len();
        let mut filled: Vec<Option<usize>> = vec![None; n];
        let mut ok = true;
        for (i, l) in labels.iter().enumerate() {
            let Some(lab) = l else {
                self.err_at(
                    "LX0344",
                    format!(
                        "{target} 的形参带 `~` 或 `?`，实参必须全部命名（P2=B）：写成 `{lab_name} = 值`",
                        lab_name = meta
                            .names
                            .get(i)
                            .and_then(|n| n.clone())
                            .unwrap_or_default()
                    ),
                    args[i].span,
                );
                ok = false;
                continue;
            };
            let slot = meta
                .names
                .iter()
                .position(|n| n.as_deref() == Some(lab.as_str()));
            let Some(slot) = slot else {
                self.err_at(
                    "LX0340",
                    format!("{target} 没有名为 `{lab}` 的形参"),
                    args[i].span,
                );
                ok = false;
                continue;
            };
            if filled[slot].is_some() {
                self.err_at(
                    "LX0342",
                    format!("形参 `{lab}` 被重复提供（{target}）"),
                    args[i].span,
                );
                ok = false;
                continue;
            }
            filled[slot] = Some(i);
        }
        // 缺省填充：显式默认值 > `T?` 的 None > 缺参报错
        let mut injected: Vec<Option<Expr>> = vec![None; n];
        for slot in 0..n {
            if filled[slot].is_some() {
                continue;
            }
            if let Some(d) = meta.defaults.get(slot).and_then(|d| d.clone()) {
                injected[slot] = Some(d);
            } else if meta.types.get(slot).is_some_and(is_option_ty) {
                injected[slot] = Some(Expr::new(
                    ExprKind::Path(vec!["Option".to_string(), "None".to_string()]),
                    call_span,
                ));
            } else {
                let name = meta.names[slot].clone().unwrap_or_default();
                self.err_at(
                    "LX0341",
                    format!("缺少必给实参 `{name}`（{target}）"),
                    call_span,
                );
                ok = false;
            }
        }
        if !ok {
            return NormOutcome::Failed;
        }
        // 归一结果按声明顺序（P6=A：求值顺序 = 声明顺序）
        let mut ordered: Vec<Expr> = Vec::with_capacity(n);
        let mut pre: Vec<Option<Ty>> = Vec::with_capacity(n);
        for slot in 0..n {
            match filled[slot] {
                Some(ai) => {
                    ordered.push(args[ai].clone());
                    pre.push(None);
                }
                None => {
                    let d = injected[slot]
                        .take()
                        .unwrap_or_else(|| Expr::new(ExprKind::Bool(false), call_span));
                    ordered.push(d);
                    pre.push(meta.types.get(slot).cloned());
                }
            }
        }
        // 默认值引用了前参时必须先把已求值的实参承接成临时量，否则会重复求值。
        // 承接范围取「最后一个被引用的形参」为止的前缀：默认值只能引用前面的形参，
        // 前缀承接后其余实参仍在调用点按声明顺序求值，整体求值顺序不变（P6=A）。
        let mut last_ref: Option<usize> = None;
        for slot in 0..n {
            if pre[slot].is_none() {
                continue;
            }
            crate::lower::walk_ro(
                &ordered[slot],
                &mut |e| {
                    if let ExprKind::Path(p) = &e.kind
                        && p.len() == 1
                        && let Some(j) = meta
                            .names
                            .iter()
                            .position(|n| n.as_deref() == Some(p[0].as_str()))
                    {
                        last_ref = Some(last_ref.map_or(j, |m: usize| m.max(j)));
                    }
                },
                &mut |_| {},
            );
        }
        let lowered = if last_ref.is_some() {
            let mut stmts = Vec::with_capacity(n);
            let mut call_args: Vec<Expr> = Vec::with_capacity(n);
            for slot in 0..n {
                let tmp = format!("_np{}_{}", call_span.start, slot);
                let mut value = ordered[slot].clone();
                // 只有**注入的默认值**里的形参引用要换成承接变量（承接变量都是 Copy，
                // 读不移动）。显式实参里出现的同名路径指向调用方作用域的变量，
                // 原样保留——否则 `padded(gap = gap)` 会写成自引用。
                if pre[slot].is_some() {
                    crate::lower::visit_expr_mut(&mut value, &mut |e| {
                        if let ExprKind::Path(p) = &mut e.kind
                            && p.len() == 1
                            && let Some(j) = meta
                                .names
                                .iter()
                                .position(|n| n.as_deref() == Some(p[0].as_str()))
                        {
                            *p = vec![format!("_np{}_{}", call_span.start, j)];
                        }
                    });
                }
                // 承接变量必须带形参类型：字面量默认值（`= 8`）不标注会被定成 i32
                let ty = meta.types.get(slot).and_then(ty_to_type);
                stmts.push(Stmt {
                    kind: StmtKind::Let {
                        pat: Pat::Binding(tmp.clone(), ordered[slot].span),
                        ty,
                        init: value,
                        is_mut: false,
                    },
                    span: ordered[slot].span,
                });
                call_args.push(Expr::new(ExprKind::Path(vec![tmp]), ordered[slot].span));
            }
            let call = Expr::new(
                ExprKind::Call {
                    callee: Box::new(callee.clone()),
                    args: call_args,
                    labels: vec![None; n],
                },
                call_span,
            );
            stmts.push(Stmt {
                kind: StmtKind::Expr {
                    expr: call,
                    semi: false,
                },
                span: call_span,
            });
            crate::lower::Lowered::Block(Box::new(Expr::new(
                ExprKind::Block(Block { stmts }),
                call_span,
            )))
        } else {
            crate::lower::Lowered::Args(ordered.clone())
        };
        NormOutcome::Done {
            args: ordered,
            pre,
            lowered,
        }
    }
}

pub fn check(prog: &Program) -> Vec<Diag> {
    check_with_locals(prog).0
}

/// 同 [`check`]，但额外返回局部量声明/引用表，供 LSP 定义跳转与 hover 用。
/// 诊断结论与 `check` 逐字一致（同一套 Checker，只是多收集了符号信息）。
pub fn check_with_locals(prog: &Program) -> (Vec<Diag>, LocalSyms) {
    let mut c = Checker::new(prog);
    c.run(prog);
    (dedup_diags(c.diags), c.local_syms)
}

/// 直接检查预置标准库源文件（`core/*.lx`）的入口：按标准库口径检查根文件。
pub fn check_std(prog: &Program) -> Vec<Diag> {
    check_std_with_locals(prog).0
}

/// 同 [`check_std`]，但额外返回局部量表（供 LSP 分析编辑中的 core 文件）。
pub fn check_std_with_locals(prog: &Program) -> (Vec<Diag>, LocalSyms) {
    let mut c = Checker::new(prog);
    c.force_std = true;
    c.run(prog);
    (dedup_diags(c.diags), c.local_syms)
}

/// S0 插桩开关：`LX_SEMA_PROFILE=1` 时逐阶段往 stderr 打印耗时与表规模。
fn profiling_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LX_SEMA_PROFILE")
            .map(|v| v == "1" || v == "true")
            .unwrap_or(false)
    })
}

/// 文档块检查复用的 prelude 基线：一份已整体检查完、诊断清空的 `Checker`
/// （全部全局表都在，字段私有）。只能经 [`PreludeEnv::build`] 构造——半成品基线
/// 会让块检查静默出错。
pub(crate) struct PreludeEnv {
    /// 线程本地快照的键；不能用基线地址（局部 env 释放后地址可能复用）。
    id: usize,
    /// 基线本身。`Mutex` 只为让 `&PreludeEnv` 能跨线程共享（`Checker` 里有两个
    /// `RefCell` 缓存不是 `Sync`）；每个工作线程只在首次取快照时进一次锁。
    base: std::sync::Mutex<Checker>,
}

impl PreludeEnv {
    /// 在内部跑完整 `Checker::new` + `run`；出现非告警诊断（core 自身不干净）返回
    /// `None`，调用方打告警并退回不依赖基线的路径。
    pub(crate) fn build(prog: &Program) -> Option<PreludeEnv> {
        Self::build_with_mode(prog, false)
    }

    /// `core/*.lx` 直接检查使用 `check_std` 口径，基线也必须带同样的标准库豁免，
    /// 否则复用路径与旧的整段拼接路径在借用检查上不等价。
    pub(crate) fn build_std(prog: &Program) -> Option<PreludeEnv> {
        Self::build_with_mode(prog, true)
    }

    fn build_with_mode(prog: &Program, force_std: bool) -> Option<PreludeEnv> {
        let mut c = Checker::new(prog);
        c.force_std = force_std;
        c.run(prog);
        let diags = std::mem::take(&mut c.diags);
        if diags.iter().any(|d| !d.is_warning()) {
            return None;
        }
        // 冻结前记下「基线键集」：分层检查时后置阶段据此跳过 prelude 项。
        c.base_keys = c.structs.keys().cloned().collect();
        c.base_trait_impl_sites = c.trait_impl_sites.len();
        Some(PreludeEnv {
            id: next_prelude_env_id(),
            base: std::sync::Mutex::new(c),
        })
    }
}

fn next_prelude_env_id() -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// 出厂默认基线：`Checker::new` = `thaw(空基线)`（见 [`Checker::thaw`]）。
fn empty_env() -> &'static PreludeEnv {
    static E: std::sync::OnceLock<PreludeEnv> = std::sync::OnceLock::new();
    E.get_or_init(|| PreludeEnv {
        id: 0,
        base: std::sync::Mutex::new(Checker::empty()),
    })
}

/// 在已完成检查的 prelude 基线之上检查一个新程序（md 的一个块）。
/// 语义等价于 `check(&concat(prog, prelude))`：prelude 的全局表已冻结在基线里，
/// 块只查自己新增的项。前置条件：`prelude` 由 [`PreludeEnv::build`] 产出。
pub(crate) fn check_after(prelude: &PreludeEnv, prog: &Program) -> Vec<Diag> {
    let mut c = Checker::thaw(prelude, prog);
    c.run(prog);
    dedup_diags(std::mem::take(&mut c.diags))
}

/// 同一诊断可能从签名登记与函数体检查两遍降低类型时各报一次（如返回类型
/// `Option<&mut T>` 的 LX0303）；按 (code, msg, span) 去重，保持首次出现顺序。
fn dedup_diags(diags: Vec<Diag>) -> Vec<Diag> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(diags.len());
    for d in diags {
        if seen.insert((d.code, d.msg.clone(), d.span.start, d.span.end)) {
            out.push(d);
        }
    }
    out
}

/// 构建路径用：检查 + 把「命名实参 + 默认值」归一成位置实参，返回改写后的 Program。
///
/// 只做一件事：`ExprKind::Call` 的 `args`/`labels` 归一（label 清空、缺省实参补齐）。
/// `codegen` 因此一行都不用改（P1=B 的收益）。只读路径（`check`/`lsp`/`docgen`/`lint`）
/// 继续用 `check`，两者对同一份源码的**诊断结论必须一致**——归一表只在诊断通过后才会被
/// 用来改写 AST，不会引入新的报错。
///
/// 下划线变量（`_np{span.start}_{i}`）承接需要被默认值引用的前参实参，避免重复求值。
pub fn check_and_lower(prog: &Program) -> (Program, Vec<Diag>) {
    let mut c = Checker::new(prog);
    c.run(prog);
    finish_lower(prog, c)
}

/// 带前端模块缓存的 `check_and_lower`：构建路径用。未改模块命中缓存时跳过其
/// `bodies` 检查，复用诊断/归一表/推断类型/await 站点/借用日志。
pub fn check_and_lower_cached(
    prog: &Program,
    cache: &mut crate::fcache::Session,
) -> (Program, Vec<Diag>) {
    let mut c = Checker::new(prog);
    c.run_impl(prog, Some(cache));
    finish_lower(prog, c)
}

fn finish_lower(prog: &Program, mut c: Checker) -> (Program, Vec<Diag>) {
    let diags = std::mem::take(&mut c.diags);
    if diags.iter().any(|d| !d.is_warning()) {
        return (prog.clone(), diags);
    }
    let mut out = prog.clone();
    let mut table = std::mem::take(&mut c.lowered);
    let let_types = std::mem::take(&mut c.inferred_let_types);
    let global_types = std::mem::take(&mut c.inferred_global_types);
    crate::lower::lower_calls(&mut out, &mut table, &let_types);
    fill_global_types(&mut out.items, &global_types);
    (out, diags)
}

/// 按源程序声明顺序收集全局变量（含嵌套模块），返回
/// `(span.start, 符号表键, 源码名, 所在模块路径, GlobalLet)`。
#[allow(clippy::type_complexity)]
fn collect_global_lets(
    items: &[crate::ast::Item],
    prefix: &[String],
    out: &mut Vec<(usize, String, String, Vec<String>, crate::ast::GlobalLet)>,
) {
    for item in items {
        match item {
            crate::ast::Item::GlobalLet(g) => {
                let key = if prefix.is_empty() {
                    g.name.clone()
                } else {
                    format!("{}::{}", prefix.join("::"), g.name)
                };
                out.push((
                    g.span.start,
                    key,
                    g.name.clone(),
                    prefix.to_vec(),
                    g.clone(),
                ));
            }
            crate::ast::Item::Mod(m) => {
                if let Some(inner) = &m.items {
                    let mut next = prefix.to_vec();
                    next.push(m.name.clone());
                    collect_global_lets(inner, &next, out);
                }
            }
            _ => {}
        }
    }
}

/// 全局变量不能是借用 / 切片 / Future / 空类型 / 拥有式 trait object（以及含这些元素的数组/元组）。
fn global_ty_invalid(t: &Ty) -> bool {
    match t {
        Ty::Unit | Ty::Never | Ty::Ref { .. } | Ty::Slice(_) | Ty::Future(_) | Ty::Dyn { .. } => {
            true
        }
        Ty::Array(e, _) | Ty::Ptr(e) => global_ty_invalid(e),
        Ty::Tuple(items) => items.iter().any(global_ty_invalid),
        _ => false,
    }
}

/// 把推断出的全局变量类型补到未标注的 `Item::GlobalLet` 上（递归进内联模块）。
fn fill_global_types(items: &mut [crate::ast::Item], types: &HashMap<usize, Type>) {
    for item in items {
        match item {
            crate::ast::Item::GlobalLet(g) => {
                if g.ty.is_none() {
                    if let Some(t) = types.get(&g.span.start) {
                        g.ty = Some(t.clone());
                    }
                }
            }
            crate::ast::Item::Mod(m) => {
                if let Some(inner) = &mut m.items {
                    fill_global_types(inner, types);
                }
            }
            _ => {}
        }
    }
}

impl Checker {
    /// 出厂默认的 `Checker`：全局表全空，只有内建 trait 种子。
    /// 这是全部字段初值的**唯一**来源；`reset_program_state` 的程序态字段清单
    /// 必须与这里一致（漏一项 = 分层检查时带着基线残留状态跑块）。
    fn empty() -> Checker {
        let mut c = Checker {
            diags: Vec::new(),
            lowered: HashMap::new(),
            fn_value_generics: HashMap::new(),
            inferred_let_types: HashMap::new(),
            inferred_global_types: HashMap::new(),
            mod_path: Vec::new(),
            force_std: false,
            use_bindings: HashMap::new(),
            module_uses: HashMap::new(),
            pub_keys: std::collections::HashSet::new(),
            pkg_deps: Vec::new(),
            pkg_prefixes: Vec::new(),
            fns: HashMap::new(),
            methods: HashMap::new(),
            structs: HashMap::new(),
            enums: HashMap::new(),
            extern_types: HashSet::new(),
            extern_type_generics: HashMap::new(),
            type_aliases: HashMap::new(),
            alias_tys: HashMap::new(),
            alias_order: Vec::new(),
            alias_active: Vec::new(),
            consts: HashMap::new(),
            const_inits: crate::constint::ConstInits::default(),
            globals: HashMap::new(),
            locals: Vec::new(),
            local_syms: LocalSyms::default(),
            scopes: vec![HashMap::new()],
            scope_locals: vec![0],
            self_ty: None,
            ret_ty: Ty::Unit,
            infer_closure_ret: false,
            frames: Vec::new(),
            cur_span: Span::default(),
            neg_lit: false,
            in_loop: false,
            break_stack: Vec::new(),
            point: 0,
            fn_end: 0,
            accesses: Vec::new(),
            borrows: Vec::new(),
            pending_borrow_conflicts: Vec::new(),
            carriers: HashMap::new(),
            pending_borrows: Vec::new(),
            pending_captures: Vec::new(),
            traits: builtin_traits(),
            trait_generics: HashMap::new(),
            trait_super_refs: HashMap::new(),
            trait_assoc_bound_refs: HashMap::new(),
            trait_base_of: HashMap::new(),
            trait_inst_args: HashMap::new(),
            trait_impl_refs: HashMap::new(),
            generic_trait_impls: HashMap::new(),
            trait_method_sigs: HashMap::new(),
            trait_supers: HashMap::new(),
            trait_ancestors: HashMap::new(),
            trait_impl_assocs: HashMap::new(),
            trait_impl_target_gens: HashMap::new(),
            trait_impl_sites: Vec::new(),
            trait_defaults: HashMap::new(),
            trait_assocs: HashMap::new(),
            trait_assoc_defaults: HashMap::new(),
            trait_assoc_bounds: HashMap::new(),
            dyn_refs: Vec::new(),
            dyn_trait_checked: HashMap::new(),
            dyn_join_members: HashMap::new(),
            cur_assoc: HashMap::new(),
            cur_self_param: None,
            trait_impls: HashMap::new(),
            cur_bounds: Vec::new(),
            cur_generics: Vec::new(),
            drop_infos: HashMap::new(),
            in_defer: 0,
            try_count: 0,
            in_drop_body: 0,
            in_async: 0,
            awaits_seen: 0,
            in_derived_eq_body: false,
            cur_async_fn: None,
            task_body_depth: 0,
            await_points: Vec::new(),
            suspend_edges: HashMap::new(),
            await_sites: Vec::new(),
            await_stmt_site: false,
            group_stmt_root: false,
            task_kind_stack: Vec::new(),
            nest_depth: 0,
            unsafe_share: std::collections::HashSet::new(),
            extern_syms: HashMap::new(),
            share_cache: std::cell::RefCell::new(HashMap::new()),
            share_visiting: std::cell::RefCell::new(std::collections::HashSet::new()),
            task_group_depth: 0,
            last_block_no_ft: false,
            last_block_exits_fn: false,
            loop_exit: Vec::new(),
            base_keys: std::collections::HashSet::new(),
            base_trait_impl_sites: 0,
            suspending: std::collections::HashSet::new(),
        };
        // 内建 `IntoIterator` 的 trait 协议（与 Display/Eq/Hash/Ord 的固定方法不同，
        // 它带关联类型 `Item`，且允许作为 trait object：`&dyn IntoIterator<Item = T>`）。
        let mut ii_sigs = HashMap::new();
        ii_sigs.insert("into_iter".to_string(), builtin_intoiterator_sig());
        c.trait_method_sigs
            .insert("IntoIterator".to_string(), ii_sigs);
        c.trait_assocs
            .insert("IntoIterator".to_string(), vec!["Item".to_string()]);
        c
    }

    /// 唯一初始化路径：空基线 = 出厂默认（`thaw` 负责复位全部程序态）。
    /// 这样 `reset_program_state` 漏字段时 `.lx` 路径也会一起炸，不会静默漂移。
    fn new(prog: &Program) -> Checker {
        Checker::thaw(empty_env(), prog)
    }

    /// 用冻结基线开一份新 Checker：克隆本线程的只读快照，再复位「每程序检查态」。
    /// 旧实现每个文件都锁同一个全局 `base` 再 clone，导致多个 worker 在锁内串行复制。
    /// 改为每线程首次缓存一份快照，之后同一线程的文件/文档块都不再碰全局锁。
    fn thaw(env: &PreludeEnv, prog: &Program) -> Checker {
        thread_local! {
            static SNAPSHOTS: std::cell::RefCell<HashMap<usize, Checker>> =
                std::cell::RefCell::new(HashMap::new());
        }
        let mut c = SNAPSHOTS.with(|slots| {
            let mut slots = slots.borrow_mut();
            slots
                .entry(env.id)
                .or_insert_with(|| {
                    let base = env.base.lock().unwrap_or_else(|e| e.into_inner());
                    base.clone()
                })
                .clone()
        });
        c.reset_program_state(prog);
        c
    }

    /// 复位每程序检查态：`Checker::empty()` 里这些字段的初值是什么，这里就写什么。
    /// 全局表（`fns`/`structs`/`traits`/…）与派生缓存（`drop_infos`/`dyn_trait_checked`/
    /// `share_cache`/`suspending`/`force_std`）保留基线的值，不在这里动。
    fn reset_program_state(&mut self, prog: &Program) {
        // 内建 `Option`/`Result`/`Timeout` 是「用户同名定义优先」的软内建
        // （SPEC §11：declare 先跑、install_builtin_types 只补缺）。基线里它们
        // 已经装好；先摘掉，块自己重定义时才不会撞 LX0231，不重定义则由
        // install_builtin_types 原样装回。
        for k in ["Option", "Result", "Timeout"] {
            self.enums.remove(k);
        }
        self.diags = Vec::new();
        self.lowered = HashMap::new();
        self.fn_value_generics = HashMap::new();
        self.inferred_let_types = HashMap::new();
        self.inferred_global_types = HashMap::new();
        self.mod_path = Vec::new();
        self.pkg_deps = prog.pkg_deps.clone();
        self.pkg_prefixes = prog.pkg_prefixes.clone();
        self.locals = Vec::new();
        self.local_syms = LocalSyms::default();
        self.scopes = vec![HashMap::new()];
        self.scope_locals = vec![0];
        self.self_ty = None;
        self.ret_ty = Ty::Unit;
        self.frames = Vec::new();
        self.cur_span = Span::default();
        self.neg_lit = false;
        self.in_loop = false;
        self.break_stack = Vec::new();
        self.point = 0;
        self.fn_end = 0;
        self.accesses = Vec::new();
        self.borrows = Vec::new();
        self.pending_borrow_conflicts = Vec::new();
        self.carriers = HashMap::new();
        self.pending_borrows = Vec::new();
        self.pending_captures = Vec::new();
        self.alias_active = Vec::new();
        self.dyn_refs = Vec::new();
        self.cur_assoc = HashMap::new();
        self.cur_self_param = None;
        self.cur_bounds = Vec::new();
        self.cur_generics = Vec::new();
        self.in_defer = 0;
        self.try_count = 0;
        self.in_drop_body = 0;
        self.in_async = 0;
        self.awaits_seen = 0;
        self.in_derived_eq_body = false;
        self.cur_async_fn = None;
        self.task_body_depth = 0;
        self.await_points = Vec::new();
        self.suspend_edges = HashMap::new();
        self.await_sites = Vec::new();
        self.await_stmt_site = false;
        self.group_stmt_root = false;
        self.task_kind_stack = Vec::new();
        self.nest_depth = 0;
        self.share_visiting.borrow_mut().clear();
        self.task_group_depth = 0;
        self.last_block_no_ft = false;
        self.last_block_exits_fn = false;
        self.loop_exit = Vec::new();
    }

    /// 检查流水线：声明 → 内建类型 → 签名 → 析构分析 → 函数体 → 借用后置判定
    fn run(&mut self, prog: &Program) {
        self.run_impl(prog, None);
    }

    fn run_impl(&mut self, prog: &Program, mut cache: Option<&mut crate::fcache::Session>) {
        // S0 插桩（LX_SEMA_PROFILE=1）：逐阶段计时 + 表规模，零开销时可整体删掉
        let prof = profiling_enabled();
        let t_all = std::time::Instant::now();
        let mut t_lap = t_all;
        macro_rules! lap {
            ($name:literal) => {
                if prof {
                    let now = std::time::Instant::now();
                    eprintln!(
                        "[sema] {:<24} {:>8.2} ms",
                        $name,
                        (now - t_lap).as_secs_f64() * 1e3
                    );
                    t_lap = now;
                }
            };
        }
        self.declare(prog);
        lap!("declare");
        self.collect_module_uses(prog);
        lap!("collect_module_uses");
        self.install_builtin_types();
        lap!("install_builtin_types");
        self.lower_aliases();
        lap!("lower_aliases");
        self.signatures(prog);
        lap!("signatures");
        self.check_rawbuf_unsafe_share();
        lap!("check_rawbuf_unsafe_share");
        self.check_trait_assoc_bounds(prog);
        lap!("check_trait_assoc_bounds");
        self.check_trait_supertrait_impls();
        lap!("check_trait_supertrait_impls");
        self.check_ord_impls(prog);
        lap!("check_ord_impls");
        self.check_derive_eq_impls(prog);
        lap!("check_derive_eq_impls");
        self.check_derive_hash_impls(prog);
        lap!("check_derive_hash_impls");
        self.drop_analysis(prog);
        lap!("drop_analysis");
        self.infer_globals(prog);
        lap!("infer_globals");
        match cache.as_deref_mut() {
            Some(fc) => self.bodies_cached(prog, fc),
            None => self.bodies(prog),
        }
        lap!("bodies");
        self.check_dyn_traits();
        lap!("check_dyn_traits");
        self.check_consts(prog);
        lap!("check_consts");
        self.resolve_borrows();
        lap!("resolve_borrows");
        self.suspend_analysis();
        lap!("suspend_analysis");
        let _ = t_lap; // 最后一跳之后不再读，避免 unused_assignments
        if prof {
            eprintln!(
                "[sema] {:<24} {:>8.2} ms  (items={})",
                "TOTAL",
                t_all.elapsed().as_secs_f64() * 1e3,
                prog.items.len()
            );
            self.profile_shape();
        }
    }

    /// S0 插桩：打印全局表规模，用于估算 `PreludeEnv` 的 fork（克隆）成本。
    fn profile_shape(&self) {
        let rows: [(&str, usize); 18] = [
            ("fns", self.fns.len()),
            ("methods", self.methods.len()),
            ("structs", self.structs.len()),
            ("enums", self.enums.len()),
            ("extern_types", self.extern_types.len()),
            ("type_aliases", self.type_aliases.len()),
            ("consts", self.consts.len()),
            ("globals", self.globals.len()),
            ("traits", self.traits.len()),
            ("trait_impls", self.trait_impls.len()),
            ("trait_impl_sites", self.trait_impl_sites.len()),
            ("trait_defaults", self.trait_defaults.len()),
            ("trait_assocs", self.trait_assocs.len()),
            ("drop_infos", self.drop_infos.len()),
            ("module_uses", self.module_uses.len()),
            ("use_bindings", self.use_bindings.len()),
            ("pub_keys", self.pub_keys.len()),
            ("suspend_edges", self.suspend_edges.len()),
        ];
        let s: Vec<String> = rows.iter().map(|(k, v)| format!("{k}={v}")).collect();
        eprintln!("[sema] tables: {}", s.join(" "));
    }

    /// M7（§16.3 真挂起）：传染分析 + E0408/E0409 后检查。
    ///
    /// `yield_now` 是唯一挂起源；await 链上可达它的 async fn 才会真挂起。
    /// 边在检查期收集（caller → callee），前向引用（callee 后定义）使得
    /// E0408/E0409 必须等到全图确定后统一判定——与 E0406/E0407 后检查同模式。
    fn suspend_analysis(&mut self) {
        let edges = std::mem::take(&mut self.suspend_edges);
        // 不动点：yield_now 直接挂起；await 过 suspending fn 的 fn 跟着挂起。
        // 分层检查：种子里带基线已判定的 suspending 集合（基线边已闭包）。
        let mut susp: std::collections::HashSet<String> = std::mem::take(&mut self.suspending);
        loop {
            let mut changed = false;
            for (caller, callees) in &edges {
                if susp.contains(caller) {
                    continue;
                }
                if callees
                    .iter()
                    .any(|c| is_suspend_origin(c) || susp.contains(c))
                {
                    susp.insert(caller.clone());
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let sites = std::mem::take(&mut self.await_sites);
        for site in sites {
            let Some(callee) = site.callee else { continue };
            if !(is_suspend_origin(&callee) || susp.contains(&callee)) {
                continue;
            }
            if !site.stmt_site || site.nested {
                let what = if callee == METHOD_AWAIT_ORIGIN {
                    "异步方法调用".to_string()
                } else {
                    format!("`{callee}`")
                };
                self.err_at(
                    "E0408",
                    format!(
                        "内层 {what} 会真挂起，`.await` 不能出现在嵌套位置（表达式中间，或 if/while/for/loop/match 与 `let` 绑定的 `task_group` 块内）：先 `let x = ...await` 提到语句位置（语句位置的 `task_group` 组体顶层是允许位置）"
                    ),
                    site.span,
                );
            } else if site.task_kind == Some(1) {
                // M9（§17.5）：`spawn_blocking` 的任务体也可以挂起——阻塞池
                // 有自己的队列，挂起后再入队就回到阻塞池（lx_task_resubmit）。
                // `spawn_thread` 是一次性 OS 线程，没有可回的队列，仍拒。
                self.err_at(
                    "E0409",
                    format!(
                        "`spawn_thread` 的任务体不支持真挂起的 `.await`（`{callee}` 含挂起源）：线程跑完即退，没有执行器队列可回，挂起后无法被唤醒。请改用 `spawn` 或 `spawn_blocking`，或等内层完成后同步取值"
                    ),
                    site.span,
                );
            }
        }
        // 留下冻结结果：`PreludeEnv::build` 之后它随基线克隆进每个块
        self.suspending = susp;
    }
}

impl Checker {
    /// 预置内建泛型类型。用户定义同名类型时以用户的为准（SPEC §11）
    fn install_builtin_types(&mut self) {
        if !self.enums.contains_key("Option") {
            self.enums.insert(
                "Option".into(),
                EnumInfo {
                    generics: vec!["T".into()],
                    variants: vec![
                        ("Some".into(), VarFields::Tuple(vec![Ty::Param("T".into())])),
                        ("None".into(), VarFields::Unit),
                    ],
                    is_copy: false,
                    span: Span::default(),
                },
            );
        }
        if !self.enums.contains_key("Result") {
            self.enums.insert(
                "Result".into(),
                EnumInfo {
                    generics: vec!["T".into(), "E".into()],
                    variants: vec![
                        ("Ok".into(), VarFields::Tuple(vec![Ty::Param("T".into())])),
                        ("Err".into(), VarFields::Tuple(vec![Ty::Param("E".into())])),
                    ],
                    is_copy: false,
                    span: Span::default(),
                },
            );
        }
        // M8（§16.7）：超时错误的落地形状。规范写 `Result<T, Timeout<E>>`，
        // 但 v1 的 `Future<T>` 只有一个类型参数、拿不到内层错误类型，`Timeout<E>`
        // 现状下不可表达。取用户拍板的方案 a：内建单变体 `Timeout { Expired }`。
        if !self.enums.contains_key("Timeout") {
            self.enums.insert(
                "Timeout".into(),
                EnumInfo {
                    generics: Vec::new(),
                    variants: vec![("Expired".into(), VarFields::Unit)],
                    is_copy: false,
                    span: Span::default(),
                },
            );
        }
    }

    // ---- 诊断 ----------------------------------------------------------

    fn err(&mut self, code: &'static str, msg: impl Into<String>) {
        let span = self.cur_span;
        self.diags.push(Diag::new(code, msg, span));
    }

    fn err_at(&mut self, code: &'static str, msg: impl Into<String>, span: Span) {
        self.diags.push(Diag::new(code, msg, span));
    }

    // ---- 命名空间 -------------------------------------------------------

    /// 当前模块下 `name` 的绝对键（包根就是裸名字）
    fn key_of(&self, name: &str) -> String {
        if self.mod_path.is_empty() {
            name.to_string()
        } else {
            format!("{}::{}", self.mod_path.join("::"), name)
        }
    }

    /// 源码路径 → 候选绝对键（按优先级）。
    ///
    /// `@a::b` 从包根算；`self::`/`super::` 相对当前模块；不带头的路径先按
    /// 当前模块、逐级祖先、最后包根去找（依赖别名的前缀留到 C13.4）。
    /// 当前包的根在模块路径里的长度：入口包是 0，依赖包是它前缀的段数
    /// （`json` = 1，`json::text` = 2）。
    fn pkg_root_len(&self) -> usize {
        let mut best = 0;
        for p in &self.pkg_prefixes {
            let n = p.split("::").count();
            if n > best
                && n <= self.mod_path.len()
                && p.split("::").zip(&self.mod_path).all(|(a, b)| a == b)
            {
                best = n;
            }
        }
        best
    }

    fn path_keys(&self, segs: &[String]) -> Vec<String> {
        let Some(head) = segs.first() else {
            return Vec::new();
        };
        let floor = self.pkg_root_len();
        match head.as_str() {
            "@" => {
                // `@` 永远指**当前包**的根：入口包是空前缀，依赖包里是别名的下一层
                let mut v = self.mod_path[..floor].to_vec();
                v.extend_from_slice(&segs[1..]);
                vec![v.join("::")]
            }
            "self" => {
                let mut v = self.mod_path.clone();
                v.extend_from_slice(&segs[1..]);
                vec![v.join("::")]
            }
            "super" => {
                let n = segs.iter().take_while(|s| s.as_str() == "super").count();
                let mut base = self.mod_path.clone();
                for _ in 0..n {
                    if base.len() > floor {
                        base.pop();
                    }
                }
                base.extend_from_slice(&segs[n..]);
                vec![base.join("::")]
            }
            _ => {
                let mut out = Vec::new();
                for i in (floor..=self.mod_path.len()).rev() {
                    let mut v = self.mod_path[..i].to_vec();
                    v.extend_from_slice(segs);
                    out.push(v.join("::"));
                }
                // `core` 是全局预置模块，`Result`/`Option` 是根级预置 enum：
                // 依赖包里的裸路径按包边界截断后，仍要能回落到全局根。
                if floor > 0 && matches!(head.as_str(), "core" | "Result" | "Option") {
                    out.push(segs.join("::"));
                }
                out
            }
        }
    }

    /// 裸名字的候选键：模块链 + `use` 绑定
    fn name_keys(&self, name: &str) -> Vec<String> {
        let floor = self.pkg_root_len();
        let mut out = Vec::new();
        for i in (floor..=self.mod_path.len()).rev() {
            let mut v = self.mod_path[..i].to_vec();
            v.push(name.to_string());
            out.push(v.join("::"));
        }
        // 模块作用域的 `use` 绑定（由内向外）
        for i in (floor..=self.mod_path.len()).rev() {
            let mk = self.mod_path[..i].join("::");
            if let Some(m) = self.module_uses.get(&mk) {
                if let Some(k) = m.get(name) {
                    if !out.contains(k) {
                        out.push(k.clone());
                    }
                }
            }
        }
        if let Some(p) = self.use_bindings.get(name) {
            let k = p.join("::");
            if !out.contains(&k) {
                out.push(k);
            }
        }
        if floor > 0 && matches!(name, "Result" | "Option") {
            out.push(name.to_string());
        }
        out
    }

    /// 预收集所有模块作用域的 `use` 绑定（`declare` 之后、`signatures` 之前）。
    fn collect_module_uses(&mut self, prog: &Program) {
        for item in &prog.items {
            match item {
                Item::Use(u) => {
                    let Some(last) = u.path.last().cloned() else {
                        continue;
                    };
                    let bind = u.alias.clone().unwrap_or(last);
                    let resolved = self.resolve_path(&u.path).or_else(|| {
                        self.path_keys(&u.path)
                            .into_iter()
                            .find(|k| self.type_aliases.contains_key(k))
                    });
                    if let Some(k) = resolved {
                        let mk = self.mod_path.join("::");
                        self.module_uses
                            .entry(mk)
                            .or_default()
                            .insert(bind.clone(), k.clone());
                        let segs: Vec<String> = k.split("::").map(|s| s.to_string()).collect();
                        self.const_inits.use_bindings.insert(bind, segs);
                    }
                }
                Item::Mod(m) => {
                    if let Some(inner) = &m.items {
                        let dummy = Program {
                            items: inner.clone(),
                            pkg_deps: Vec::new(),
                            pkg_prefixes: Vec::new(),
                        };
                        self.mod_path.push(m.name.clone());
                        self.collect_module_uses(&dummy);
                        self.mod_path.pop();
                    }
                }
                _ => {}
            }
        }
    }

    fn struct_of(&self, name: &str) -> Option<&StructInfo> {
        self.struct_key_of(name).and_then(|k| self.structs.get(&k))
    }

    /// 按短名解析 struct 键：先走当前模块/use 视角，再按「模块后缀唯一」兜底
    /// （`FfiError` → `core::ffi::FfiError`，同 `enum_key_of` 的口径）。
    fn struct_key_of(&self, name: &str) -> Option<String> {
        if let Some(k) = self
            .keys_for(name)
            .into_iter()
            .find(|k| self.structs.contains_key(k))
        {
            return Some(k);
        }
        let suffix = format!("::{name}");
        let mut hits = self.structs.keys().filter(|k| k.ends_with(&suffix));
        let first = hits.next()?.clone();
        if hits.next().is_some() {
            return None;
        }
        Some(first)
    }

    fn enum_of(&self, name: &str) -> Option<&EnumInfo> {
        self.keys_for(name)
            .into_iter()
            .find_map(|k| self.enums.get(&k))
    }

    fn fn_of(&self, name: &str) -> Option<&FnInfo> {
        self.keys_for(name)
            .into_iter()
            .find_map(|k| self.fns.get(&k))
    }

    fn const_of(&self, name: &str) -> Option<&Ty> {
        self.keys_for(name)
            .into_iter()
            .find_map(|k| self.consts.get(&k))
    }

    fn global_of(&self, name: &str) -> Option<&(Ty, bool)> {
        self.keys_for(name)
            .into_iter()
            .find_map(|k| self.globals.get(&k))
    }

    /// 当前作用域是否已声明同名用户类型（struct/enum/type alias）。
    /// 用于内建类型名（如 `Box`）与用户既有声明共存：用户类型优先。
    fn user_type_named(&self, name: &str) -> bool {
        self.keys_for(name).iter().any(|k| {
            self.structs.contains_key(k)
                || self.enums.contains_key(k)
                || self.type_aliases.contains_key(k)
        })
    }

    /// 名字可能已经是全路径键（`a::b`），也可能只是裸名字
    fn keys_for(&self, name: &str) -> Vec<String> {
        if name.contains("::") {
            vec![name.to_string()]
        } else {
            self.name_keys(name)
        }
    }

    /// 按短名解析 enum 键：先精确匹配，再按「模块后缀唯一」匹配
    /// （`Ordering` → `core::ord::Ordering`）。预置库的公开 enum 在模块里，
    /// 用户代码只写短名；有歧义（两个模块都有同名 enum）就不猜。
    fn enum_key_of(&self, name: &str) -> Option<String> {
        if self.enums.contains_key(name) {
            return Some(name.to_string());
        }
        let suffix = format!("::{name}");
        let mut hits = self.enums.keys().filter(|k| k.ends_with(&suffix));
        let first = hits.next()?.clone();
        if hits.next().is_some() {
            return None;
        }
        Some(first)
    }

    /// `key` 所在模块（去掉最后一段）；包根项返回空串
    fn key_module(key: &str) -> &str {
        match key.rfind("::") {
            Some(i) => &key[..i],
            None => "",
        }
    }

    /// 可见性：标了 `pub` 的项整包可见；其余只对「自己模块 + 其子模块」可见。
    /// 包根项没标 `pub` 时等于是整个包都在它的子树里，本来就能看见。
    fn is_visible(&self, key: &str) -> bool {
        // 实例化 trait 键（`Convert<i64>`）按基键判可见性
        if let Some(base) = self.trait_base_of.get(key) {
            return self.is_visible(base);
        }
        let owner = Self::key_module(key);
        if owner.is_empty() || self.pub_keys.contains(key) {
            return true;
        }
        let cur = self.mod_path.join("::");
        cur == owner || cur.starts_with(&format!("{owner}::"))
    }

    /// 跨模块访问了私有项就报 `LX0277`，返回是否通过（通过才继续用这个键）。
    fn require_visible(&mut self, key: &str, span: Span, what: &str) -> bool {
        if self.is_visible(key) {
            return true;
        }
        let owner = Self::key_module(key).replace("::", "::");
        let leaf = key.rsplit("::").next().unwrap_or(key);
        self.err_at(
            "LX0277",
            format!("`{leaf}` 是模块 `{owner}` 的私有{what}，跨模块访问需要在定义处写 `pub`"),
            span,
        );
        false
    }

    /// 把路径段解析成某个具体键（用于限定名调用）
    fn resolve_path(&self, segs: &[String]) -> Option<String> {
        self.path_keys(segs).into_iter().find(|k| {
            self.fns.contains_key(k)
                || self.consts.contains_key(k)
                || self.globals.contains_key(k)
                || self.structs.contains_key(k)
                || self.enums.contains_key(k)
                || self.traits.contains_key(k)
        })
    }

    /// 源码里的 trait 路径 → 已登记 trait 键（内建 trait 为裸名，用户 trait 为模块全路径键）。
    fn resolve_trait_path(&self, path: &[String]) -> Option<String> {
        let mut keys = if path.len() == 1 {
            self.name_keys(&path[0])
        } else {
            self.path_keys(path)
        };
        // 依赖包里的派生 impl / 显式 impl 写的是裸内建 trait 名（`Eq`/`Hash`/...）。
        // `name_keys` 在包边界会截断到 `pkg::Eq`，找不到根作用域的内建 trait，
        // 导致下游包消费 `#[derive(Eq)]` 类型报 `LX0249 未定义 Eq`。
        if path.len() == 1
            && matches!(
                path[0].as_str(),
                "Display" | "Eq" | "Ord" | "Hash" | "IntoIterator" | "Copy"
            )
            && !keys.iter().any(|k| k == &path[0])
        {
            keys.push(path[0].clone());
        }
        keys.into_iter().find(|k| self.traits.contains_key(k))
    }

    /// 规范化实例化 trait 键：非泛型 trait 保持基键（既有键/诊断不变），
    /// 泛型 trait 追加实参渲染：`Convert<i64>` / `Batch<str>`。
    fn trait_inst_key(&self, base: &str, args: &[Ty]) -> String {
        if args.is_empty() {
            base.to_string()
        } else {
            format!(
                "{}<{}>",
                base,
                args.iter()
                    .map(|t| t.render())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    }

    /// 解析一个 trait 引用（路径 + 可选泛型实参），返回可用于查表的 trait 键。
    /// 未知 trait 返回 None（由调用方按原路径文本报 LX0249）；实参个数错误直接报 LX0238。
    fn resolve_trait_ref(
        &mut self,
        tr: &TraitRef,
        generics: &[String],
        span: Span,
    ) -> Option<String> {
        let base = self.resolve_trait_path(&tr.path)?;
        if !self.is_visible(&base) {
            self.require_visible(&base, span, " trait");
            return None;
        }
        let params = self.trait_generics.get(&base).cloned().unwrap_or_default();
        if params.is_empty() {
            if !tr.args.is_empty() {
                self.err_at(
                    "LX0238",
                    format!(
                        "trait `{base}` 不是泛型 trait，不能给类型实参（实际给了 {} 个）",
                        tr.args.len()
                    ),
                    span,
                );
                return None;
            }
            return Some(base);
        }
        if tr.args.len() != params.len() {
            self.err_at(
                "LX0238",
                format!(
                    "trait `{base}` 需要 {} 个类型实参，实际给了 {} 个",
                    params.len(),
                    tr.args.len()
                ),
                span,
            );
            return None;
        }
        let mut arg_tys = Vec::new();
        for a in &tr.args {
            arg_tys.push(self.lower_ty(a, generics, span));
        }
        // 泛型参数自带的约束：把实参按 trait 参数名替换后校验（如 `trait Foo<T: Display>`）
        let subst_ast: HashMap<String, Type> = params
            .iter()
            .zip(tr.args.iter())
            .map(|(p, a)| (p.name.clone(), a.clone()))
            .collect();
        for (p, at) in params.iter().zip(arg_tys.iter()) {
            for b in &p.bounds {
                let b2 = subst_trait_ref(b, &subst_ast);
                let bkey = self
                    .resolve_trait_ref(&b2, generics, span)
                    .unwrap_or_else(|| {
                        b2.path
                            .iter()
                            .filter(|s| s.as_str() != "@" && s.as_str() != "self")
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("::")
                    });
                if !at.is_error() && !self.satisfies(at, &bkey) {
                    self.err_at(
                        "LX0255",
                        format!(
                            "trait `{base}` 的类型实参 {} 不满足 `{}: {}` 约束",
                            at.render(),
                            p.name,
                            bkey
                        ),
                        span,
                    );
                }
            }
        }
        let key = self.trait_inst_key(&base, &arg_tys);
        self.ensure_trait_instance(&base, &key, tr, &arg_tys, generics, span);
        Some(key)
    }

    /// 首次遇到 `base<Args>` 时把 trait 的方法签名、默认体、关联类型、父 trait
    /// 按实参替换后登记到实例键下，后续查表全部沿用按字符串键的既有路径。
    fn ensure_trait_instance(
        &mut self,
        base: &str,
        key: &str,
        tr: &TraitRef,
        arg_tys: &[Ty],
        generics: &[String],
        span: Span,
    ) {
        if self.trait_base_of.contains_key(key) {
            return;
        }
        self.trait_base_of.insert(key.to_string(), base.to_string());
        self.trait_inst_args
            .insert(key.to_string(), arg_tys.to_vec());
        let params = self.trait_generics.get(base).cloned().unwrap_or_default();
        let mut subst_ast: HashMap<String, Type> = HashMap::new();
        for (i, p) in params.iter().enumerate() {
            let ast = arg_tys
                .get(i)
                .and_then(ty_to_ast)
                .or_else(|| tr.args.get(i).cloned());
            if let Some(a) = ast {
                subst_ast.insert(p.name.clone(), a);
            }
        }
        if let Some(raw_sigs) = self.trait_method_sigs.get(base).cloned() {
            let mut sigs = HashMap::new();
            for (n, sig) in raw_sigs {
                let mut s = sig.clone();
                for p in &mut s.params {
                    if let Some(t) = &mut p.ty {
                        *t = subst_ast_type(t, &subst_ast);
                    }
                }
                if let Some(r) = &mut s.ret {
                    *r = subst_ast_type(r, &subst_ast);
                }
                for g in &mut s.generics {
                    for b in &mut g.bounds {
                        *b = subst_trait_ref(b, &subst_ast);
                    }
                }
                sigs.insert(n, s);
            }
            self.trait_method_sigs.insert(key.to_string(), sigs);
        }
        if let Some(raw_defs) = self.trait_defaults.get(base).cloned() {
            let mut defs = HashMap::new();
            for (n, sig) in raw_defs {
                let mut s = sig.clone();
                for p in &mut s.params {
                    if let Some(t) = &mut p.ty {
                        *t = subst_ast_type(t, &subst_ast);
                    }
                }
                if let Some(r) = &mut s.ret {
                    *r = subst_ast_type(r, &subst_ast);
                }
                for g in &mut s.generics {
                    for b in &mut g.bounds {
                        *b = subst_trait_ref(b, &subst_ast);
                    }
                }
                defs.insert(n, s);
            }
            self.trait_defaults.insert(key.to_string(), defs);
        }
        if let Some(names) = self.trait_assocs.get(base).cloned() {
            self.trait_assocs.insert(key.to_string(), names);
        }
        if let Some(raw_defaults) = self.trait_assoc_defaults.get(base).cloned() {
            let mapped = raw_defaults
                .into_iter()
                .map(|(n, t)| (n, subst_ast_type(&t, &subst_ast)))
                .collect();
            self.trait_assoc_defaults.insert(key.to_string(), mapped);
        }
        if let Some(raw_bounds) = self.trait_assoc_bound_refs.get(base).cloned() {
            let mut mapped: HashMap<String, Vec<String>> = HashMap::new();
            for (an, refs) in raw_bounds {
                let mut keys = Vec::new();
                for r in refs {
                    let r2 = subst_trait_ref(&r, &subst_ast);
                    let k = self
                        .resolve_trait_ref(&r2, generics, span)
                        .unwrap_or_else(|| {
                            r2.path
                                .iter()
                                .filter(|s| s.as_str() != "@" && s.as_str() != "self")
                                .cloned()
                                .collect::<Vec<_>>()
                                .join("::")
                        });
                    keys.push(k);
                }
                mapped.insert(an, keys);
            }
            self.trait_assoc_bounds.insert(key.to_string(), mapped);
        }
        let raw_supers = self.trait_super_refs.get(base).cloned().unwrap_or_default();
        let mut sup_keys = Vec::new();
        let mut ancestors = Vec::new();
        for sr in raw_supers {
            let sr2 = subst_trait_ref(&sr, &subst_ast);
            let pk = self
                .resolve_trait_ref(&sr2, generics, span)
                .unwrap_or_else(|| {
                    sr2.path
                        .iter()
                        .filter(|s| s.as_str() != "@" && s.as_str() != "self")
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("::")
                });
            if !sup_keys.contains(&pk) {
                sup_keys.push(pk.clone());
            }
            if !ancestors.contains(&pk) {
                ancestors.push(pk.clone());
            }
            if let Some(anc) = self.trait_ancestors.get(&pk).cloned() {
                for a in anc {
                    if !ancestors.contains(&a) {
                        ancestors.push(a);
                    }
                }
            }
        }
        self.trait_supers.insert(key.to_string(), sup_keys);
        self.trait_ancestors.insert(key.to_string(), ancestors);
        if !self.traits.contains_key(key)
            && let Some(methods) = self.traits.get(base).cloned()
        {
            self.traits.insert(key.to_string(), methods);
        }
    }

    /// 泛型参数约束的 trait 路径按当前模块上下文解析成 trait 键（未解析到的保留路径文本，
    /// 交由后续约束检查/调用点报错）。
    fn resolve_bounds(&mut self, g: &[GenericParam], span: Span) -> Vec<(String, Vec<String>)> {
        self.resolve_bounds_with(g, &[], span)
    }

    /// 与 `resolve_bounds` 相同，但把 `extra`（如 trait 自己的泛型参数名）也放进
    /// 解析 trait 引用实参时可见的泛型名集合：trait 方法的 `U: Convert<T>` 需要它。
    fn resolve_bounds_with(
        &mut self,
        g: &[GenericParam],
        extra: &[String],
        span: Span,
    ) -> Vec<(String, Vec<String>)> {
        let mut gnames = generic_names(g);
        for e in extra {
            if !gnames.contains(e) {
                gnames.push(e.clone());
            }
        }
        g.iter()
            .map(|p| {
                (
                    p.name.clone(),
                    p.bounds
                        .iter()
                        .map(|b| {
                            self.resolve_trait_ref(b, &gnames, span).unwrap_or_else(|| {
                                b.path
                                    .iter()
                                    .filter(|s| s.as_str() != "@" && s.as_str() != "self")
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join("::")
                            })
                        })
                        .collect(),
                )
            })
            .collect()
    }

    // ---- 第一遍：名字 ---------------------------------------------------

    fn declare(&mut self, prog: &Program) {
        self.const_inits.pkg_prefixes = self.pkg_prefixes.clone();
        for item in &prog.items {
            match item {
                Item::Fn(f) => {
                    let key = self.key_of(&f.name);
                    if f.is_pub {
                        self.pub_keys.insert(key.clone());
                    }
                    if self.fns.contains_key(&key) {
                        self.err_at("LX0231", format!("函数 `{}` 重复定义", f.name), f.span);
                    }
                    self.fns.insert(key, FnInfo::default());
                }
                Item::Struct(s) => {
                    let key = self.key_of(&s.name);
                    if s.is_pub {
                        self.pub_keys.insert(key.clone());
                    }
                    if s.is_unsafe_share {
                        self.unsafe_share.insert(key.clone());
                    }
                    if self.structs.contains_key(&key)
                        || self.type_aliases.contains_key(&key)
                        || self.extern_types.contains(&key)
                    {
                        self.err_at("LX0231", format!("类型 `{}` 重复定义", s.name), s.span);
                    }
                    self.structs.insert(
                        key,
                        StructInfo {
                            is_copy: s.is_copy,
                            span: s.span,
                            ..Default::default()
                        },
                    );
                }
                Item::Enum(e) => {
                    let key = self.key_of(&e.name);
                    if e.is_pub {
                        self.pub_keys.insert(key.clone());
                    }
                    if e.is_unsafe_share {
                        self.unsafe_share.insert(key.clone());
                    }
                    if self.enums.contains_key(&key)
                        || self.type_aliases.contains_key(&key)
                        || self.extern_types.contains(&key)
                    {
                        self.err_at("LX0231", format!("类型 `{}` 重复定义", e.name), e.span);
                    }
                    self.enums.insert(
                        key,
                        EnumInfo {
                            is_copy: e.is_copy,
                            span: e.span,
                            ..Default::default()
                        },
                    );
                }
                Item::TypeAlias(t) => {
                    let key = self.key_of(&t.name);
                    if t.is_pub {
                        self.pub_keys.insert(key.clone());
                    }
                    if self.structs.contains_key(&key)
                        || self.enums.contains_key(&key)
                        || self.type_aliases.contains_key(&key)
                        || self.extern_types.contains(&key)
                    {
                        self.err_at("LX0231", format!("类型 `{}` 重复定义", t.name), t.span);
                    }
                    self.type_aliases.insert(
                        key.clone(),
                        AliasInfo {
                            ty: t.ty.clone(),
                            module: self.mod_path.clone(),
                            span: t.span,
                            generics: t.generics.iter().map(|g| g.name.clone()).collect(),
                        },
                    );
                    self.alias_order.push(key);
                }
                Item::ExternType(t) => {
                    let key = self.key_of(&t.name);
                    if t.is_pub {
                        self.pub_keys.insert(key.clone());
                    }
                    if self.structs.contains_key(&key)
                        || self.enums.contains_key(&key)
                        || self.type_aliases.contains_key(&key)
                        || self.extern_types.contains(&key)
                    {
                        self.err_at("LX0231", format!("类型 `{}` 重复定义", t.name), t.span);
                    }
                    self.extern_type_generics
                        .insert(key.clone(), t.generics.len());
                    self.extern_types.insert(key);
                }
                Item::Const(c) => {
                    let key = self.key_of(&c.name);
                    if c.is_pub {
                        self.pub_keys.insert(key.clone());
                    }
                    let _ = self.consts.insert(key.clone(), Ty::Error);
                    // `[T; N]` 里的 `N` 可能引用常量（含声明在后面的），初值先登记齐；
                    // 求值器自己按声明处的模块视角解析裸名字，并检测循环引用。
                    self.const_inits
                        .insert(key, self.mod_path.clone(), c.value.clone());
                }
                Item::GlobalLet(g) => {
                    let key = self.key_of(&g.name);
                    if g.is_pub {
                        self.pub_keys.insert(key.clone());
                    }
                    let _ = self.globals.insert(key, (Ty::Error, g.is_mut));
                }
                Item::Trait(t) => {
                    let key = self.key_of(&t.name);
                    if t.is_pub {
                        self.pub_keys.insert(key.clone());
                    }
                    let builtin = matches!(
                        t.name.as_str(),
                        "Display" | "Eq" | "Hash" | "Ord" | "IntoIterator"
                    );
                    if self.traits.contains_key(&key) && !builtin {
                        self.err_at("LX0231", format!("trait `{}` 重复定义", t.name), t.span);
                    }
                    self.traits.entry(key).or_default();
                }
                Item::Mod(m) => {
                    let dummy = Program {
                        items: m.items.clone().unwrap_or_default(),
                        pkg_deps: Vec::new(),
                        pkg_prefixes: Vec::new(),
                    };
                    self.mod_path.push(m.name.clone());
                    self.declare(&dummy);
                    self.mod_path.pop();
                }
                _ => {}
            }
        }
    }

    // ---- 第二遍：签名 ---------------------------------------------------

    fn register_trait_shell(&mut self, t: &crate::ast::TraitDecl) {
        let key = self.key_of(&t.name);
        self.trait_generics.insert(key.clone(), t.generics.clone());
        self.trait_super_refs.insert(key.clone(), t.supers.clone());
        self.traits.insert(
            key.clone(),
            t.methods.iter().map(|m| m.name.clone()).collect(),
        );
        self.trait_method_sigs.insert(
            key.clone(),
            t.methods
                .iter()
                .map(|m| (m.name.clone(), m.clone()))
                .collect(),
        );
        let mut defaults = HashMap::new();
        for m in &t.methods {
            if m.body.is_some() {
                defaults.insert(m.name.clone(), m.clone());
            }
        }
        self.trait_defaults.insert(key.clone(), defaults);
        self.trait_assocs.insert(
            key.clone(),
            t.assocs.iter().map(|a| a.name.clone()).collect(),
        );
        let mut assoc_defaults = HashMap::new();
        for a in &t.assocs {
            if let Some(d) = &a.default {
                assoc_defaults.insert(a.name.clone(), d.clone());
            }
        }
        self.trait_assoc_defaults
            .insert(key.clone(), assoc_defaults);
        let mut assoc_bounds = HashMap::new();
        let mut assoc_bound_refs = HashMap::new();
        let gnames = generic_names(&t.generics);
        for a in &t.assocs {
            if !a.bounds.is_empty() {
                assoc_bound_refs.insert(a.name.clone(), a.bounds.clone());
                let resolved: Vec<String> = a
                    .bounds
                    .iter()
                    .map(|bd| {
                        self.resolve_trait_ref(bd, &gnames, t.span)
                            .unwrap_or_else(|| bd.path.last().cloned().unwrap_or_default())
                    })
                    .collect();
                assoc_bounds.insert(a.name.clone(), resolved);
            }
        }
        self.trait_assoc_bounds.insert(key.clone(), assoc_bounds);
        self.trait_assoc_bound_refs
            .insert(key.clone(), assoc_bound_refs);
        self.trait_supers.entry(key.clone()).or_default();
        self.trait_ancestors.entry(key).or_default();
    }

    /// 解析 `trait B: A + C` 的直接父接口：父 trait 必须已声明（或为内建），
    /// 重名去重并保留源序；父链展开在 `compute_trait_ancestors` 里统一做。
    fn resolve_trait_supers(&mut self, t: &crate::ast::TraitDecl) {
        let key = self.key_of(&t.name);
        let gnames = generic_names(&t.generics);
        let mut supers: Vec<String> = Vec::new();
        for p in &t.supers {
            let Some(name) = self.resolve_trait_ref(p, &gnames, t.span) else {
                let shown = p.render();
                self.err_at(
                    "LX0249",
                    format!("trait `{}` 继承的父 trait `{shown}` 未定义", t.name),
                    t.span,
                );
                continue;
            };
            if !supers.contains(&name) {
                supers.push(name);
            }
        }
        self.trait_supers.insert(key, supers);
    }

    fn compute_trait_ancestors(&mut self, t: &crate::ast::TraitDecl) {
        let key = self.key_of(&t.name);
        let mut out: Vec<String> = Vec::new();
        let mut visiting: Vec<String> = vec![key.clone()];
        let mut cycle = false;
        self.collect_trait_ancestors(&key, &mut visiting, &mut out, &mut cycle);
        if cycle {
            self.err_at(
                "LX0259",
                format!("trait `{}` 的继承关系成环", t.name),
                t.span,
            );
        }
        self.trait_ancestors.insert(key, out);
    }

    fn collect_trait_ancestors(
        &self,
        name: &str,
        visiting: &mut Vec<String>,
        out: &mut Vec<String>,
        cycle: &mut bool,
    ) {
        let supers = self.trait_supers.get(name).cloned().unwrap_or_default();
        for p in supers {
            if visiting.contains(&p) {
                *cycle = true;
                continue;
            }
            if out.contains(&p) {
                continue;
            }
            out.push(p.clone());
            visiting.push(p.clone());
            self.collect_trait_ancestors(&p, visiting, out, cycle);
            visiting.pop();
        }
    }

    fn signatures(&mut self, prog: &Program) {
        // trait 先统一登记壳，再解析继承与成员：父 trait 可以声明在子 trait 之后
        //（同一模块内前向引用），也给 impl 校验提供完整的父链。
        for item in &prog.items {
            if let Item::Trait(t) = item {
                self.register_trait_shell(t);
            }
        }
        for item in &prog.items {
            if let Item::Trait(t) = item {
                let _ = self.resolve_bounds(&t.generics, t.span);
                let tgnames = generic_names(&t.generics);
                for m in &t.methods {
                    if m.is_async && m.is_blocking {
                        self.err_at(
                            "LX0302",
                            format!(
                                "`async fn {}` 不能同时标 `blocking`（§17.5：两者互斥）",
                                m.name
                            ),
                            m.span,
                        );
                    }
                    if m.is_async && !m.generics.is_empty() {
                        self.err_at(
                            "LX0301",
                            format!("泛型 `async fn {}` 暂未实现（§16 v0）", m.name),
                            m.span,
                        );
                    }
                    for g in &m.generics {
                        if tgnames.contains(&g.name) {
                            self.err_at(
                                "LX0231",
                                format!(
                                    "trait `{}` 的方法 `{}` 的类型参数 `{}` 与 trait 泛型参数重名",
                                    t.name, m.name, g.name
                                ),
                                m.span,
                            );
                        }
                    }
                    if !m.generics.is_empty() {
                        let _ = self.resolve_bounds_with(&m.generics, &tgnames, m.span);
                        for g in &m.generics {
                            for b in &g.bounds {
                                if self.resolve_trait_path(&b.path).is_none() {
                                    let shown = b
                                        .path
                                        .iter()
                                        .filter(|s| s.as_str() != "@" && s.as_str() != "self")
                                        .cloned()
                                        .collect::<Vec<_>>()
                                        .join("::");
                                    self.err_at(
                                        "LX0249",
                                        format!("未定义的 trait `{shown}`"),
                                        m.span,
                                    );
                                }
                            }
                        }
                    }
                }
                self.resolve_trait_supers(t);
                self.validate_trait_assoc_bounds(t);
            }
        }
        for item in &prog.items {
            if let Item::Trait(t) = item {
                self.compute_trait_ancestors(t);
            }
        }
        for item in &prog.items {
            match item {
                Item::Trait(_) => {}
                Item::Struct(s) => {
                    let generics = generic_names(&s.generics);
                    let mut fields = Vec::new();
                    let mut field_defaults = Vec::new();
                    for f in &s.fields {
                        let ty = self.lower_ty_stored(
                            &f.ty,
                            &generics,
                            s.span,
                            &format!("结构体 `{}` 的字段 `{}`", s.name, f.name),
                        );
                        // unit 能绑不能传：C 后端表达不了 void 字段
                        // （`{.u = lx_f()}` 初始化 void 编不过），字段声明直接拦
                        if matches!(&ty, Ty::Unit) || matches!(&ty, Ty::Tuple(v) if v.is_empty()) {
                            self.err_at(
                                "LX0211",
                                format!(
                                    "结构体 `{}` 的字段 `{}` 不能是 `()` 类型（unit 能绑不能传）",
                                    s.name, f.name
                                ),
                                s.span,
                            );
                        }
                        fields.push((f.name.clone(), ty));
                        field_defaults.push(f.default.clone());
                    }
                    if s.is_copy {
                        for (n, t) in &fields {
                            if !self.class(t).is_copy() {
                                self.err_at(
                                    "LX0205",
                                    format!(
                                        "`copy struct {}` 的字段 `{}` 是 {} 类型，不能复制",
                                        s.name,
                                        n,
                                        self.class(t).name()
                                    ),
                                    s.span,
                                );
                            }
                        }
                    }
                    self.structs.insert(
                        self.key_of(&s.name),
                        StructInfo {
                            generics,
                            fields,
                            field_defaults,
                            is_copy: s.is_copy,
                            span: s.span,
                        },
                    );
                }
                Item::Enum(e) => {
                    let generics = generic_names(&e.generics);
                    let mut variants = Vec::new();
                    for v in &e.variants {
                        let fields = match &v.fields {
                            VariantFields::Unit => VarFields::Unit,
                            VariantFields::Tuple(ts) => VarFields::Tuple(
                                ts.iter()
                                    .map(|t| {
                                        self.lower_ty_stored(
                                            t,
                                            &generics,
                                            e.span,
                                            &format!("枚举 `{}` 的载荷", e.name),
                                        )
                                    })
                                    .collect(),
                            ),
                            VariantFields::Struct(fs) => VarFields::Struct(
                                fs.iter()
                                    .map(|f| {
                                        let ty = self.lower_ty_stored(
                                            &f.ty,
                                            &generics,
                                            e.span,
                                            &format!("枚举 `{}` 的字段 `{}`", e.name, f.name),
                                        );
                                        (f.name.clone(), ty)
                                    })
                                    .collect(),
                            ),
                        };
                        variants.push((v.name.clone(), fields));
                    }
                    if e.is_copy {
                        for (vn, vf) in &variants {
                            let ok = match vf {
                                VarFields::Unit => true,
                                VarFields::Tuple(ts) => ts.iter().all(|t| self.class(t).is_copy()),
                                VarFields::Struct(fs) => {
                                    fs.iter().all(|(_, t)| self.class(t).is_copy())
                                }
                            };
                            if !ok {
                                self.err_at(
                                    "LX0205",
                                    format!(
                                        "`copy enum {}` 的变体 `{}` 含不可复制字段",
                                        e.name, vn
                                    ),
                                    e.span,
                                );
                            }
                        }
                    }
                    self.enums.insert(
                        self.key_of(&e.name),
                        EnumInfo {
                            generics,
                            variants,
                            is_copy: e.is_copy,
                            span: e.span,
                        },
                    );
                }
                Item::Fn(f) => {
                    let generics = generic_names(&f.generics);
                    let fbounds = self.resolve_bounds(&f.generics, f.span);
                    let saved_bounds = std::mem::replace(&mut self.cur_bounds, fbounds.clone());
                    let mut params = Vec::new();
                    for p in &f.params {
                        match &p.ty {
                            Some(t) => params.push(self.lower_ty(t, &generics, f.span)),
                            None => {
                                if p.self_kind.is_none() {
                                    self.err_at("LX0232", "函数参数必须标注类型", f.span);
                                }
                                params.push(Ty::Error);
                            }
                        }
                    }
                    let ret = f
                        .ret
                        .as_ref()
                        .map(|t| {
                            self.lower_ty_stored(
                                t,
                                &generics,
                                f.span,
                                &format!("函数 `{}` 的返回类型", f.name),
                            )
                        })
                        .unwrap_or(Ty::Unit);
                    let ffi = self.analyze_ffi(f, &params, &ret);
                    self.cur_bounds = saved_bounds;
                    let (param_names, param_labels, param_defaults) = param_meta(&f.params);
                    self.fns.insert(
                        self.key_of(&f.name),
                        FnInfo {
                            generics,
                            bounds: fbounds,
                            params,
                            param_names,
                            param_labels,
                            param_defaults,
                            ret,
                            span: f.span,
                            is_blocking: f.is_blocking,
                            is_async: f.is_async,
                            is_extern: f.is_extern,
                            ffi,
                        },
                    );
                }
                Item::Impl(b) => {
                    let tgens: Vec<String> = impl_block_generics(b);
                    let ibounds = self.resolve_bounds(&b.generics, b.target_span());
                    let saved_bounds = std::mem::replace(&mut self.cur_bounds, ibounds);
                    // 别名不能作 impl 目标：别名是透明书写简写，若放过，`impl Text`
                    // 的方法会静默登记到目标类型上（MoonUI 记录的坑），且别名名没有
                    // 自己的方法表。要给目标类型加方法请直接 `impl Widget`。
                    if let Type::Path { path, .. } = &b.target {
                        let alias_hit = if path.len() == 1 {
                            self.name_keys(&path[0])
                                .into_iter()
                                .any(|k| self.type_aliases.contains_key(&k))
                        } else {
                            self.path_keys(path)
                                .into_iter()
                                .any(|k| self.type_aliases.contains_key(&k))
                        };
                        if alias_hit {
                            self.err_at(
                                "LX0251",
                                "`impl` 不能挂在类型别名上：别名只是类型位置的书写简写，不支持定义方法（要加方法请直接 impl 目标类型）",
                                b.target_span(),
                            );
                        }
                    }
                    let target = self.lower_ty(&b.target, &tgens, b.target_span());
                    if matches!(target, Ty::Fn { .. }) {
                        self.err_at(
                            "LX0251",
                            "`impl` 不能挂在函数类型别名上：别名只是类型位置的书写简写，不支持定义方法",
                            b.target_span(),
                        );
                    }
                    // Impl 键设计 v1 §5.1：`impl Pair<i32>` 与 `impl Pair<f64>`
                    // 用指纹键分家，泛型声明 / open-args 保持裸名（回落通道）
                    let key = impl_key(&target);
                    // 关联类型绑定：降低成具体类型，`Self::Item` 方法签名按此回落。
                    let tr_key = match &b.trait_path {
                        Some(tr) => self.resolve_trait_ref(tr, &tgens, b.target_span()),
                        None => None,
                    };
                    let tr_written = b.trait_path.as_ref().map(|tr| tr.render());
                    let tr_name = tr_key.clone();
                    let expected = tr_name
                        .as_ref()
                        .and_then(|n| self.trait_assocs.get(n))
                        .cloned()
                        .unwrap_or_default();
                    let mut assoc_map: HashMap<String, Ty> = HashMap::new();
                    for ab in &b.assocs {
                        let ty = self.lower_ty(&ab.ty, &tgens, b.target_span());
                        if let Some(en) = &tr_name {
                            if !expected.contains(&ab.name) {
                                self.err_at(
                                    "LX0254",
                                    format!("关联类型 `{}` 不属于 trait `{en}`", ab.name),
                                    b.target_span(),
                                );
                            }
                        }
                        // 关联类型界限校验统一在签名登记完成后的
                        // `check_trait_assoc_bounds` 里做（需要 `trait_impls` 完整）。
                        assoc_map.insert(ab.name.clone(), ty);
                    }
                    for exp in &expected {
                        if assoc_map.contains_key(exp) {
                            continue;
                        }
                        // trait 上有默认绑定时回落默认类型，否则仍报缺绑定。
                        let fallback = tr_name
                            .as_ref()
                            .and_then(|n| self.trait_assoc_defaults.get(n))
                            .and_then(|m| m.get(exp));
                        match fallback {
                            Some(d) => {
                                let d = d.clone();
                                let ty = self.lower_ty(&d, &tgens, b.target_span());
                                assoc_map.insert(exp.clone(), ty);
                            }
                            None => self.err_at(
                                "LX0253",
                                format!(
                                    "impl 未提供 trait `{}` 的关联类型 `{exp}`",
                                    tr_name.as_deref().unwrap_or_default()
                                ),
                                b.target_span(),
                            ),
                        }
                    }
                    let impl_k = key.clone().unwrap_or_else(|| target.render());
                    if let Some(en) = &tr_name {
                        if self.trait_method_sigs.contains_key(en) {
                            self.merge_inherited_assocs(
                                &mut assoc_map,
                                prog,
                                &impl_k,
                                en,
                                &target,
                                b.target_span(),
                            );
                        }
                    }
                    let saved_assoc = std::mem::replace(&mut self.cur_assoc, assoc_map.clone());
                    // 用户声明 trait 的 impl 完整性 / 签名校验（内建 trait 各有专门检查，
                    // 如 Hash→LX0314、Ord 空体检查，不走这里）。
                    if let Some(tr_name) = &tr_key {
                        if self.trait_method_sigs.contains_key(tr_name) {
                            self.check_trait_impl_sig(b, tr_name, &tgens);
                            self.trait_impl_assocs
                                .insert((impl_k.clone(), tr_name.clone()), assoc_map.clone());
                            if !tgens.is_empty() {
                                self.trait_impl_target_gens
                                    .insert((impl_k.clone(), tr_name.clone()), tgens.clone());
                            }
                        }
                    }
                    // impl 头上的约束：trait 名必须可用（内建界限或已声明的 trait）
                    for (g, bs) in self.resolve_bounds(&b.generics, b.target_span()) {
                        for tr in &bs {
                            if !self.traits.contains_key(tr.as_str())
                                && !matches!(
                                    tr.as_str(),
                                    "Display" | "Eq" | "Ord" | "IntoIterator" | "Copy" | "Hash"
                                )
                            {
                                self.err_at(
                                    "LX0249",
                                    format!("未定义的 trait `{tr}`（`{g}: {tr}`）"),
                                    b.target_span(),
                                );
                            }
                        }
                    }
                    if let (Some(_tr), Some(k)) = (&b.trait_path, &key) {
                        // trait 必须已声明（内建的 Display/Eq/IntoIterator 始终可用）
                        if let Some(tr_name) = &tr_key {
                            if self.is_visible(tr_name) {
                                self.trait_impls
                                    .entry(k.clone())
                                    .or_default()
                                    .push(tr_name.clone());
                                if let Some(tr) = &b.trait_path {
                                    let base = self
                                        .trait_base_of
                                        .get(tr_name)
                                        .cloned()
                                        .unwrap_or_else(|| tr_name.clone());
                                    let args: Vec<Ty> = tr
                                        .args
                                        .iter()
                                        .map(|a| self.lower_ty(a, &tgens, b.target_span()))
                                        .collect();
                                    self.trait_impl_refs
                                        .entry(k.clone())
                                        .or_default()
                                        .push((base, args));
                                }
                                // 泛型 impl 的 trait 泛型实参模板（如 `impl<U> Convert<U> for Wrap<U>`）
                                if !tgens.is_empty()
                                    && let Some(tr) = &b.trait_path
                                    && !tr.args.is_empty()
                                {
                                    let base = self
                                        .trait_base_of
                                        .get(tr_name)
                                        .cloned()
                                        .unwrap_or_else(|| tr_name.clone());
                                    let arg_tys: Vec<Ty> = tr
                                        .args
                                        .iter()
                                        .map(|a| self.lower_ty(a, &tgens, b.target_span()))
                                        .collect();
                                    self.generic_trait_impls
                                        .entry(k.clone())
                                        .or_default()
                                        .push((base, arg_tys));
                                }
                                if self.trait_method_sigs.contains_key(tr_name) {
                                    self.trait_impl_sites.push((
                                        k.clone(),
                                        tr_name.clone(),
                                        b.span,
                                    ));
                                }
                                // `impl Hash` 的方法签名有硬要求（设计稿 §4.1）：
                                // 键的哈希是表的正确性前提，签名不对当场报 LX0314。
                                if tr_name == "Hash" {
                                    self.check_hash_impl_sig(b);
                                }
                            } else {
                                self.require_visible(tr_name, b.target_span(), " trait");
                            }
                        } else {
                            // 已知 trait 的实参个数错误已由 resolve_trait_ref 报 LX0238，
                            // 不再重复报「未定义」。
                            let known = b
                                .trait_path
                                .as_ref()
                                .and_then(|p| self.resolve_trait_path(&p.path))
                                .is_some();
                            if !known {
                                let shown = tr_written.clone().unwrap_or_default();
                                self.err_at(
                                    "LX0249",
                                    format!("未定义的 trait `{shown}`"),
                                    b.target_span(),
                                );
                            }
                        }
                    }
                    for m in &b.methods {
                        if m.is_async {
                            let unsupported = if !m.generics.is_empty() || !tgens.is_empty() {
                                Some("泛型 impl / 泛型 async 方法")
                            } else if !matches!(target, Ty::Named { .. }) {
                                Some("内建类型上的 async 方法")
                            } else {
                                None
                            };
                            if let Some(what) = unsupported {
                                self.err_at(
                                    "LX0301",
                                    format!(
                                        "`async fn {}` 暂不支持{what}（§16 v0 仅支持非泛型用户类型 impl）",
                                        m.name
                                    ),
                                    m.span,
                                );
                            }
                        }
                        let own_generics = generic_names(&m.generics);
                        let mut generics = own_generics.clone();
                        for g in &tgens {
                            if !generics.contains(g) {
                                generics.push(g.clone());
                            }
                        }
                        let mut params = Vec::new();
                        let mut self_kind = None;
                        for p in &m.params {
                            if let Some(k) = p.self_kind {
                                self_kind = Some(k);
                                continue;
                            }
                            match &p.ty {
                                Some(t) => params.push(self.lower_ty(t, &generics, m.span)),
                                None => {
                                    self.err_at("LX0232", "方法参数必须标注类型", m.span);
                                    params.push(Ty::Error);
                                }
                            }
                        }
                        let ret = m
                            .ret
                            .as_ref()
                            .map(|t| {
                                self.lower_ty_stored(
                                    t,
                                    &generics,
                                    m.span,
                                    &format!("方法 `{}` 的返回类型", m.name),
                                )
                            })
                            .unwrap_or(Ty::Unit);
                        if let Some(name) = &key {
                            let from_core =
                                self.mod_path.first().map(|s| s == "core").unwrap_or(false);
                            // 用户 impl 可以覆盖 core 预置方法（标准库迁移通道，§6.19）；
                            // 两个用户 impl 重名、或 core 内部重名仍然报错。
                            let overrides_core = self
                                .methods
                                .get(&(name.clone(), m.name.clone()))
                                .map(|old| old.from_core && !from_core)
                                .unwrap_or(false);
                            if self.methods.contains_key(&(name.clone(), m.name.clone()))
                                && m.name != "drop"
                                && !overrides_core
                            {
                                // 重复的 drop 由 drop_analysis 统一报 E0202（§2.1），避免同一处两码
                                self.err_at(
                                    "LX0231",
                                    format!(
                                        "类型 `{}` 上方法 `{}` 重复定义",
                                        target.render(),
                                        m.name
                                    ),
                                    m.span,
                                );
                            }
                            let (param_names, param_labels, param_defaults) = param_meta(&m.params);
                            let mbounds = self.resolve_bounds_with(&m.generics, &tgens, m.span);
                            let tbmounds = self.resolve_bounds(&b.generics, b.target_span());
                            self.methods.insert(
                                (name.clone(), m.name.clone()),
                                MethodInfo {
                                    own_generics: own_generics.clone(),
                                    target_generics: tgens.clone(),
                                    bounds: mbounds,
                                    target_bounds: tbmounds,
                                    self_kind,
                                    params,
                                    param_names,
                                    param_labels,
                                    param_defaults,
                                    ret,
                                    span: m.span,
                                    is_blocking: m.is_blocking,
                                    is_async: m.is_async,
                                    from_core,
                                },
                            );
                        }
                    }
                    // trait 默认方法回落：impl 没写的带体默认方法，按默认体登记到本类型上。
                    // 纯签名（无体）的方法仍按现行宽松口径，不强制 impl 必须提供。
                    if let (Some(tr_name), Some(k)) = (&tr_key, &key) {
                        let defaults: Vec<(String, FnSig)> = self
                            .trait_defaults
                            .get(tr_name)
                            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                            .unwrap_or_default();
                        {
                            let provided: HashSet<&str> =
                                b.methods.iter().map(|m| m.name.as_str()).collect();
                            for (dname, dsig) in &defaults {
                                if provided.contains(dname.as_str())
                                    || self.methods.contains_key(&(k.clone(), dname.clone()))
                                {
                                    continue;
                                }
                                let d_own = generic_names(&dsig.generics);
                                let mut dgens = d_own.clone();
                                for g in &tgens {
                                    if !dgens.contains(g) {
                                        dgens.push(g.clone());
                                    }
                                }
                                let mut fparams = Vec::new();
                                let mut dself = None;
                                for p in &dsig.params {
                                    if let Some(sk) = p.self_kind {
                                        dself = Some(sk);
                                        continue;
                                    }
                                    match &p.ty {
                                        Some(t) => {
                                            fparams.push(self.lower_ty(t, &dgens, b.target_span()))
                                        }
                                        None => fparams.push(Ty::Error),
                                    }
                                }
                                let dret = dsig
                                    .ret
                                    .as_ref()
                                    .map(|t| {
                                        self.lower_ty_stored(
                                            t,
                                            &dgens,
                                            b.target_span(),
                                            &format!("默认方法 `{}` 的返回类型", dname),
                                        )
                                    })
                                    .unwrap_or(Ty::Unit);
                                let (param_names, param_labels, param_defaults) =
                                    param_meta(&dsig.params);
                                let dtbmounds = self.resolve_bounds(&b.generics, b.target_span());
                                let dbounds = self.resolve_bounds_with(
                                    &dsig.generics,
                                    &tgens,
                                    b.target_span(),
                                );
                                self.methods.insert(
                                    (k.clone(), dname.clone()),
                                    MethodInfo {
                                        own_generics: d_own,
                                        target_generics: tgens.clone(),
                                        bounds: dbounds,
                                        target_bounds: dtbmounds,
                                        self_kind: dself,
                                        params: fparams,
                                        param_names,
                                        param_labels,
                                        param_defaults,
                                        ret: dret,
                                        span: b.target_span(),
                                        is_blocking: dsig.is_blocking,
                                        is_async: dsig.is_async,
                                        from_core: false,
                                    },
                                );
                            }
                        }
                    }
                    self.cur_assoc = saved_assoc;
                    self.cur_bounds = saved_bounds;
                }
                Item::Const(c) => {
                    let ty = self.lower_ty_stored(
                        &c.ty,
                        &[],
                        c.span,
                        &format!("常量 `{}` 的类型", c.name),
                    );
                    self.consts.insert(self.key_of(&c.name), ty);
                }
                Item::GlobalLet(g) => {
                    // 显式标注先落类型；没标注留 Ty::Error，由 infer_globals 按
                    // 初始化依赖的拓扑顺序从初值推断（见 run 流水线）。
                    let ty = match &g.ty {
                        Some(t) => {
                            let ty = self.lower_ty_stored(
                                t,
                                &[],
                                g.span,
                                &format!("全局 `{}` 的类型", g.name),
                            );
                            if global_ty_invalid(&ty) {
                                self.err_at(
                                    "LX0372",
                                    format!(
                                        "全局变量 `{}` 的类型不能是 {}（借用 / 切片 / 空类型 / Future / 拥有式 trait object 不能作为静态全局存储）",
                                        g.name,
                                        ty.render()
                                    ),
                                    g.span,
                                );
                                Ty::Error
                            } else {
                                ty
                            }
                        }
                        None => Ty::Error,
                    };
                    self.globals.insert(self.key_of(&g.name), (ty, g.is_mut));
                }
                Item::Mod(m) => {
                    let dummy = Program {
                        items: m.items.clone().unwrap_or_default(),
                        pkg_deps: Vec::new(),
                        pkg_prefixes: Vec::new(),
                    };
                    self.mod_path.push(m.name.clone());
                    self.signatures(&dummy);
                    self.mod_path.pop();
                }
                _ => {}
            }
        }
    }

    /// 校验 `impl Ord for P {}`（§11.4.2）。
    ///
    /// 契约：目标必须是**具体 struct**、impl 块必须是**空体**、每个字段都要能比较。
    /// 比较函数由 codegen 按字段声明顺序生成（字符串是字节字典序，其余是数值序），
    /// 因此这里只需守住“生成得出来”这一条，语义本身不归 sema 管。
    ///
    /// 之所以放在 `signatures` 之后单独跑一遍：字段里嵌套的 struct 可能把自己的
    /// `impl Ord` 写在后面，`trait_impls` 要等全部签名登记完才完整。
    fn check_ord_impls(&mut self, prog: &Program) {
        for item in &prog.items {
            match item {
                Item::Mod(m) => {
                    let dummy = Program {
                        items: m.items.clone().unwrap_or_default(),
                        pkg_deps: Vec::new(),
                        pkg_prefixes: Vec::new(),
                    };
                    self.mod_path.push(m.name.clone());
                    self.check_ord_impls(&dummy);
                    self.mod_path.pop();
                }
                Item::Impl(b) => {
                    let is_ord = b
                        .trait_path
                        .as_ref()
                        .and_then(|p| self.resolve_trait_path(&p.path))
                        .is_some_and(|s| s == "Ord");
                    if !is_ord {
                        continue;
                    }
                    let tgens = impl_block_generics(b);
                    let target = self.lower_ty(&b.target, &tgens, b.target_span());
                    let at = b.target_span();
                    if !b.generics.is_empty()
                        || matches!(&target, Ty::Named { args, .. } if !args.is_empty())
                    {
                        self.err_at(
                            "LX0249",
                            "v1 只支持为具体 struct 实现 Ord（`impl<T: Ord> Ord for W<T>` 暂不支持）",
                            at,
                        );
                        continue;
                    }
                    if !b.methods.is_empty() {
                        self.err_at(
                            "LX0249",
                            "`impl Ord for P` 必须是空体：比较函数由编译器按字段声明顺序生成",
                            b.methods[0].span,
                        );
                        continue;
                    }
                    let info = match &target {
                        Ty::Named { name, .. } => self.structs.get(name).cloned(),
                        _ => None,
                    };
                    let Some(info) = info else {
                        self.err_at(
                            "LX0249",
                            format!(
                                "`impl Ord` 只能用在 struct 上（`{}` 不是 struct；enum 的序 v1 未定义）",
                                target.render()
                            ),
                            at,
                        );
                        continue;
                    };
                    for (fname, fty) in &info.fields {
                        if !self.ord_field_ok(fty) {
                            self.err_at(
                                "LX0249",
                                format!(
                                    "字段 `{fname}: {}` 不支持 Ord 比较（可用：整数/浮点/bool/char/str，以及已实现 Ord 的 struct）",
                                    fty.render()
                                ),
                                info.span,
                            );
                        }
                    }
                    // `cmp`：`impl Ord` 的“读三态”入口。签名在这里补齐
                    // （`fn cmp(&self, other: &Self): Ordering`），函数体由 codegen 按字段生成。
                    // 用户先在 `impl P` 里自己写了 `cmp` 就不覆盖（他那份说了算）。
                    if let Ty::Named { name, .. } = &target {
                        // `Ordering` 在 core 里，类型键带模块前缀（`core::ord::Ordering`），
                        // 这里按后缀找一次，避免写死成裸名后在方法查找时对不上
                        let ord_ty = self
                            .enums
                            .keys()
                            .find(|k| k.as_str() == "Ordering" || k.ends_with("::Ordering"))
                            .cloned()
                            .unwrap_or_else(|| "Ordering".to_string());
                        let key = (name.clone(), "cmp".to_string());
                        if !self.methods.contains_key(&key) {
                            self.methods.insert(
                                key,
                                MethodInfo {
                                    own_generics: Vec::new(),
                                    target_generics: Vec::new(),
                                    bounds: Vec::new(),
                                    target_bounds: Vec::new(),
                                    self_kind: Some(SelfKind::Ref),
                                    params: vec![Ty::Ref {
                                        mutable: false,
                                        inner: Box::new(target.clone()),
                                    }],
                                    param_names: vec![Some("other".to_string())],
                                    param_labels: vec![false],
                                    param_defaults: vec![None],
                                    ret: Ty::Named {
                                        name: ord_ty,
                                        args: Vec::new(),
                                    },
                                    span: at,
                                    is_blocking: false,
                                    is_async: false,
                                    from_core: true,
                                },
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// 校验 `#[derive(Eq)]` 展开出来的字段比较：生成的 `eq` 方法逐字段写
    /// `self.f == other.f`，所以字段类型必须真的能用 `==` 落成可编译的 C。
    ///
    /// 比 `comparable` 更严：数组、元组、引用在 sema 层虽算 Eq（`==` 会放行），
    /// 但 codegen 对它们落的是 C 的 `==`（数组恒 false、元组/结构体直接编译失败），
    /// 所以派生 Eq 的字段只放行标量/`str` 与已实现 `Eq`/`Ord` 的具名类型。
    fn check_derive_eq_impls(&mut self, prog: &Program) {
        for item in &prog.items {
            match item {
                Item::Mod(m) => {
                    let dummy = Program {
                        items: m.items.clone().unwrap_or_default(),
                        pkg_deps: Vec::new(),
                        pkg_prefixes: Vec::new(),
                    };
                    self.mod_path.push(m.name.clone());
                    self.check_derive_eq_impls(&dummy);
                    self.mod_path.pop();
                }
                Item::Impl(b) => {
                    let is_eq = b.derived
                        && b.trait_path
                            .as_ref()
                            .and_then(|p| self.resolve_trait_path(&p.path))
                            .is_some_and(|s| s == "Eq");
                    if !is_eq {
                        continue;
                    }
                    let tgens = impl_block_generics(b);
                    let target = self.lower_ty(&b.target, &tgens, b.target_span());
                    let Ty::Named { name, .. } = &target else {
                        continue;
                    };
                    if let Some(info) = self.structs.get(name).cloned() {
                        for (fname, fty) in &info.fields {
                            if !self.eq_derive_field_ok(fty) {
                                self.err_at(
                                    "LX0244",
                                    format!(
                                        "`#[derive(Eq)]` 的字段 `{fname}: {}` 不支持派生相等比较（可用：整数/浮点/bool/char/str，以及已实现 Eq/Ord 的 struct/enum）",
                                        fty.render()
                                    ),
                                    info.span,
                                );
                            }
                        }
                    } else if let Some(info) = self.enums.get(name).cloned() {
                        for (vname, fields) in &info.variants {
                            let list: Vec<(String, Ty)> = match fields {
                                VarFields::Unit => Vec::new(),
                                VarFields::Tuple(ts) => ts
                                    .iter()
                                    .enumerate()
                                    .map(|(i, t)| (i.to_string(), t.clone()))
                                    .collect(),
                                VarFields::Struct(fs) => fs.clone(),
                            };
                            for (fname, fty) in &list {
                                if !self.eq_derive_field_ok(fty) {
                                    self.err_at(
                                        "LX0244",
                                        format!(
                                            "`#[derive(Eq)]` 的变体 `{vname}` 字段 `{fname}: {}` 不支持派生相等比较（可用：整数/浮点/bool/char/str，以及已实现 Eq/Ord 的 struct/enum）",
                                            fty.render()
                                        ),
                                        info.span,
                                    );
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// `#[derive(Hash)]` 的字段类型预检（Map/Set 键设计 v1 §6）。
    ///
    /// 字段要有 Hash 能力：标量 / `str` 内建有；具名类型要 `impl Hash`
    /// （或 `#[derive(Hash)]`）。不预检的话，缺 Hash 的字段会在派生 impl 的
    /// 方法体里报「未知方法 hash」，看不出是哪个字段的问题。
    fn check_derive_hash_impls(&mut self, prog: &Program) {
        for item in &prog.items {
            match item {
                Item::Mod(m) => {
                    let dummy = Program {
                        items: m.items.clone().unwrap_or_default(),
                        pkg_deps: Vec::new(),
                        pkg_prefixes: Vec::new(),
                    };
                    self.mod_path.push(m.name.clone());
                    self.check_derive_hash_impls(&dummy);
                    self.mod_path.pop();
                }
                Item::Impl(b) => {
                    let is_hash = b.derived
                        && b.trait_path
                            .as_ref()
                            .and_then(|p| self.resolve_trait_path(&p.path))
                            .is_some_and(|s| s == "Hash");
                    if !is_hash {
                        continue;
                    }
                    let tgens = impl_block_generics(b);
                    let target = self.lower_ty(&b.target, &tgens, b.target_span());
                    let Ty::Named { name, .. } = &target else {
                        continue;
                    };
                    if let Some(info) = self.structs.get(name).cloned() {
                        for (fname, fty) in &info.fields {
                            if !self.hash_derive_field_ok(fty) {
                                self.err_at(
                                    "LX0315",
                                    format!(
                                        "`#[derive(Hash)]` 的字段 `{fname}: {}` 不支持派生哈希（可用：整数/浮点/bool/char/str，以及已实现 `Hash` 的 struct/enum）",
                                        fty.render()
                                    ),
                                    info.span,
                                );
                            }
                        }
                    } else if let Some(info) = self.enums.get(name).cloned() {
                        for (vname, fields) in &info.variants {
                            let list: Vec<(String, Ty)> = match fields {
                                VarFields::Unit => Vec::new(),
                                VarFields::Tuple(ts) => ts
                                    .iter()
                                    .enumerate()
                                    .map(|(i, t)| (i.to_string(), t.clone()))
                                    .collect(),
                                VarFields::Struct(fs) => fs.clone(),
                            };
                            for (fname, fty) in &list {
                                if !self.hash_derive_field_ok(fty) {
                                    self.err_at(
                                        "LX0315",
                                        format!(
                                            "`#[derive(Hash)]` 的变体 `{vname}` 字段 `{fname}: {}` 不支持派生哈希（可用：整数/浮点/bool/char/str，以及已实现 `Hash` 的 struct/enum）",
                                            fty.render()
                                        ),
                                        info.span,
                                    );
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// 派生 `Hash` 的字段可用性：标量 / `str` 内建有 `hash` 方法；
    /// 具名类型要 `impl Hash`（`trait_impls` 此时已完整）。
    fn hash_derive_field_ok(&self, t: &Ty) -> bool {
        match t {
            Ty::Int(_) | Ty::Float(_) | Ty::Char | Ty::Bool | Ty::Str => true,
            Ty::Named { name, args } if args.is_empty() => self
                .trait_impls
                .get(name)
                .is_some_and(|v| v.iter().any(|x| x == "Hash")),
            Ty::Error => true,
            _ => false,
        }
    }

    /// 派生 `Eq` 的字段可用性：只放行 codegen 真能比较的类型。
    fn eq_derive_field_ok(&self, t: &Ty) -> bool {
        match t {
            Ty::Int(_) | Ty::Float(_) | Ty::Char | Ty::Bool | Ty::Str => true,
            Ty::Named { name, args } if args.is_empty() => self
                .trait_impls
                .get(name)
                .is_some_and(|v| v.iter().any(|x| x == "Eq" || x == "Ord")),
            Ty::Error => true,
            _ => false,
        }
    }

    /// 字段级别的 Ord 可用性：只做一层判定，嵌套 struct 的合法性由它自己的
    /// `impl Ord` 负责（`trait_impls` 此时已完整）。
    fn ord_field_ok(&self, t: &Ty) -> bool {
        match t {
            Ty::Int(_) | Ty::Float(_) | Ty::Char | Ty::Bool | Ty::Str => true,
            Ty::Named { name, args } if args.is_empty() => self
                .trait_impls
                .get(name)
                .is_some_and(|v| v.iter().any(|x| x == "Ord")),
            _ => false,
        }
    }

    /// 校验 `use a::b::c;`。
    ///
    /// v1 是**扁平命名空间**：`mod` 里的项本来就会注册到全局表（见 A3），所以 `use`
    /// 只做存在性校验、不做名字绑定；别名需要 codegen 侧的名字映射，尚未实现。
    fn check_use(&mut self, u: &UseDecl) {
        let saved = self.cur_span;
        self.cur_span = u.span;
        let Some(last) = u.path.last().cloned() else {
            self.cur_span = saved;
            return;
        };
        // 路径按模块解析（`@a::b::f` / `self::f` / 相对名）；绑定名默认取末段，`as` 可改名
        let bind_name = u.alias.clone().unwrap_or(last.clone());
        let resolved = self.resolve_path(&u.path).or_else(|| {
            self.path_keys(&u.path)
                .into_iter()
                .find(|k| self.type_aliases.contains_key(k))
        });
        match resolved {
            Some(key) => {
                self.require_visible(&key, u.span, "项");
                let segs: Vec<String> = key.split("::").map(|s| s.to_string()).collect();
                self.use_bindings.insert(bind_name.clone(), segs.clone());
                self.const_inits.use_bindings.insert(bind_name, segs);
            }
            None => {
                let shown: Vec<&str> = u
                    .path
                    .iter()
                    .filter(|s| s.as_str() != "@" && s.as_str() != "self")
                    .map(|s| s.as_str())
                    .collect();
                self.err(
                    "LX0272",
                    format!(
                        "`use {}` 无法解析：没有同名的函数、类型或常量",
                        shown.join("::")
                    ),
                );
            }
        }
        self.cur_span = saved;
    }

    // ---- 第三遍：函数体 -------------------------------------------------

    /// 全局变量（顶层 `let` / `let mut`）的初值检查与类型推断。
    ///
    /// 改名后的平铺程序用来算初始化依赖拓扑序（`globals::init_order`）；
    /// 真正检查仍用原程序，才能让模块/`use` 路径在正确 `mod_path` 下解析。
    fn infer_globals(&mut self, prog: &Program) {
        let mut originals = Vec::new();
        collect_global_lets(&prog.items, &[], &mut originals);
        if originals.is_empty() {
            return;
        }
        // 改名后包平铺成顶层 GlobalLet，span 保留；用它算依赖与环。
        let flat = crate::modnames::rename_program(prog);
        let flat_spans: Vec<usize> = flat
            .items
            .iter()
            .filter_map(|it| match it {
                Item::GlobalLet(g) => Some(g.span.start),
                _ => None,
            })
            .collect();
        let flat_exprs = crate::globals::global_exprs(&flat);
        let pairs: Vec<(&str, &Expr)> = flat_exprs.iter().map(|(n, e)| (n.as_str(), e)).collect();
        let io = crate::globals::init_order(&pairs);

        let orig_by_span: HashMap<usize, String> = originals
            .iter()
            .map(|(span, _, name, _, _)| (*span, name.clone()))
            .collect();
        for cyc in &io.cycles {
            let mut names = Vec::new();
            let mut spans = Vec::new();
            for &i in cyc {
                if let Some(&span) = flat_spans.get(i) {
                    spans.push(span);
                    names.push(
                        orig_by_span
                            .get(&span)
                            .cloned()
                            .unwrap_or_else(|| flat_exprs[i].0.clone()),
                    );
                }
            }
            if let Some(first) = names.first() {
                let mut chain = names.clone();
                chain.push(first.clone());
                let span = spans
                    .first()
                    .and_then(|s| originals.iter().find(|(sp, ..)| sp == s))
                    .map(|(_, _, _, _, g)| g.span)
                    .unwrap_or_default();
                self.err_at(
                    "LX0373",
                    format!("全局变量初始化形成循环依赖：{}", chain.join(" -> ")),
                    span,
                );
            }
        }

        let rank_by_span: HashMap<usize, usize> = io
            .order
            .iter()
            .enumerate()
            .filter_map(|(rank, &i)| flat_spans.get(i).map(|&s| (s, rank)))
            .collect();
        // order 已保证依赖在前；环内成员在 DFS 顺序里也会出现，补齐剩余节点。
        let mut ordered: Vec<usize> = (0..originals.len()).collect();
        ordered.sort_by_key(|&i| {
            rank_by_span
                .get(&originals[i].0)
                .copied()
                .unwrap_or(usize::MAX)
        });

        let saved_mod = std::mem::take(&mut self.mod_path);
        for i in ordered {
            let (span, key, _name, mod_path, g) = originals[i].clone();
            self.mod_path = mod_path;
            self.cur_span = g.span;
            let (cur_ty, is_mut) = self
                .globals
                .get(&key)
                .cloned()
                .unwrap_or((Ty::Error, g.is_mut));
            let annotated = !cur_ty.is_error();
            let before_errs = self.diags.iter().filter(|d| !d.is_warning()).count();
            let want = if annotated {
                Some(cur_ty.clone())
            } else {
                None
            };
            let got = self.expr(&g.value, want.as_ref());
            if annotated {
                let want = cur_ty.clone();
                self.eq_or_report(&got, &want, "全局变量初值类型与标注不符");
            } else if !got.is_error() {
                if let Some(ast) = ty_to_ast(&got) {
                    self.inferred_global_types.insert(span, ast);
                }
                self.globals.insert(key.clone(), (got, is_mut));
            } else if self.diags.iter().filter(|d| !d.is_warning()).count() == before_errs {
                self.err_at(
                    "LX0252",
                    format!("无法推断全局变量 `{_name}` 的类型，请补充类型标注"),
                    g.span,
                );
            }
        }
        self.mod_path = saved_mod;
    }

    fn bodies(&mut self, prog: &Program) {
        for item in &prog.items {
            self.body_item(item, prog);
        }
    }

    fn body_item(&mut self, item: &Item, prog: &Program) {
        match item {
            Item::Fn(f) => self.check_fn(f, None, &[], &[]),
            Item::Impl(b) => {
                let tgens = impl_block_generics(b);
                let tbounds = self.resolve_bounds(&b.generics, b.target_span());
                let saved_bounds = std::mem::replace(&mut self.cur_bounds, tbounds.clone());
                let target = self.lower_ty(&b.target, &tgens, b.target_span());
                let derived_eq = b.derived
                    && b.trait_path
                        .as_ref()
                        .and_then(|p| self.resolve_trait_path(&p.path))
                        .is_some_and(|s| s == "Eq");
                let saved = self.in_derived_eq_body;
                if derived_eq {
                    self.in_derived_eq_body = true;
                }
                let tr_name = match &b.trait_path {
                    Some(tr) => self.resolve_trait_ref(tr, &tgens, b.target_span()),
                    None => None,
                };
                let expected = tr_name
                    .as_ref()
                    .and_then(|n| self.trait_assocs.get(n))
                    .cloned()
                    .unwrap_or_default();
                let mut assoc_map: HashMap<String, Ty> = HashMap::new();
                for ab in &b.assocs {
                    assoc_map.insert(
                        ab.name.clone(),
                        self.lower_ty(&ab.ty, &tgens, b.target_span()),
                    );
                }
                for exp in &expected {
                    if assoc_map.contains_key(exp) {
                        continue;
                    }
                    if let Some(d) = tr_name
                        .as_ref()
                        .and_then(|n| self.trait_assoc_defaults.get(n))
                        .and_then(|m| m.get(exp))
                    {
                        let d = d.clone();
                        assoc_map.insert(exp.clone(), self.lower_ty(&d, &tgens, b.target_span()));
                    }
                }
                if let Some(en) = &tr_name {
                    if self.trait_method_sigs.contains_key(en) {
                        let impl_k = impl_key(&target).unwrap_or_else(|| target.render());
                        self.merge_inherited_assocs(
                            &mut assoc_map,
                            prog,
                            &impl_k,
                            en,
                            &target,
                            b.target_span(),
                        );
                    }
                }
                let saved_assoc = std::mem::replace(&mut self.cur_assoc, assoc_map);
                for m in &b.methods {
                    self.check_fn(m, Some(target.clone()), &tgens, &tbounds);
                }
                self.cur_assoc = saved_assoc;
                self.cur_bounds = saved_bounds;
                self.in_derived_eq_body = saved;
            }
            Item::Const(c) => {
                self.cur_span = Span::default();
                // 键是模块内的绝对路径（`a::b::K`），不能拿裸名直接查
                let want = self
                    .consts
                    .get(&self.key_of(&c.name))
                    .cloned()
                    .unwrap_or(Ty::Error);
                let got = self.expr(&c.value, Some(&want));
                self.eq_or_report(&got, &want, "常量初值类型与标注不符");
            }
            Item::Mod(m) => {
                let dummy = Program {
                    items: m.items.clone().unwrap_or_default(),
                    pkg_deps: Vec::new(),
                    pkg_prefixes: Vec::new(),
                };
                self.mod_path.push(m.name.clone());
                self.bodies(&dummy);
                self.mod_path.pop();
            }
            Item::Use(u) => self.check_use(u),
            _ => {}
        }
    }

    fn check_mod_subtree(&mut self, m: &ModDecl) {
        self.mod_path.push(m.name.clone());
        if let Some(items) = &m.items {
            let dummy = Program {
                items: items.clone(),
                pkg_deps: Vec::new(),
                pkg_prefixes: Vec::new(),
            };
            self.bodies(&dummy);
        }
        self.mod_path.pop();
    }

    fn bodies_cached(&mut self, prog: &Program, cache: &mut crate::fcache::Session) {
        for (idx, item) in prog.items.iter().enumerate() {
            if let Item::Mod(m) = item {
                let Some(key) = cache.key_for(&m.name) else {
                    self.check_body_local(|s| s.check_mod_subtree(m));
                    continue;
                };
                if let Some(unit) = cache.get(&key) {
                    self.apply_unit_cache(unit);
                    continue;
                }
                self.check_body_with_cache(&key, cache, |s| s.check_mod_subtree(m));
                continue;
            }
            let Some(key) = cache.key_for_root(idx) else {
                self.check_body_local(|s| s.body_item(item, prog));
                continue;
            };
            if let Some(unit) = cache.get(&key) {
                self.apply_unit_cache(unit);
                continue;
            }
            self.check_body_with_cache(&key, cache, |s| s.body_item(item, prog));
        }
    }

    /// 无键可缓存的体（或回退路径）也按单元局部解析借用冲突并裁掉日志，
    /// 让 `resolve_borrows` 不再扫描整份全局 borrow/access 数组。
    fn check_body_local(&mut self, check: impl FnOnce(&mut Self)) {
        let borrows_start = self.borrows.len();
        let accesses_start = self.accesses.len();
        check(self);
        let conflicts = collect_borrow_conflicts(
            &self.borrows[borrows_start..],
            &self.accesses[accesses_start..],
            self.fn_end,
        );
        self.pending_borrow_conflicts.extend(conflicts);
        self.borrows.truncate(borrows_start);
        self.accesses.truncate(accesses_start);
    }

    fn check_body_with_cache(
        &mut self,
        key: &str,
        cache: &mut crate::fcache::Session,
        check: impl FnOnce(&mut Self),
    ) {
        let local_base = self.locals.len();
        let point_base = self.point;
        let borrows_start = self.borrows.len();
        let accesses_start = self.accesses.len();
        let diags_start = self.diags.len();
        let dyn_start = self.dyn_refs.len();
        let joins_before: std::collections::HashSet<String> =
            self.dyn_join_members.keys().cloned().collect();
        let trait_insts_before: std::collections::HashSet<String> =
            self.trait_base_of.keys().cloned().collect();
        let saved_lowered = std::mem::take(&mut self.lowered);
        let saved_let_types = std::mem::take(&mut self.inferred_let_types);
        let saved_edges = std::mem::take(&mut self.suspend_edges);
        let saved_sites = std::mem::take(&mut self.await_sites);

        check(self);

        let mut unit_trait_insts: Vec<crate::fcache::TraitInstData> = self
            .trait_base_of
            .iter()
            .filter(|(k, _)| !trait_insts_before.contains(*k))
            .map(|(k, base)| {
                let span = self.dyn_refs[dyn_start..]
                    .iter()
                    .find(|(dk, _, _)| dk == k)
                    .map(|(_, _, s)| *s)
                    .unwrap_or_default();
                crate::fcache::TraitInstData {
                    base: base.clone(),
                    key: k.clone(),
                    args: self.trait_inst_args.get(k).cloned().unwrap_or_default(),
                    span,
                }
            })
            .collect();
        unit_trait_insts.sort_by(|a, b| a.key.cmp(&b.key));

        let unit_lowered_map = std::mem::replace(&mut self.lowered, saved_lowered);
        let unit_let_map = std::mem::replace(&mut self.inferred_let_types, saved_let_types);
        let unit_edges_map = std::mem::replace(&mut self.suspend_edges, saved_edges);
        let unit_sites = std::mem::replace(&mut self.await_sites, saved_sites);

        let unit_lowered: Vec<(crate::lower::LowerKey, crate::lower::Lowered)> = unit_lowered_map
            .iter()
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        self.lowered.extend(unit_lowered_map);
        let unit_let_types: Vec<(usize, Type)> =
            unit_let_map.iter().map(|(k, v)| (*k, v.clone())).collect();
        self.inferred_let_types.extend(unit_let_map);
        let unit_edges: Vec<(String, Vec<String>)> = unit_edges_map.into_iter().collect();
        for (k, v) in &unit_edges {
            self.suspend_edges
                .entry(k.clone())
                .or_default()
                .extend(v.iter().cloned());
        }
        let unit_sites_data: Vec<crate::fcache::AwaitSiteData> = unit_sites
            .iter()
            .map(|s| crate::fcache::AwaitSiteData {
                callee: s.callee.clone(),
                stmt_site: s.stmt_site,
                nested: s.nested,
                task_kind: s.task_kind,
                span: s.span,
            })
            .collect();
        self.await_sites.extend(unit_sites);

        let unit_diags: Vec<crate::fcache::CacheDiag> = self.diags[diags_start..]
            .iter()
            .map(|d| crate::fcache::CacheDiag {
                code: d.code.to_string(),
                msg: d.msg.clone(),
                span: d.span,
            })
            .collect();
        let abs_conflicts = collect_borrow_conflicts(
            &self.borrows[borrows_start..],
            &self.accesses[accesses_start..],
            self.fn_end,
        );
        let unit_borrows: Vec<crate::fcache::BorrowConflictData> = abs_conflicts
            .iter()
            .map(|c| crate::fcache::BorrowConflictData {
                start: c.start.saturating_sub(point_base),
                path: c.path.clone(),
                mutable: c.mutable,
                kind: c.kind,
                span: c.span,
            })
            .collect();
        self.pending_borrow_conflicts.extend(abs_conflicts);
        self.borrows.truncate(borrows_start);
        self.accesses.truncate(accesses_start);
        let unit = crate::fcache::UnitCache {
            diags: unit_diags,
            lowered: unit_lowered,
            let_types: unit_let_types,
            suspend_edges: unit_edges,
            await_sites: unit_sites_data,
            borrow_conflicts: unit_borrows,
            dyn_refs: self.dyn_refs[dyn_start..].to_vec(),
            dyn_joins: self
                .dyn_join_members
                .iter()
                .filter(|(k, _)| !joins_before.contains(*k))
                .map(|(k, members)| {
                    (
                        k.clone(),
                        members.clone(),
                        self.trait_ancestors.get(k).cloned().unwrap_or_default(),
                    )
                })
                .collect(),
            trait_insts: unit_trait_insts,
            locals_count: self.locals.len() - local_base,
            point_len: self.point - point_base,
            fn_end_rel: self.fn_end.saturating_sub(point_base),
        };
        cache.put(key, &unit);
    }

    fn apply_unit_cache(&mut self, unit: crate::fcache::UnitCache) {
        let point_base = self.point;
        // 体检查时懒注册的泛型 trait 实例在缓存命中路径被跳过；这里重放注册
        // （方法签名/默认体/关联类型/父 trait 实例化），否则后续 `check_dyn_traits`
        // 会拿着缓存里的 `Maker<i64>` 键却查不到表项。
        let replay_diags = self.diags.len();
        for ti in &unit.trait_insts {
            let tr = TraitRef {
                path: ti.base.split("::").map(str::to_string).collect(),
                args: ti.args.iter().filter_map(ty_to_ast).collect(),
            };
            self.ensure_trait_instance(&ti.base, &ti.key, &tr, &ti.args, &[], ti.span);
        }
        self.diags.truncate(replay_diags);
        for _ in 0..unit.locals_count {
            self.locals.push(Local::placeholder());
            self.local_syms.defs.push(LocalSym {
                name: String::new(),
                decl_span: Span::default(),
                ty: String::new(),
            });
        }
        for d in unit.diags {
            let code: &'static str = Box::leak(d.code.into_boxed_str());
            self.diags.push(Diag::new(code, d.msg, d.span));
        }
        self.lowered.extend(unit.lowered);
        self.inferred_let_types.extend(unit.let_types);
        for (k, xs) in unit.suspend_edges {
            self.suspend_edges.entry(k).or_default().extend(xs);
        }
        for s in unit.await_sites {
            self.await_sites.push(AwaitSite {
                callee: s.callee,
                stmt_site: s.stmt_site,
                nested: s.nested,
                task_kind: s.task_kind,
                span: s.span,
            });
        }
        for c in unit.borrow_conflicts {
            self.pending_borrow_conflicts
                .push(crate::fcache::BorrowConflictData {
                    start: c.start + point_base,
                    path: c.path,
                    mutable: c.mutable,
                    kind: c.kind,
                    span: c.span,
                });
        }
        self.dyn_refs.extend(unit.dyn_refs);
        for (k, members, union) in unit.dyn_joins {
            if !self.dyn_join_members.contains_key(&k) {
                self.dyn_join_members.insert(k.clone(), members.clone());
                self.trait_ancestors.insert(k.clone(), union);
                self.trait_supers.insert(k, members);
            }
        }
        self.point += unit.point_len;
        self.fn_end = self.fn_end.max(point_base + unit.fn_end_rel);
    }

    /// 顶层 `const` 的初值必须是编译期可求值的纯表达式（SPEC-CORE §7.1）。
    ///
    /// 白名单与 codegen 的 `const_fold` 同一张：字面量、常量引用、无载荷变体、
    /// 一元 `-`/`!`、数值二元运算、数值 `as`、元组/定长数组、结构体字面量、
    /// 变体构造。调用、下标、字段访问、块、闭包这些要跑运行时的形态报
    /// `LX0370`——否则 `lx check` 会绿、`lx run` 才在 codegen 里失败。
    fn check_consts(&mut self, prog: &Program) {
        let mut items: Vec<ConstDecl> = Vec::new();
        Self::collect_const_items(prog, &mut items);
        for c in items {
            let key = self.key_of(&c.name);
            let want = self.consts.get(&key).cloned().unwrap_or(Ty::Error);
            if !want.is_error() && !self.const_ty_eligible(&want) {
                self.err_at(
                    "LX0370",
                    format!(
                        "常量 `{}` 的类型 `{}` 不能按值内联（含指针、容器或借用；这些值需要存储与析构）",
                        c.name,
                        want.render()
                    ),
                    c.span,
                );
                continue;
            }
            if let Some(msg) = self.const_init_reject(&c.value) {
                self.err_at(
                    "LX0370",
                    format!("常量 `{}` 的初值无法在编译期求出：{msg}", c.name),
                    c.value.span,
                );
            }
        }
    }

    fn collect_const_items(prog: &Program, out: &mut Vec<ConstDecl>) {
        for item in &prog.items {
            match item {
                Item::Const(c) => out.push(c.clone()),
                Item::Mod(m) => {
                    let dummy = Program {
                        items: m.items.clone().unwrap_or_default(),
                        pkg_deps: Vec::new(),
                        pkg_prefixes: Vec::new(),
                    };
                    Self::collect_const_items(&dummy, out);
                }
                _ => {}
            }
        }
    }

    /// 一个类型能否按值内联成常量：只要它**不含**指针、容器、闭包、借用。
    fn const_ty_eligible(&self, t: &Ty) -> bool {
        match t {
            Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Str => true,
            Ty::Array(elem, _) => self.const_ty_eligible(elem),
            Ty::Tuple(ts) => ts.iter().all(|t| self.const_ty_eligible(t)),
            Ty::Named { name, args } => {
                if !args.is_empty() {
                    // 泛型实例（`Option<i32>`）：底层定义里的 Param 不归这里判，
                    // 实参本身必须可内联
                    return args.iter().all(|a| self.const_ty_eligible(a));
                }
                if let Some(s) = self.struct_of(name) {
                    s.fields.iter().all(|(_, t)| self.const_ty_eligible(t))
                } else if let Some(e) = self.enum_of(name) {
                    e.variants.iter().all(|(_, f)| match f {
                        VarFields::Unit => true,
                        VarFields::Tuple(ts) => ts.iter().all(|t| self.const_ty_eligible(t)),
                        VarFields::Struct(fs) => fs.iter().all(|(_, t)| self.const_ty_eligible(t)),
                    })
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// 返回 `Some(原因)` 表示这个初值形态过不了常量求值。
    fn const_init_reject(&mut self, e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Int { .. }
            | ExprKind::Float { .. }
            | ExprKind::Str(_)
            | ExprKind::Char(_)
            | ExprKind::Byte(_)
            | ExprKind::Bool(_) => None,
            ExprKind::Path(p) if p.len() == 1 => {
                if self.const_of(&p[0]).is_some() {
                    None
                } else {
                    Some(format!(
                        "`{}` 不是常量（常量初值里不能读局部量、全局量或函数）",
                        p[0]
                    ))
                }
            }
            ExprKind::Path(p) if p.len() == 2 => {
                let unit = self
                    .enum_of(&p[0])
                    .map(|en| {
                        en.variants
                            .iter()
                            .any(|(n, f)| n == &p[1] && matches!(f, VarFields::Unit))
                    })
                    .unwrap_or(false);
                if unit {
                    None
                } else {
                    Some(format!(
                        "`{}` 不是可求值的无载荷变体（带载荷的变体要用构造语法）",
                        p.join("::")
                    ))
                }
            }
            ExprKind::Group(inner) => self.const_init_reject(inner),
            ExprKind::Unary { op, expr } => {
                if matches!(op, UnOp::Ref | UnOp::RefMut | UnOp::Deref) {
                    return Some("常量不能取地址或解引用（v0 常量按值内联，没有地址）".into());
                }
                self.const_init_reject(expr)
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                // 字符串运算要调运行时（拼接会分配），不是常量表达式
                if self.const_is_str_operand(lhs) || self.const_is_str_operand(rhs) {
                    return Some("常量里的字符串只能作为值本身，不能参与运算".into());
                }
                self.const_init_reject(lhs)
                    .or_else(|| self.const_init_reject(rhs))
            }
            ExprKind::Cast { expr, .. } => self.const_init_reject(expr),
            ExprKind::Tuple(xs) | ExprKind::Array(xs) => {
                for x in xs {
                    if let Some(m) = self.const_init_reject(x) {
                        return Some(m);
                    }
                }
                None
            }
            ExprKind::ArrayRepeat { elem, .. } => self.const_init_reject(elem),
            ExprKind::StructLit { path, fields, rest } => {
                if rest.is_some() {
                    return Some("常量结构体字面量不支持函数式更新 `..base`".into());
                }
                if path.len() == 2 {
                    let is_variant = self
                        .enum_of(&path[0])
                        .map(|en| {
                            en.variants
                                .iter()
                                .any(|(n, f)| n == &path[1] && matches!(f, VarFields::Struct(_)))
                        })
                        .unwrap_or(false);
                    if !is_variant {
                        return Some(format!(
                            "`{}` 不是可求值的变体（带载荷的变体要用构造语法）",
                            path.join("::")
                        ));
                    }
                }
                for f in fields
                    .iter()
                    .filter_map(|f| f.value.as_ref().map(|v| (f, v)))
                {
                    if let Some(m) = self.const_init_reject(f.1) {
                        return Some(format!("字段 `{}`：{m}", f.0.name));
                    }
                }
                None
            }
            ExprKind::Call { callee, args, .. } => {
                let ExprKind::Path(p) = &callee.kind else {
                    return Some("常量初值不能调用函数".into());
                };
                if p.len() != 2 {
                    return Some("常量初值不能调用函数".into());
                }
                let fields = self.enum_of(&p[0]).and_then(|en| {
                    en.variants
                        .iter()
                        .find(|(n, _)| n == &p[1])
                        .map(|(_, f)| match f {
                            VarFields::Unit => 0usize,
                            VarFields::Tuple(ts) => ts.len(),
                            VarFields::Struct(fs) => fs.len(),
                        })
                });
                let Some(n) = fields else {
                    return Some(format!("`{}` 不是枚举变体", p.join("::")));
                };
                if n != args.len() {
                    return Some(format!(
                        "变体 `{}` 需要 {n} 个字段，实际 {}",
                        p[1],
                        args.len()
                    ));
                }
                for a in args {
                    if let Some(m) = self.const_init_reject(a) {
                        return Some(m);
                    }
                }
                None
            }
            _ => Some(
                "该表达式不是编译期可求值的形态（调用、闭包、下标、字段访问、块等都不行）".into(),
            ),
        }
    }

    /// 二元运算的操作数是不是字符串（字面量或 `str` 常量）：字符串运算要分配。
    fn const_is_str_operand(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Str(_) => true,
            ExprKind::Path(p) if p.len() == 1 => {
                self.const_of(&p[0]).map(|t| *t == Ty::Str).unwrap_or(false)
            }
            ExprKind::Group(inner) => self.const_is_str_operand(inner),
            _ => false,
        }
    }

    /// P12：结构体能否按值跨 FFI——字段必须全是标量（含 `char`/`bool`/`f64`）、
    /// `Ptr<T>`、这些标量的定长数组或嵌套的纯标量 struct；泛型、含 `str`/容器字段、
    /// 引用一律拒绝（C 侧布局只有白名单内的对齐一致）。
    fn ffi_scalar_struct_ok(&self, name: &str) -> bool {
        self.ffi_scalar_struct_ok_depth(name, 0)
    }

    /// FFI 阶段 23：纯标量 struct 允许嵌套纯标量 struct 字段（深度上限 16 防递归）。
    fn ffi_scalar_struct_ok_depth(&self, name: &str, depth: u8) -> bool {
        if depth > 16 {
            return false;
        }
        let Some(s) = self.structs.get(name) else {
            return false;
        };
        if !s.generics.is_empty() {
            return false;
        }
        s.fields
            .iter()
            .all(|(_, t)| self.ffi_scalar_field_ok(t, depth))
    }

    fn ffi_scalar_field_ok(&self, t: &Ty, depth: u8) -> bool {
        match t {
            // FFI 阶段 15：字段放宽到 `Ptr<T>`；阶段 23：允许嵌套纯标量 struct。
            Ty::Int(_) | Ty::Bool | Ty::Char | Ty::Float(_) | Ty::Ptr(_) => true,
            Ty::Array(inner, _) => self.ffi_scalar_field_ok(inner, depth),
            Ty::Named { name, args } if args.is_empty() => {
                self.ffi_scalar_struct_ok_depth(name, depth.saturating_add(1))
            }
            _ => false,
        }
    }

    /// FFI 阶段 20：回调形参/C 返回函数指针形参白名单；depth 控制嵌套回调层数
    /// （1 = 允许一层嵌套回调形参）。
    fn ffi_cb_param_ok(&self, t: &Ty, depth: u8) -> bool {
        match t {
            Ty::Int(_) | Ty::Bool | Ty::Char | Ty::Float(_) | Ty::Ptr(_) => true,
            t if is_str_view(t) => true,
            Ty::Named { name, args } if args.is_empty() && self.ffi_scalar_struct_ok(name) => true,
            // FFI 阶段 21：回调形参支持 Vec<T>（按 const T* + len 深拷贝）与
            // &[T]/&mut [T]（按 T* + len 构造借用视图）；仅顶层回调形参（depth>0）。
            Ty::Named { name, args }
                if depth > 0
                    && name == "Vec"
                    && args.len() == 1
                    && self.ffi_vec_elem_ok(&args[0]) =>
            {
                true
            }
            Ty::Ref { inner, .. }
                if depth > 0
                    && matches!(inner.as_ref(), Ty::Slice(elem) if self.ffi_vec_elem_ok(elem)) =>
            {
                true
            }
            Ty::Fn { params, ret, .. } if depth > 0 => {
                params.iter().all(|p| self.ffi_cb_param_ok(p, depth - 1))
                    && self.ffi_cb_ret_ok(ret, depth - 1)
            }
            _ => false,
        }
    }

    fn ffi_cb_ret_ok(&self, t: &Ty, depth: u8) -> bool {
        match t {
            Ty::Unit | Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) | Ty::Ptr(_) => true,
            // FFI 阶段 22：回调/C 函数指针返回 `str`（C ABI 为 NUL 终止 `const char*`）。
            Ty::Str => true,
            Ty::Tuple(v) if v.is_empty() => true,
            Ty::Named { name, args } if args.is_empty() && self.ffi_scalar_struct_ok(name) => true,
            Ty::Fn { params, ret, .. } if depth > 0 => {
                params.iter().all(|p| self.ffi_cb_param_ok(p, depth - 1))
                    && self.ffi_cb_ret_ok(ret, depth - 1)
            }
            _ => false,
        }
    }

    /// 阶段 8：`Vec<T>` 借用映射（展开为 C 的 `T *data, int64_t len`）允许的元素类型。
    /// 元素在 C 侧按同布局数组直接读写，因此只收 ABI 明确的标量、`Ptr<T>` 与纯标量 struct。
    fn ffi_vec_elem_ok(&self, elem: &Ty) -> bool {
        match elem {
            // FFI 阶段 17：`str`（C 侧 lx_str {const char*, int64}）与嵌套
            // `Vec<T>`（C 侧 lx_vec_T {void*, int64, int64}）可作容器元素；
            // 嵌套仅限一层结构递归，内层元素仍须满足本白名单。
            Ty::Int(_) | Ty::Bool | Ty::Char | Ty::Float(_) | Ty::Ptr(_) | Ty::Str => true,
            // 只允许一层嵌套：内层元素不能再是 Vec（避免深层嵌套 ABI 递归复杂度）。
            Ty::Named { name, args }
                if name == "Vec"
                    && args.len() == 1
                    && !matches!(&args[0], Ty::Named { name: n, .. } if n == "Vec") =>
            {
                self.ffi_vec_elem_ok(&args[0])
            }
            Ty::Named { name, args } if args.is_empty() && self.ffi_scalar_struct_ok(name) => true,
            _ => false,
        }
    }

    /// FFI 稿 v1.2 阶段 1/2：校验 `extern fn` 的 `#[ffi(...)]` 属性与签名。
    ///
    /// 同时负责 P13 的可见性/符号去重：同一 symbol 多处声明只登记一次 C 声明，
    /// 异签名映射同一 symbol 报 LX0324。
    fn analyze_ffi(&mut self, f: &FnDecl, params: &[Ty], ret: &Ty) -> Option<FfiInfo> {
        let attrs: Vec<&Attr> = f.attrs.iter().filter(|a| a.name == "ffi").collect();
        if !f.is_extern {
            if let Some(a) = attrs.first() {
                self.err_at("LX0320", "`#[ffi(...)]` 只能用在 `extern fn` 上", a.span);
            }
            return None;
        }
        if !f.generics.is_empty() {
            self.err_at(
                "LX0321",
                format!(
                    "`extern fn {}` 不支持泛型参数：C 符号没有泛型（FFI 稿 §5.2）",
                    f.name
                ),
                f.span,
            );
        }
        if f.is_variadic && params.is_empty() {
            self.err_at(
                "LX0330",
                format!(
                    "`extern fn {}` 的变参 `...` 前至少需要一个具名固定形参（为了跨编译器可移植性）",
                    f.name
                ),
                f.span,
            );
        }
        let mut symbol = f.name.clone();
        let mut borrow_names: Vec<String> = Vec::new();
        let mut owned_names: Vec<String> = Vec::new();
        if attrs.len() > 1 {
            for a in attrs.iter().skip(1) {
                self.err_at(
                    "LX0320",
                    format!("`extern fn {}` 只能写一次 `#[ffi(...)]`", f.name),
                    a.span,
                );
            }
        }
        if let Some(a) = attrs.first() {
            for (k, v) in &a.kv {
                match k.as_str() {
                    "abi" => match v {
                        crate::ast::FfiVal::Str(s) if s == "c" => {}
                        crate::ast::FfiVal::Str(s) => self.err_at(
                            "LX0320",
                            format!("不支持的 FFI ABI `{s}`：v1 只支持 `abi = \"c\"`"),
                            a.span,
                        ),
                        crate::ast::FfiVal::List(_) => self.err_at(
                            "LX0320",
                            "`abi` 需要一个字符串标量，如 `abi = \"c\"`",
                            a.span,
                        ),
                    },
                    "symbol" => match v {
                        crate::ast::FfiVal::Str(s) if is_c_ident(s) => symbol = s.clone(),
                        crate::ast::FfiVal::Str(s) => self.err_at(
                            "LX0320",
                            format!("`symbol = \"{s}\"` 不是合法的 C 标识符"),
                            a.span,
                        ),
                        crate::ast::FfiVal::List(_) => self.err_at(
                            "LX0320",
                            "`symbol` 需要一个字符串标量，如 `symbol = \"abs\"`",
                            a.span,
                        ),
                    },
                    "borrow" => match v {
                        crate::ast::FfiVal::List(vs) => borrow_names = vs.clone(),
                        crate::ast::FfiVal::Str(_) => self.err_at(
                            "LX0320",
                            "`borrow` 需要一个字符串列表，如 `borrow = [\"s\"]`",
                            a.span,
                        ),
                    },
                    "owned" => match v {
                        crate::ast::FfiVal::List(vs) => owned_names = vs.clone(),
                        crate::ast::FfiVal::Str(_) => self.err_at(
                            "LX0320",
                            "`owned` 需要一个字符串列表，如 `owned = [\"p\"]`",
                            a.span,
                        ),
                    },
                    other => self.err_at(
                        "LX0320",
                        format!(
                            "`#[ffi(...)]` 不支持键 `{other}`（支持 abi、symbol、borrow、owned）"
                        ),
                        a.span,
                    ),
                }
            }
        }
        // P13：borrow/owned 按形参名引用，必须具名、存在、不重复、互斥（LX0319）
        let param_names: Vec<Option<String>> = f
            .params
            .iter()
            .filter(|p| p.self_kind.is_none())
            .map(|p| p.name.clone())
            .collect();
        let mut borrow_idx = vec![false; params.len()];
        let mut owned_idx = vec![false; params.len()];
        for (key, names, flags) in [
            ("borrow", &borrow_names, &mut borrow_idx),
            ("owned", &owned_names, &mut owned_idx),
        ] {
            let mut seen: Vec<&str> = Vec::new();
            for name in names.iter() {
                if seen.contains(&name.as_str()) {
                    self.err_at(
                        "LX0319",
                        format!("`#[ffi({key} = [...])]` 里的形参 `{name}` 重复了"),
                        f.span,
                    );
                    continue;
                }
                seen.push(name.as_str());
                match param_names
                    .iter()
                    .position(|n| n.as_deref() == Some(name.as_str()))
                {
                    Some(i) => flags[i] = true,
                    None => {
                        let anon = f.params.iter().any(|p| p.name.is_none());
                        let msg = if anon {
                            format!(
                                "`#[ffi({key} = [...])]` 引用了不存在的形参 `{name}`：extern fn 的形参必须具名才能被 borrow/owned 引用"
                            )
                        } else {
                            format!(
                                "`#[ffi({key} = [...])]` 引用了不存在的形参 `{name}`（extern fn `{}` 没有这个形参）",
                                f.name
                            )
                        };
                        self.err_at("LX0319", msg, f.span);
                    }
                }
            }
        }
        for i in 0..params.len() {
            if borrow_idx[i] && owned_idx[i] {
                let name = param_names.get(i).and_then(|n| n.as_deref()).unwrap_or("?");
                self.err_at(
                    "LX0319",
                    format!("形参 `{name}` 不能同时出现在 `borrow` 和 `owned` 中（契约互斥）"),
                    f.span,
                );
            }
        }
        // ABI 类型映射（FFI 稿 §4）：v1 只承诺标量、`str`/`&str`（方案 B）、`Ptr<T>` 与
        // 纯标量 struct；其余类型在语义层拒绝，避免吐出非法 C。
        let mut kinds = vec![FfiKind::Value; params.len()];
        for (i, ty) in params.iter().enumerate() {
            let is_borrow = borrow_idx[i];
            let is_owned = owned_idx[i];
            let kind = match ty {
                Ty::Int(_) | Ty::Bool | Ty::Char | Ty::Float(_) => FfiKind::Value,
                _ if is_str_view(ty) => {
                    if is_borrow {
                        FfiKind::BorrowStr
                    } else {
                        if !is_owned {
                            self.err_at(
                                "LX0322",
                                format!(
                                    "extern fn `{}` 的 `str`/`&str` 形参必须用 `#[ffi(borrow = [\"name\"])]` 标注借用契约（P9）",
                                    f.name
                                ),
                                f.span,
                            );
                        } else {
                            self.err_at(
                                "LX0319",
                                "`owned` 只能用于 `Ptr<T>` 形参：`str`/`&str` 是借用的字节视图（Copy），没有所有权可转移",
                                f.span,
                            );
                        }
                        FfiKind::Value
                    }
                }
                Ty::Ref { inner, .. } if matches!(inner.as_ref(), Ty::Slice(_)) => {
                    let Ty::Slice(elem) = inner.as_ref() else {
                        unreachable!("guard 已确认是 Slice");
                    };
                    if is_owned {
                        self.err_at(
                            "LX0319",
                            "`owned` 不能标注 `&[T]`/`&mut [T]` 形参：切片本身就是借用视图，没有所有权可转移；请改用 `#[ffi(borrow = [...])]`",
                            f.span,
                        );
                        FfiKind::Value
                    } else if !is_borrow {
                        self.err_at(
                            "LX0322",
                            format!(
                                "extern fn `{}` 的切片形参 `{}` 必须用 `#[ffi(borrow = [...])]` 标注借用契约（展开为 C 的 `const T *data, int64_t len` 或 `T *data, int64_t len`）",
                                f.name,
                                type_name_hint(&f.params, i)
                            ),
                            f.span,
                        );
                        FfiKind::Value
                    } else if !self.ffi_vec_elem_ok(elem) {
                        self.err_at(
                            "LX0321",
                            format!(
                                "extern fn `{}` 的切片元素类型 `{}` 不能跨 FFI 借用：元素类型只支持标量、`Ptr<T>`、`str`、纯标量 struct 与嵌套 `Vec<T>`",
                                f.name,
                                elem.render()
                            ),
                            f.span,
                        );
                        FfiKind::Value
                    } else {
                        FfiKind::BorrowSlice
                    }
                }
                Ty::Ref { .. } => {
                    self.err_at(
                        "LX0321",
                        format!(
                            "extern fn `{}` 的形参类型 `{}` 不能跨 FFI 传递：v1 只借用 `&str` 与 `&[T]`，其它引用请改用 `Ptr<T>`",
                            f.name,
                            ty.render()
                        ),
                        f.span,
                    );
                    FfiKind::Value
                }
                Ty::Ptr(_) => {
                    if is_owned {
                        FfiKind::OwnedPtr
                    } else if is_borrow {
                        FfiKind::BorrowPtr
                    } else {
                        self.err_at(
                            "LX0322",
                            format!(
                                "extern fn `{}` 的 `Ptr<T>` 形参 `{}` 必须用 `#[ffi(borrow = [...])]`（只借不转交）或 `owned`（所有权移交 C）显式标注（P10）",
                                f.name,
                                type_name_hint(&f.params, i)
                            ),
                            f.span,
                        );
                        FfiKind::Value
                    }
                }
                Ty::Named { name, args } if name == "Vec" && args.len() == 1 => {
                    if is_owned {
                        self.err_at(
                            "LX0319",
                            "`owned` 不能标注 `Vec<T>` 形参：元素缓冲区由 lx 托管，不能把所有权交给 C；请改用 `#[ffi(borrow = [...])]` 借用",
                            f.span,
                        );
                        FfiKind::Value
                    } else if !is_borrow {
                        self.err_at(
                            "LX0322",
                            format!(
                                "extern fn `{}` 的 `Vec<T>` 形参 `{}` 必须用 `#[ffi(borrow = [...])]` 标注借用契约（展开为 C 的 `T *data, int64_t len`）",
                                f.name,
                                type_name_hint(&f.params, i)
                            ),
                            f.span,
                        );
                        FfiKind::Value
                    } else if !self.ffi_vec_elem_ok(&args[0]) {
                        self.err_at(
                            "LX0321",
                            format!(
                                "extern fn `{}` 的 `Vec<{}>` 形参不能跨 FFI 借用：元素类型只支持标量、`Ptr<T>`、`str`、纯标量 struct 与嵌套 `Vec<T>`",
                                f.name,
                                args[0].render()
                            ),
                            f.span,
                        );
                        FfiKind::Value
                    } else {
                        FfiKind::BorrowVec
                    }
                }
                Ty::Named { name, args } if name == "RawBuf" => {
                    // RawBuf 稿阶段 C（§4.5 / LX0393）：只能以 `borrow` 借给 C，
                    // 展开为 `T *data, int64_t len`；不支持 owned、按值或返回值。
                    if is_owned {
                        self.err_at(
                            "LX0393",
                            format!(
                                "extern fn `{}` 的 `RawBuf<T>` 形参 `{}` 不能用 `owned`：RawBuf 只能 `borrow` 借给 C（展开为 `T *data, int64_t len`），所有权仍归 lx；要移交外部内存请用 `Ptr<T>`",
                                f.name,
                                type_name_hint(&f.params, i)
                            ),
                            f.span,
                        );
                        FfiKind::Value
                    } else if !is_borrow {
                        self.err_at(
                            "LX0393",
                            format!(
                                "extern fn `{}` 的 `RawBuf<T>` 形参 `{}` 必须用 `#[ffi(borrow = [...])]` 标注借用契约（展开为 C 的 `T *data, int64_t len`，不移动、无需 `lx_gc_keep`）；或改用 `Vec<T>`/`Ptr<T>`",
                                f.name,
                                type_name_hint(&f.params, i)
                            ),
                            f.span,
                        );
                        FfiKind::Value
                    } else if args.len() != 1 || !self.rawbuf_elem_ok(&args[0]) {
                        self.err_at(
                            "LX0393",
                            format!(
                                "extern fn `{}` 的 `RawBuf` 形参元素类型不能跨 FFI 借用：只支持标量数值、`bool` 与 `char`",
                                f.name
                            ),
                            f.span,
                        );
                        FfiKind::Value
                    } else {
                        FfiKind::BorrowRawBuf
                    }
                }
                Ty::Named { name, args } if args.is_empty() && self.ffi_scalar_struct_ok(name) => {
                    if is_borrow || is_owned {
                        self.err_at(
                            "LX0319",
                            "`borrow`/`owned` 只能标注 `Ptr<T>`、`str`/`&str` 或 `Vec<T>` 形参：纯标量 struct 按值拷贝，不存在所有权契约",
                            f.span,
                        );
                    }
                    FfiKind::Value
                }
                Ty::Fn {
                    is_mut,
                    params: cparams,
                    ret: cret,
                } => {
                    let _ = is_mut;
                    if is_borrow || is_owned {
                        self.err_at(
                            "LX0319",
                            "`borrow`/`owned` 不能标注回调形参：函数指针按值传递，没有所有权移交 C 的语义",
                            f.span,
                        );
                    }
                    let mut bad_param: Option<String> = None;
                    let mut rawbuf_param: Option<String> = None;
                    for cp in cparams.iter() {
                        if self.ty_contains_rawbuf(cp) && rawbuf_param.is_none() {
                            rawbuf_param = Some(cp.render());
                        }
                        if !self.ffi_cb_param_ok(cp, 1) && bad_param.is_none() {
                            bad_param = Some(cp.render());
                        }
                    }
                    // FFI 阶段 13：回调返回位置允许 `Ptr<T>`（C 侧 `void *`，lx 按
                    // 不可复制不透明句柄返回），与回调形参的 Ptr 支持对齐。
                    let ret_ok = self.ffi_cb_ret_ok(cret, 0);
                    let rawbuf_ret = !ret_ok && self.ty_contains_rawbuf(cret);
                    if let Some(bad) = rawbuf_param {
                        self.err_at(
                            "LX0393",
                            format!(
                                "extern fn `{}` 的回调形参不支持 `RawBuf` 类型 `{bad}`：RawBuf 不能跨回调边界传递；回调内如需访问缓冲请在 lx 侧读取或改用 `Ptr<T>`/拷贝后的 `Vec<T>`",
                                f.name
                            ),
                            f.span,
                        );
                    } else if let Some(bad) = bad_param {
                        self.err_at(
                            "LX0321",
                            format!(
                                "extern fn `{}` 的回调形参不支持类型 `{bad}`（回调参数只支持标量、`str`/`&str`、`Ptr<T>`、纯标量 struct、`Vec<T>`/`&[T]` 容器与一层嵌套回调）",
                                f.name
                            ),
                            f.span,
                        );
                    } else if rawbuf_ret {
                        self.err_at(
                            "LX0393",
                            format!(
                                "extern fn `{}` 的回调形参返回类型 `{}` 含 `RawBuf`，不能跨回调边界返回：C 没有对应所有权类型；请改为返回 `Ptr<T>` 或在 lx 侧拷贝",
                                f.name,
                                cret.render()
                            ),
                            f.span,
                        );
                    } else if !ret_ok {
                        self.err_at(
                            "LX0321",
                            format!(
                                "extern fn `{}` 的回调形参返回类型 `{}` 不支持（回调返回只支持标量、`()`、`Ptr<T>`、`str` 与纯标量 struct）",
                                f.name,
                                cret.render()
                            ),
                            f.span,
                        );
                    }
                    FfiKind::Callback
                }
                _ => {
                    if self.ty_contains_rawbuf(ty) {
                        self.err_at(
                            "LX0393",
                            format!(
                                "extern fn `{}` 的形参类型 `{}` 含 `RawBuf`，不能按值跨 FFI 传递：`RawBuf<T>` 只能作具名形参并标 `#[ffi(borrow = [...])]`（展开为 `T *data, int64_t len`）",
                                f.name,
                                ty.render()
                            ),
                            f.span,
                        );
                    } else {
                        self.err_at(
                            "LX0321",
                            format!(
                                "extern fn `{}` 的形参类型 `{}` 不能直接跨 FFI 传递（v1 只支持标量、`str`/`&str`、`Ptr<T>`、纯标量 struct 与一层嵌套回调）",
                                f.name,
                                ty.render()
                            ),
                            f.span,
                        );
                    }
                    FfiKind::Value
                }
            };
            // 标量上的多余 borrow/owned 标注（Ptr/str 分支已在上面处理）
            if matches!(kind, FfiKind::Value)
                && (is_borrow || is_owned)
                && matches!(ty, Ty::Int(_) | Ty::Bool | Ty::Char | Ty::Float(_))
            {
                let key = if is_borrow { "borrow" } else { "owned" };
                self.err_at(
                    "LX0319",
                    format!(
                        "`#[ffi({key} = [...])]` 只能标注 `Ptr<T>`（或 `str`/`&str` 的 borrow）形参，`{}` 是标量按值传递",
                        ty.render()
                    ),
                    f.span,
                );
            }
            kinds[i] = kind;
        }
        // 返回类型（v1 暂不支持返回 str：方案 A 未落地；NULL 用 Ptr<T>）
        match ret {
            Ty::Unit | Ty::Int(_) | Ty::Bool | Ty::Char | Ty::Float(_) => {}
            Ty::Tuple(v) if v.is_empty() => {}
            Ty::Ptr(_) => {}
            Ty::Named { name, args } if args.is_empty() && self.ffi_scalar_struct_ok(name) => {}
            // RawBuf 稿阶段 C（LX0393）：C 没有对应所有权类型，禁止返回 RawBuf。
            Ty::Named { name, .. } if name == "RawBuf" => {
                self.err_at(
                    "LX0393",
                    format!(
                        "extern fn `{}` 不能返回 `RawBuf<T>`：C 没有对应所有权类型；C 返回的外部内存请用 `Ptr<T>` + `defer`，或由 lx 侧用 `RawBuf::from_slice` 拷贝",
                        f.name
                    ),
                    f.span,
                );
            }
            // FFI 阶段 4（P4 方案 A）：返回 `str` 按 C 的 NUL 终止 `const char*` 约定，
            // 进入 lx 后立即拷贝到托管堆；C 返回 NULL 时得到空串。
            Ty::Str => {}
            // FFI 阶段 10：C 按值返回 `lx_ffi_vec_view { const void *data; int64_t len; }`
            // 视图，进入 lx 后立即拷贝进托管 `Vec<T>`；空视图（data=NULL 或 len=0）得空 Vec。
            Ty::Named { name, args } if name == "Vec" && args.len() == 1 => {
                if !self.ffi_vec_elem_ok(&args[0]) {
                    self.err_at(
                        "LX0321",
                        format!(
                            "extern fn `{}` 返回的 `Vec<{}>` 元素类型不支持（只支持标量、`Ptr<T>`、`str`、纯标量 struct 与嵌套 `Vec<T>`）",
                            f.name,
                            args[0].render()
                        ),
                        f.span,
                    );
                }
            }
            // FFI 阶段 4/11：C 返回函数指针交给 lx 调用（`extern fn f(): fn(...): ...`）。
            // ABI 约束与回调形参一致：参数/返回仅限标量、Ptr、str/&str、纯标量 struct。
            // 阶段 11 起返回位置允许 `fn mut(...)`：C 函数指针虽无捕获环境，但每次返回都是
            // 一个新值，按 `fn mut` 的独占句柄语义使用（要绑定到可变变量才能调用、不可复制/
            // 共享），C ABI 与 trampoline 与 `fn(...)` 完全相同。
            Ty::Fn {
                is_mut: _,
                params: cparams,
                ret: cret,
            } => {
                let mut bad_param: Option<String> = None;
                let mut rawbuf_param: Option<String> = None;
                for cp in cparams.iter() {
                    if self.ty_contains_rawbuf(cp) && rawbuf_param.is_none() {
                        rawbuf_param = Some(cp.render());
                    }
                    if !self.ffi_cb_param_ok(cp, 0) && bad_param.is_none() {
                        bad_param = Some(cp.render());
                    }
                }
                // FFI 阶段 13：C 返回函数指针的返回位置同样允许 `Ptr<T>`。
                let ret_ok = self.ffi_cb_ret_ok(cret, 0);
                let rawbuf_ret = !ret_ok && self.ty_contains_rawbuf(cret);
                if let Some(bad) = rawbuf_param {
                    self.err_at(
                        "LX0393",
                        format!(
                            "extern fn `{}` 返回的函数指针不支持 `RawBuf` 参数类型 `{bad}`：RawBuf 不能跨回调/函数指针边界传递",
                            f.name
                        ),
                        f.span,
                    );
                } else if let Some(bad) = bad_param {
                    self.err_at(
                        "LX0321",
                        format!(
                            "extern fn `{}` 返回的函数指针不支持参数类型 `{bad}`（只支持标量、`str`/`&str`、`Ptr<T>` 与纯标量 struct）",
                            f.name
                        ),
                        f.span,
                    );
                } else if rawbuf_ret {
                    self.err_at(
                        "LX0393",
                        format!(
                            "extern fn `{}` 返回的函数指针不支持含 `RawBuf` 的返回类型 `{}`：C 没有对应所有权类型",
                            f.name,
                            cret.render()
                        ),
                        f.span,
                    );
                } else if !ret_ok {
                    self.err_at(
                        "LX0321",
                        format!(
                            "extern fn `{}` 返回的函数指针不支持返回类型 `{}`（只支持标量、`()`、`Ptr<T>` 与纯标量 struct）",
                            f.name,
                            cret.render()
                        ),
                        f.span,
                    );
                }
            }
            // FFI 剩余边界（已拍板不放开）：切片是无法管理生命周期的借用视图，不把 C 缓冲
            // 伪装成 lx 切片；C 返回数组一律走阶段 10 的 `Vec<T>` 视图 + 深拷贝。
            Ty::Ref { inner, .. } if matches!(inner.as_ref(), Ty::Slice(_)) => self.err_at(
                "LX0321",
                format!(
                    "extern fn `{}` 不能返回切片 `{}`：切片是无法管理生命周期的借用视图，不能把 C 缓冲伪装成 lx 切片；C 返回数组请改用 `Vec<T>`（按值视图 + 深拷贝），或返回 `Ptr<T>` + 长度访问器",
                    f.name,
                    ret.render()
                ),
                f.span,
            ),
            Ty::Ref { .. } => self.err_at(
                "LX0321",
                format!(
                    "extern fn `{}` 不能返回引用 `{}`：字符串返回请用 `str`（C 侧 `const char*`，NUL 终止，立即拷贝进托管堆），其它借用请用 `Ptr<T>` 不透明句柄",
                    f.name,
                    ret.render()
                ),
                f.span,
            ),
            _ => {
                if self.ty_contains_rawbuf(ret) {
                    self.err_at(
                        "LX0393",
                        format!(
                            "extern fn `{}` 的返回类型 `{}` 含 `RawBuf`，不能跨 FFI 返回：C 没有对应所有权类型；请用 `Ptr<T>` + `defer` 或返回 `Vec<T>` 后拷贝",
                            f.name,
                            ret.render()
                        ),
                        f.span,
                    );
                } else {
                    self.err_at(
                        "LX0321",
                        format!(
                            "extern fn `{}` 的返回类型 `{}` 不能直接跨 FFI 传递（v1 只支持标量、`()`、`Ptr<T>`、`str`、`Vec<T>` 与纯标量 struct）",
                            f.name,
                            ret.render()
                        ),
                        f.span,
                    );
                }
            }
        }
        // P13：同一 symbol 多处声明按签名去重，异签名报 LX0324
        let key = self.key_of(&f.name);
        if let Some((ek, ep, er, ev, _, ename)) = self.extern_syms.get(&symbol) {
            let same = *ek == kinds
                && *ev == f.is_variadic
                && ep.len() == params.len()
                && ep
                    .iter()
                    .zip(params.iter())
                    .all(|(a, b)| a.render() == b.render())
                && er.render() == ret.render();
            if !same {
                self.err_at(
                    "LX0324",
                    format!(
                        "符号 `{symbol}` 被多个 `extern fn` 以不同签名声明（此前由 `{ename}` 声明）"
                    ),
                    f.span,
                );
            }
        } else {
            self.extern_syms.insert(
                symbol.clone(),
                (
                    kinds.clone(),
                    params.to_vec(),
                    ret.clone(),
                    f.is_variadic,
                    f.span,
                    key,
                ),
            );
        }
        Some(FfiInfo {
            symbol,
            kinds,
            is_variadic: f.is_variadic,
        })
    }

    fn check_fn(
        &mut self,
        f: &FnDecl,
        impl_target: Option<Ty>,
        extra_generics: &[String],
        extra_bounds: &[(String, Vec<String>)],
    ) {
        if f.attrs.iter().any(|a| a.name == "test") {
            // `#[test]` 的函数由 `lx test` 直接调用：没有实参、没有返回值、没有泛型，
            // 失败只能来自 `assert` 或 `panic`。这些约束在语义层一次说清，
            // 免得等到测试驱动器里才发现签名不对。
            if !f.params.is_empty() {
                self.err_at(
                    "LX0283",
                    format!("`#[test]` 函数 `{}` 不能有参数", f.name),
                    f.span,
                );
            }
            if f.ret.is_some() {
                self.err_at(
                    "LX0284",
                    format!(
                        "`#[test]` 函数 `{}` 不能声明返回类型；失败请用 `assert`",
                        f.name
                    ),
                    f.span,
                );
            }
            if !f.generics.is_empty() || f.is_async {
                self.err_at(
                    "LX0284",
                    format!("`#[test]` 函数 `{}` 不能是泛型或异步函数", f.name),
                    f.span,
                );
            }
            if f.name == "main" {
                self.err_at(
                    "LX0285",
                    "`main` 不能标 `#[test]`；测试函数请换个名字",
                    f.span,
                );
            }
        }
        if f.attrs.iter().any(|a| a.name == "bench") {
            // `#[bench]`：签名固定为 `fn name(b: &mut core::bench::Bench)`，
            // 由 `lx bench` 生成的 C 驱动直接调用；校验在这里一次说清。
            let has_test = f.attrs.iter().any(|a| a.name == "test");
            if impl_target.is_some() || f.name == "main" || has_test {
                self.err_at(
                    "LX0395",
                    format!(
                        "`#[bench]` 只能用在自由函数上，不能标在 `{}` 上（方法、`main` 与 `#[test]` 函数都不可标）；正确写法：`#[bench] fn bench_name(b: &mut core::bench::Bench) {{ ... }}`",
                        f.name
                    ),
                    f.span,
                );
            } else {
                if f.params.len() != 1 || f.params[0].self_kind.is_some() {
                    self.err_at(
                        "LX0396",
                        format!(
                            "`#[bench]` 函数 `{}` 必须恰好有一个参数；正确写法：`#[bench] fn bench_name(b: &mut core::bench::Bench) {{ ... }}`",
                            f.name
                        ),
                        f.span,
                    );
                } else {
                    let gnames = generic_names(&f.generics);
                    match &f.params[0].ty {
                        Some(t) => {
                            let ty = self.lower_ty(t, &gnames, f.params[0].span);
                            let want = Ty::Ref {
                                mutable: true,
                                inner: Box::new(Ty::Named {
                                    name: "core::bench::Bench".to_string(),
                                    args: Vec::new(),
                                }),
                            };
                            if ty != want {
                                self.err_at(
                                    "LX0397",
                                    format!(
                                        "`#[bench]` 函数 `{}` 的参数类型必须是 `&mut core::bench::Bench`；正确写法：`#[bench] fn bench_name(b: &mut core::bench::Bench) {{ ... }}`",
                                        f.name
                                    ),
                                    f.params[0].span,
                                );
                            }
                        }
                        None => self.err_at(
                            "LX0397",
                            format!(
                                "`#[bench]` 函数 `{}` 的参数必须标注类型；正确写法：`#[bench] fn bench_name(b: &mut core::bench::Bench) {{ ... }}`",
                                f.name
                            ),
                            f.params[0].span,
                        ),
                    }
                }
                if f.ret.is_some() || !f.generics.is_empty() || f.is_async {
                    self.err_at(
                        "LX0398",
                        format!(
                            "`#[bench]` 函数 `{}` 不能声明返回类型，也不能是泛型或异步函数；正确写法：`#[bench] fn bench_name(b: &mut core::bench::Bench) {{ ... }}`",
                            f.name
                        ),
                        f.span,
                    );
                }
            }
        }
        if f.attrs.iter().any(|a| a.name == "should_panic")
            && !f.attrs.iter().any(|a| a.name == "test")
        {
            // `#[should_panic]` 只对 `#[test]` 函数有意义：不是测试函数就报错。
            // 语义：期望测试触发 panic；panic 则通过、正常返回则失败（见 test_one_file）。
            self.err_at(
                "LX0288",
                format!(
                    "`#[should_panic]` 只能用在 `#[test]` 函数上；`{}` 不是测试函数",
                    f.name
                ),
                f.span,
            );
        }
        if f.attrs.iter().any(|a| a.name == "snapshot") && !f.attrs.iter().any(|a| a.name == "test")
        {
            // `#[snapshot]` 只对 `#[test]` 函数有意义：标在别的函数上没有快照可比。
            self.err_at(
                "LX0289",
                format!(
                    "`#[snapshot]` 只能用在 `#[test]` 函数上；`{}` 不是测试函数",
                    f.name
                ),
                f.span,
            );
        }
        if f.attrs.iter().any(|a| a.name == "ignore")
            && !f
                .attrs
                .iter()
                .any(|a| a.name == "test" || a.name == "bench")
        {
            // `#[ignore]` 只对 `#[test]` / `#[bench]` 函数有意义：标在别的函数上没人会跳过它。
            self.err_at(
                "LX0296",
                format!(
                    "`#[ignore]` 只能用在 `#[test]` 或 `#[bench]` 函数上；`{}` 既不是测试也不是基准",
                    f.name
                ),
                f.span,
            );
        }
        if f.is_async && !f.generics.is_empty() {
            self.err_at(
                "LX0301",
                format!("泛型 `async fn {}` 暂未实现（§16 v0）", f.name),
                f.span,
            );
        }
        if f.is_async && f.is_blocking {
            self.err_at(
                "LX0302",
                format!(
                    "`async fn {}` 不能同时标 `blocking`（§17.5：两者互斥）",
                    f.name
                ),
                f.span,
            );
        }
        if f.is_blocking && f.name == "drop" && impl_target.is_some() {
            self.err_at(
                "E0214",
                "`drop` 不能标 `blocking`（§17.5/§5.5：清理段禁止阻塞）",
                f.span,
            );
        }
        let info = match self.fns.get(&f.name) {
            Some(i) => i.clone(),
            None => FnInfo::default(),
        };
        let mut generics = generic_names(&f.generics);
        for g in extra_generics {
            if !generics.contains(g) {
                generics.push(g.clone());
            }
        }
        // 方法体里既能看见自己 `fn f<U: …>` 的约束，也能看见 impl 头上的
        // `impl<T: Ord> Vec<T>`——后者决定方法体里能不能对 `T` 做大小比较；
        // 返回类型里的 `T::Item` 投影也需要约束表，所以在降级签名前就换好。
        let fbounds = self.resolve_bounds(&f.generics, f.span);
        let saved_bounds =
            std::mem::replace(&mut self.cur_bounds, merge_bounds(fbounds, extra_bounds));
        let ret = f
            .ret
            .as_ref()
            .map(|t| self.lower_ty(t, &generics, f.span))
            .unwrap_or(Ty::Unit);

        let saved_self = self.self_ty.take();
        let saved_ret = std::mem::replace(&mut self.ret_ty, ret.clone());
        let saved_span = self.cur_span;
        let saved_generics = std::mem::replace(&mut self.cur_generics, generics.clone());
        self.cur_span = f.span;

        let fn_local_start = self.locals.len();
        self.scope_locals.push(self.locals.len());

        self.scopes.push(HashMap::new());
        self.self_ty = impl_target.clone();
        // 内建类型的 `impl`：`self` 一律按值绑定（`str` 是 16 字节可复制视图，
        // 代码生成也按值传）。否则方法体里 `self + "…"` 这类算术会看到 `&str`。
        let builtin_self = impl_target
            .as_ref()
            .filter(|t| builtin_impl_key(t).is_some())
            .cloned();

        // 参数
        for p in &f.params {
            let self_kind = match p.self_kind {
                Some(_) if builtin_self.is_some() => Some(SelfKind::Value),
                k => k,
            };
            match self_kind {
                Some(SelfKind::Value) => {
                    let ty = impl_target.clone().unwrap_or(Ty::Error);
                    self.declare_local("self", ty, p.is_mut, false, p.span);
                }
                Some(SelfKind::Ref) => {
                    let inner = impl_target.clone().unwrap_or(Ty::Error);
                    self.declare_local(
                        "self",
                        Ty::Ref {
                            mutable: false,
                            inner: Box::new(inner),
                        },
                        false,
                        false,
                        p.span,
                    );
                }
                Some(SelfKind::Static) => {}
                Some(SelfKind::RefMut) => {
                    let inner = impl_target.clone().unwrap_or(Ty::Error);
                    self.declare_local(
                        "self",
                        Ty::Ref {
                            mutable: true,
                            inner: Box::new(inner),
                        },
                        false,
                        false,
                        p.span,
                    );
                }
                None => {
                    let name = p.name.clone().unwrap_or_default();
                    let ty = match &p.ty {
                        Some(t) => self.lower_ty(t, &generics, f.span),
                        None => Ty::Error,
                    };
                    self.declare_local(&name, ty, p.is_mut, false, p.span);
                }
            }
        }
        // 默认值必须在形参声明之后检查：它可以引用**前面的**形参（P3=A），
        // 但不得引用自身/后续形参、不得出现 return/defer，且被引用的形参必须 Copy。
        self.check_param_defaults(f, &generics);
        // 泛型参数在当前函数内可用（较低优先级，仅作类型名）
        let _ = &info.generics;

        // `extern fn`（FFI 稿 v1.2 P1=A）：签名与形参已登记，调用按 ABI 直接映射到
        // C 符号，没有 lx 函数体可检查，下面整段跳过。阶段 1 只支持顶层 extern。
        if f.is_extern {
            if impl_target.is_some() {
                self.err_at(
                    "LX0318",
                    format!("`extern fn {}` 只能写在顶层，不能作为方法", f.name),
                    f.span,
                );
            }
            return;
        }
        // 下面都是「有体函数」的检查。非 extern 的 FnDecl 必有体（parser 保证），
        // 拿不到就跳过体检查，不做 unwrap 以免坏输入直接 panic。
        let Some(body) = &f.body else {
            return;
        };

        if f.name == "drop" && impl_target.is_some() {
            // §8.1 P5：drop 体的禁令与 moved-out 检查
            self.check_drop_body(body);
        }
        if f.name == "close" && impl_target.is_some() {
            // §6.1：`close()` 不得调用自身的 `drop()`（无意义，且 drop 会在
            // 作用域退出时再跑一次）。其余 drop 相关禁令不适用于 close。
            let mut hits = Vec::new();
            walk_drop_block(body, &mut hits);
            for (code, msg, span) in hits {
                if code == "E0212" && msg.contains("自身的") {
                    self.diags.push(Diag::new(
                        "LX0215",
                        "`close()` 不得调用自身的 `drop()`（§6.1）：`drop` 会在作用域退出时再跑一次"
                            .to_string(),
                        span,
                    ));
                }
            }
        }
        let saved_async = self.cur_async_fn.take();
        let saved_awaits = std::mem::take(&mut self.await_points);
        let async_key = if f.is_async && f.generics.is_empty() {
            Some(match &impl_target {
                Some(t) => format!("method@{}@{}", t.render(), f.name),
                None => f.name.clone(),
            })
        } else {
            None
        };
        if let Some(k) = &async_key {
            self.in_async += 1;
            self.cur_async_fn = Some(k.clone());
        }
        // 借用/访问日志是全局池；E0406/E0407 后检查只能看当前函数新增的部分，
        // 否则前面函数遗留的借用会被误算到本函数的挂起点上。
        let borrow_base = self.borrows.len();
        let access_base = self.accesses.len();
        let body_ty = if f.name == "drop" && impl_target.is_some() {
            self.in_drop_body += 1;
            let t = self.block(body, Some(&ret));
            self.in_drop_body -= 1;
            t
        } else {
            self.block(body, Some(&ret))
        };
        if async_key.is_some() {
            self.in_async -= 1;
            self.cur_async_fn = None;
            // §16.4 E0406/E0407：借用不得跨越挂起点。挂起点与借用都按全局
            // point 记账，body 检查完毕后借用的 end 已是最终值，这里做后检查。
            let awaits = std::mem::take(&mut self.await_points);
            // 借用区间与 resolve_borrows 同一算法：按访问日志取最后一次使用。
            // 只看本函数新增的借用与访问（borrow_base/access_base 在函数体前记录）。
            let access_log = &self.accesses[access_base..];
            for (p, span) in &awaits {
                for b in self.borrows[borrow_base..].iter() {
                    let mut bend = b.start;
                    for a in access_log {
                        if b.carriers.contains(&a.local) && a.point >= b.start {
                            bend = bend.max(a.point);
                        }
                    }
                    if b.escaped {
                        bend = bend.max(self.fn_end);
                    }
                    let bend = bend.max(b.min_end);
                    if b.start > *p || bend <= *p {
                        continue;
                    }
                    let on_self = self.local_name(b.local).as_deref() == Some("self");
                    let (code, msg) = if on_self {
                        (
                            "E0407",
                            "`self` 的字段借用不得跨越挂起点（§16.4）：先 `let x = self.field` 取所有权值（或复制）再 `.await`",
                        )
                    } else {
                        (
                            "E0406",
                            "借用不得跨越挂起点（§16.4）：在 `.await` 之前结束借用，或把需要跨挂起的数据 move 成所有权值",
                        )
                    };
                    self.diags.push(Diag::new(code, msg.to_string(), *span));
                }
            }
        }
        self.cur_async_fn = saved_async;
        self.await_points = saved_awaits;
        if !ret.is_error() && !body_ty.is_error() && !self.compatible(&body_ty, &ret) {
            self.err_at(
                "LX0223",
                format!(
                    "函数 `{}` 的返回类型是 {}，但函数体产生 {}",
                    f.name,
                    ret.render(),
                    body_ty.render()
                ),
                f.span,
            );
        }

        self.self_ty = saved_self;
        self.ret_ty = saved_ret;
        self.cur_span = saved_span;
        self.cur_bounds = saved_bounds;
        self.cur_generics = saved_generics;
        // §6.7：形参层的 `MustClose` 值同样要在函数出口前收尾
        self.check_unclosed();
        // 未在调用点推断出类型实参的泛型函数值：在函数出口统一报 LX0252，
        // 让 `lx check` 与 `lx run` 看到同一条诊断（不必拖到 codegen）。
        let leftover: Vec<(usize, Vec<String>, Span)> = self
            .fn_value_generics
            .iter()
            .filter(|(idx, _)| **idx >= fn_local_start)
            .map(|(idx, (gens, span))| (*idx, gens.clone(), *span))
            .collect();
        for (idx, gens, span) in leftover {
            self.fn_value_generics.remove(&idx);
            self.err_at(
                "LX0252",
                format!(
                    "无法推断泛型函数值的类型实参 `{}`：请写明确的 `fn(...)` 类型标注，或在调用点提供实参以便反推",
                    gens.first().map(String::as_str).unwrap_or("T")
                ),
                span,
            );
        }
        self.scope_locals.pop();
        self.scopes.pop();
    }

    // ---- 作用域 --------------------------------------------------------

    /// 形参默认值的声明点检查（设计稿 P3=A / §3.7）。
    ///
    /// 默认值在**调用点**求值，因此它只能看见形参表本身：
    /// - 可引用前面的形参，且该形参必须 `Copy`（否则默认值会移动刚绑定的形参）；
    /// - 不得引用自身或后面的形参（定序不了）；
    /// - 不得出现 `return` / `defer` / `errdefer`（调用点上下文没有这些）；
    /// - 表达式必须与形参类型一致。
    fn check_param_defaults(&mut self, f: &FnDecl, generics: &[String]) {
        if f.params.iter().all(|p| p.default.is_none()) {
            return;
        }
        if f.is_extern {
            self.err_at(
                "LX0343",
                format!(
                    "`extern fn {}` 的形参不能有默认值（C 侧没有缺省实参）",
                    f.name
                ),
                f.span,
            );
            return;
        }
        // 形参名 → (位置, 类型)，只含非 self 形参
        let mut names: Vec<(String, Ty)> = Vec::new();
        for p in &f.params {
            if p.self_kind.is_some() {
                continue;
            }
            let ty = match &p.ty {
                Some(t) => self.lower_ty(t, generics, f.span),
                None => Ty::Error,
            };
            names.push((p.name.clone().unwrap_or_default(), ty));
        }
        for (i, p) in f
            .params
            .iter()
            .filter(|p| p.self_kind.is_none())
            .enumerate()
        {
            let Some(d) = &p.default else { continue };
            let pname = names[i].0.clone();
            let mut bad = false;
            crate::lower::walk_ro(
                d,
                &mut |e| {
                    if let ExprKind::Path(path) = &e.kind
                        && path.len() == 1
                        && let Some(j) = names.iter().position(|(n, _)| *n == path[0])
                    {
                        if j >= i {
                            let why = if j == i {
                                "引用自身"
                            } else {
                                "引用了后面的形参（顺序无法确定）"
                            };
                            self.err_at(
                                "LX0343",
                                format!("形参 `{}` 的默认值{why}", names[i].0),
                                e.span,
                            );
                            bad = true;
                        } else if !self.class(&names[j].1).is_copy() {
                            // 泛型形参的复制性要到单态化才确定，v1 一律拒绝：
                            // 承接临时量既进默认值又进调用，非 Copy 会被用两次。
                            let why = if names[j].1.has_param() {
                                "在单态化前无法判定是否 Copy"
                            } else {
                                "非 Copy"
                            };
                            self.err_at(
                                "LX0343",
                                format!(
                                    "默认值引用的形参 `{}` 类型是 {}（{why}）：默认值会把它移走",
                                    names[j].0,
                                    names[j].1.render()
                                ),
                                e.span,
                            );
                            bad = true;
                        }
                    }
                },
                &mut |_| {},
            );
            // return / defer / errdefer 在默认值里没有意义（求值点在调用方）
            let mut banned: Option<&'static str> = None;
            crate::lower::walk_ro(d, &mut |_| {}, &mut |s| {
                if banned.is_some() {
                    return;
                }
                match s.kind {
                    StmtKind::Return(_) => banned = Some("return"),
                    StmtKind::Defer(_) => banned = Some("defer"),
                    StmtKind::ErrDefer(_) => banned = Some("errdefer"),
                    _ => {}
                }
            });
            if banned.is_some() {
                self.err_at(
                    "LX0343",
                    format!(
                        "形参 `{}` 的默认值里不能出现 `{}`（在调用点求值，没有这些语义）",
                        names[i].0,
                        banned.unwrap_or_default()
                    ),
                    d.span,
                );
                bad = true;
            }
            if bad {
                continue;
            }
            // 类型：默认值必须能当形参用（字面量按形参宽度取值）
            let want = names[i].1.clone();
            self.cur_span = d.span;
            let got = self.expr(d, Some(&want));
            self.unit_arg_error(&got, &want, Some(d));
            self.eq_or_report(&got, &want, "默认值类型与形参类型不匹配");
            let _ = pname;
        }
    }

    fn declare_local(&mut self, name: &str, ty: Ty, mutable: bool, borrowed: bool, span: Span) {
        let depth = self.scopes.len();
        let idx = self.locals.len();
        let must_close = self.ty_must_close(&ty);
        // LSP：声明表与 locals 同下标；临时量（空名）留占位以对齐下标。
        self.local_syms.defs.push(LocalSym {
            name: name.to_string(),
            decl_span: span,
            ty: ty.render(),
        });
        self.locals.push(Local {
            ty,
            mutable,
            borrowed,
            moved: Vec::new(),
            moved_span: Span::default(),
            decl_depth: depth,
            decl_span: span,
            must_close,
            closed_span: None,
            deferred_span: None,
            captured_span: None,
        });
        if !name.is_empty() {
            self.scopes
                .last_mut()
                .expect("scope")
                .insert(name.to_string(), idx);
        }
    }

    /// 名字解析：调用位置上的 `f` 若已经被局部量（参数、`let`）遮蔽，就
    /// 不再是「全局函数 `f`」。
    ///
    /// 用于 `call` 里按名字查 `self.fns` 的那几处判定（async / blocking /
    /// 泛型）。不看遮蔽会张冠李戴：`core/map.lx` 里的组合子参数就叫 `f`，
    /// 用户一旦声明 `fn f`，组合子体内的 `f(p.0, p.1)` 就会被当成调用用户的
    /// 那个函数，报一堆无关的 `E0403` / `LX0221`。
    fn unshadowed_fn(&self, name: &str) -> Option<FnInfo> {
        if self.lookup_local(name).is_some() {
            return None;
        }
        self.fns.get(name).cloned()
    }

    /// 调用点被调者的 `FnInfo`：裸名（含 `use` 导入与当前模块）、多段路径
    /// （`m::f`、`self::f`、`@pkg::f`）。本地变量遮蔽时不返回自由函数。
    fn callee_fn_info(&self, callee: &Expr) -> Option<FnInfo> {
        match &callee.kind {
            ExprKind::Path(p) if p.len() == 1 => {
                if self.lookup_local(&p[0]).is_some() {
                    None
                } else {
                    self.fn_of(&p[0]).cloned()
                }
            }
            ExprKind::Path(p) => self.resolve_path(p).and_then(|k| self.fns.get(&k).cloned()),
            _ => None,
        }
    }

    fn lookup_local(&self, name: &str) -> Option<usize> {
        for s in self.scopes.iter().rev() {
            if let Some(i) = s.get(name) {
                return Some(*i);
            }
        }
        None
    }

    /// §6.5：记录 `defer` 捕获的局部量（接收者与实参的根），捕获后 move 报 `E0310`。
    ///
    /// 只认 place 形式（`conn`、`conn.a`）；容器元素、跨函数转移不在 v1 范围内。
    fn mark_defer_captures(&mut self, e: &Expr, span: Span) {
        let ExprKind::Call { callee, args, .. } = &e.kind else {
            return;
        };
        let mut roots: Vec<usize> = Vec::new();
        let recv_root = match &callee.kind {
            ExprKind::Field { base, .. } => self.place_path(base),
            _ => None,
        };
        if let Some((i, _)) = recv_root {
            roots.push(i);
        }
        for a in args {
            if let Some((i, _)) = self.place_path(a) {
                roots.push(i);
            }
        }
        for i in roots {
            if self.locals[i].deferred_span.is_none() {
                self.locals[i].deferred_span = Some(span);
            }
        }
    }

    /// `MustClose(T)`：类型上声明了 `close()`（§6.1、§6.7）。
    ///
    /// 只认直接具名类型。容器里存放的值（`Vec<Conn>`）与跨函数传递不在 v1 的
    /// 尽力而为范围内（§6.7 的「为什么是告警」第 1 条）。
    fn ty_must_close(&self, t: &Ty) -> bool {
        match t {
            Ty::Named { name, .. } => self.drop_infos.get(name).is_some_and(|d| d.must_close),
            _ => false,
        }
    }

    /// ¦17.7：这个类型（含容器元素、数组、元组字段）是否携带用户 `drop()`。
    ///
    /// 只读 `drop_infos`（P1/P2 已算好的 `NeedsRelease`），不重新求不动点。
    fn ty_has_drop(&self, t: &Ty) -> bool {
        match t {
            Ty::Named { name, args } => {
                if name == "RawBuf" {
                    return true;
                }
                if self.drop_infos.get(name).is_some_and(|d| d.needs_release) {
                    return true;
                }
                match Self::builtin_container_args(name) {
                    Some(n) => args.iter().take(n).any(|a| self.ty_has_drop(a)),
                    None => false,
                }
            }
            Ty::Array(e, _) => self.ty_has_drop(e),
            Ty::Tuple(items) => items.iter().any(|t| self.ty_has_drop(t)),
            _ => false,
        }
    }

    /// §6.7：作用域退出时，本层声明的 `MustClose` 值若既没有 `close()`、也没有被
    /// `defer` 注册、也没有移交给其它持有者，给告警 `W0101`。
    ///
    /// 告警而非错误：`drop()` 兜底保证不泄漏 OS 资源，缺失的只是协议级收尾。
    fn check_unclosed(&mut self) {
        let depth = self.scopes.len();
        let start = self.scope_locals.last().copied().unwrap_or(0);
        let mut hits: Vec<(String, Span)> = Vec::new();
        for l in self.locals[start.min(self.locals.len())..].iter() {
            if l.decl_depth != depth || !l.must_close || l.borrowed {
                continue;
            }
            // 已显式关闭、或整体/部分移交出去，都算收尾完成
            if l.closed_span.is_some() || !l.moved.is_empty() {
                continue;
            }
            hits.push((l.ty.render(), l.decl_span));
        }
        for (ty, span) in hits {
            self.diags.push(Diag::new(
                "W0101",
                format!(
                    "`{ty}` 实现了 `MustClose`，但离开作用域前没有 `close()`（§6.7）；\
                     用 `defer` 注册收尾可消除本告警"
                ),
                span,
            ));
        }

        // ¦17.7：被闭包捕获的绑定会被提升到托管堆（共享单元），
        // 作用域退出时只回收存储、不跑 `drop()`；要确定性清理请用 `defer`。
        // `MustClose` 的情形仍由 `W0101` 负责，不重复报同一处。
        let mut hoisted: Vec<(String, Span)> = Vec::new();
        for i in start.min(self.locals.len())..self.locals.len() {
            let l = &self.locals[i];
            if l.decl_depth != depth || l.borrowed || l.must_close || l.captured_span.is_none() {
                continue;
            }
            // 已 `close()`、已移出、或已用 `defer` 收尾：作用域退出时确实不需要本地析构
            if l.closed_span.is_some() || !l.moved.is_empty() || l.deferred_span.is_some() {
                continue;
            }
            // 没有用户 `drop()` 的类型（整数、`str`、普通结构体等）没有可观察的析构，不告警
            if !self.ty_has_drop(&l.ty) {
                continue;
            }
            // 含 `RawBuf`：捕获点已报 LX0391 错误，不再叠 W0111 告警
            let lty = l.ty.clone();
            let lspan = l.decl_span;
            if self.ty_contains_rawbuf(&lty) {
                continue;
            }
            hoisted.push((lty.render(), lspan));
        }
        for (ty, span) in hoisted {
            self.diags.push(Diag::new(
                "W0111",
                format!(
                    "`{ty}` 被闭包捕获后提升到托管堆（¦17.7），作用域退出时不执行 `drop()`；\
                     需要确定性析构时只捕获所需字段，或用 `defer` 注册收尾"
                ),
                span,
            ));
        }
    }

    /// 错误路径设计稿 §7.1 第 1 条：语句位置裸丢弃 `Result`/`Option` 给 `W0121`。
    ///
    /// 只盯「调用形状」（`f()`、`x.f()`、`f().await`）——`if` / `match` / 块作语句时，
    /// 它们的值类型是各分支拼出来的，报在这里只会变成噪音。`let _ = …` 走的是
    /// `Let` 语句、不经过这里，天然不告警（设计稿要求「显式丢弃」静默）。
    ///
    /// 告警而非错误：存量代码里裸调用很多，直接升错误会一次打红全部门禁；
    /// 按仓库纪律先报告，存量清零后再进 `lx check --strict`。
    fn warn_dropped_result(&mut self, expr: &Expr, ty: &Ty, span: Span) {
        let Ty::Named { name, .. } = ty else { return };
        if name != "Result" && name != "Option" {
            return;
        }
        let mut bare = expr;
        while let ExprKind::Group(inner) = &bare.kind {
            bare = inner;
        }
        let discarded_call = match &bare.kind {
            ExprKind::Call { .. } => true,
            ExprKind::Await { base } => matches!(base.kind, ExprKind::Call { .. }),
            _ => false,
        };
        if !discarded_call {
            return;
        }
        let shown = if name == "Option" {
            "可选值 `T?`".to_string()
        } else {
            "`Result`".to_string()
        };
        self.diags.push(Diag::new(
            "W0121",
            format!("丢弃了{shown}：用 `?` 传播、`or {{ … }}` 或 `or 默认值` 就地兜底，或 `let _ = …` 显式丢弃"),
            span,
        ));
    }

    fn read_local(&mut self, idx: usize, mutate: bool) -> Ty {
        // LSP：记录一次局部量引用；cur_span 已被调用方设为标识符/表达式 span。
        self.local_syms.refs.push((self.cur_span, idx));
        if self.locals[idx].borrowed && mutate {
            self.err("LX0214", "借用的数据不可修改");
            return Ty::Error;
        }
        // 闭包捕获：登记到所有包含该变量的闭包 frame（DESIGN 的传递捕获）
        let decl_depth = self.locals[idx].decl_depth;
        let mut captured = false;
        for frame in self.frames.iter_mut() {
            if decl_depth <= frame.base_depth {
                captured = true;
                if let Some(entry) = frame.captures.iter_mut().find(|(i, _)| *i == idx) {
                    entry.1 |= mutate;
                } else {
                    frame.captures.push((idx, mutate));
                }
            }
        }
        if captured && self.locals[idx].captured_span.is_none() {
            // §17.7：捕获即提升到托管堆，作用域退出不再有确定性析构（W0111）
            let ty = self.locals[idx].ty.clone();
            if self.ty_contains_rawbuf(&ty) {
                // RawBuf 稿 §4.4（P4=A）：线性资源不得被闭包捕获提升到 GC 堆
                self.err(
                    "LX0391",
                    format!(
                        "含 `RawBuf` 的值 `{}` 不能被闭包捕获：闭包环境在 GC 堆上，作用域退出时不执行确定性释放；请改为 `.to_vec()` 交出管理权，或只捕获标量字段 / 显式 `.free()`",
                        ty.render()
                    ),
                );
            }
            self.locals[idx].captured_span = Some(self.cur_span);
        }
        self.locals[idx].ty.clone()
    }

    // ---- 位置访问：部分移动 + 借用事件 ---------------------------------

    fn region(&self) -> usize {
        self.frames.len()
    }

    /// 解析表达式对应的位置：根局部变量 + 相对字段路径。
    /// 通过引用解引用（`*r`）返回 None——重借用不算对原变量的访问。
    fn place_path(&self, e: &Expr) -> Option<(usize, Vec<String>)> {
        match &e.kind {
            ExprKind::Path(p) if p.len() == 1 => self.lookup_local(&p[0]).map(|i| (i, Vec::new())),
            // `self` 是一个真正的局部（§8.1 P5）：`self.field` 必须参与
            // moved-out 集合与 E0301 检查，否则 `drop` 体里移出字段后再读不会报错
            ExprKind::SelfExpr => self.lookup_local("self").map(|i| (i, Vec::new())),
            ExprKind::Field { base, name } => self.place_path(base).map(|(i, mut path)| {
                path.push(name.clone());
                (i, path)
            }),
            ExprKind::Slice { base, .. } => self.place_path(base),
            ExprKind::Index { base, .. } => self.place_path(base).map(|(i, mut path)| {
                path.push("[]".to_string());
                (i, path)
            }),
            // `*r.a` 与 `(*r).a` 都归到 r 名下的 `*` 路径
            ExprKind::Unary {
                op: UnOp::Deref,
                expr,
            } => self.place_path(expr).map(|(i, mut path)| {
                path.push("*".to_string());
                (i, path)
            }),
            ExprKind::Group(inner) => self.place_path(inner),
            _ => None,
        }
    }

    fn moved_hit(&self, idx: usize, path: &[String]) -> Option<Vec<String>> {
        self.locals[idx]
            .moved
            .iter()
            .find(|m| path_overlap(m, path))
            .cloned()
    }

    /// 已 move 后再次使用的诊断（§8.5）。
    ///
    /// 判定条件与核心语言的 `LX0201` 完全相同，只是编号分属两套规范：
    /// `drop()` 体内按资源规范报 `E0301`（「使用已 move 的字段」），
    /// 其余位置沿用 `LX0201`（「使用已移动的值」）。
    fn moved_use_diag(&self, path: &[String], hit: &[String]) -> Diag {
        let from = if hit.is_empty() {
            "整体".to_string()
        } else {
            hit.join(".")
        };
        // 整体使用一个已经移出字段的值：说清楚是「部分移出后整体不可用」
        let what = if path.is_empty() {
            "整体值".to_string()
        } else {
            format!("`{}`", path.join("."))
        };
        if self.in_drop_body > 0 {
            let msg = if path.is_empty() {
                format!("字段 `{from}` 已被 move，不能再整体使用 `self`（§7.2）")
            } else {
                format!("使用了已 move 的字段 {what}（§7.2）：此前已从 `{from}` 移出")
            };
            Diag::new("E0301", msg, self.cur_span)
        } else {
            let msg = if path.is_empty() {
                format!("值已有字段被移动（`{from}`），不能再整体使用")
            } else {
                format!("使用了已移动的值 {what}（此前移动的路径：{from}）")
            };
            Diag::new("LX0201", msg, self.cur_span)
        }
    }

    fn access(&mut self, local: usize, path: Vec<String>, kind: AccessKind) {
        let span = self.cur_span;
        let region = self.region();
        let path_text = || {
            if path.is_empty() {
                String::new()
            } else {
                format!(" 的字段 `{}`", path.join("."))
            }
        };
        match kind {
            AccessKind::Move => {
                if self.locals[local].borrowed {
                    self.diags.push(Diag::new(
                        "LX0217",
                        format!("不能从借用里移出值{}", path_text()),
                        span,
                    ));
                    return;
                }
                if let Some(hit) = self.moved_hit(local, &path) {
                    let d = self.moved_use_diag(&path, &hit);
                    self.diags.push(d);
                    return;
                }
                // §6.5：被 `defer` 捕获的局部量，捕获之后不得再 move 出作用域。
                // `defer` 自身的求值期（`in_defer > 0`）属于捕获动作，不在此列。
                if self.in_defer == 0 && self.locals[local].deferred_span.is_some() {
                    self.diags.push(Diag::new(
                        "E0310",
                        format!(
                            "局部量被 `defer` 捕获后不得 move 出作用域{}（§6.5）；\
                             需要转移所有权时先取消对应的 `defer`",
                            path_text()
                        ),
                        span,
                    ));
                    // 不 return：语义上确实移走了，继续记录 `moved`，
                    // 免得同一个值再报一次 `W0101`
                }
                self.locals[local].moved.push(path.clone());
                self.locals[local].moved_span = span;
            }
            AccessKind::Read | AccessKind::Write => {
                if let Some(hit) = self.moved_hit(local, &path) {
                    let d = self.moved_use_diag(&path, &hit);
                    self.diags.push(d);
                    return;
                }
                if kind == AccessKind::Write {
                    // 重新赋值会把该路径覆盖回来
                    if path.is_empty() {
                        self.locals[local].moved.clear();
                    } else {
                        let p = path.clone();
                        self.locals[local].moved.retain(|m| {
                            !(m.len() >= p.len() && m.iter().zip(p.iter()).all(|(a, b)| a == b))
                                && !(p.len() > m.len()
                                    && p.iter().zip(m.iter()).all(|(a, b)| a == b))
                        });
                    }
                }
            }
        }
        self.accesses.push(Access {
            point: self.point,
            local,
            path,
            kind,
            region,
            span,
        });
    }

    // ---- 类型转换 ------------------------------------------------------

    /// 逐个校验并展开函数类型别名：即使别名没被用到，体内的未知类型/循环引用也要报出来。
    fn lower_aliases(&mut self) {
        for key in self.alias_order.clone() {
            let span = self
                .type_aliases
                .get(&key)
                .map(|a| a.span)
                .unwrap_or_default();
            let _ = self.resolve_alias_ty(&key, &[], &[], span);
        }
    }

    /// 把别名键展开成 `Ty`（按定义所在模块解析体内类型名，并缓存结果）。
    /// `args` 为调用点给的类型实参（泛型名义别名）；非泛型别名必须为空。
    /// `outer_generics` 是使用处的泛型参数名——嵌套别名的实参里出现外层
    /// 参数（`Outer<T> = Text<T>` 的 `Text<T>`）时按它解析成 `Ty::Param`。
    fn resolve_alias_ty(
        &mut self,
        key: &str,
        args: &[Type],
        outer_generics: &[String],
        span: Span,
    ) -> Ty {
        if args.is_empty() {
            if let Some(t) = self.alias_tys.get(key) {
                return t.clone();
            }
        }
        if self.alias_active.iter().any(|k| k == key) {
            let leaf = key.rsplit("::").next().unwrap_or(key);
            self.err_at(
                "LX0299",
                format!("类型别名 `{leaf}` 循环引用：别名不能直接或间接地引用自己"),
                span,
            );
            return Ty::Error;
        }
        let Some(info) = self.type_aliases.get(key).cloned() else {
            return Ty::Error;
        };
        if !args.is_empty() && args.len() != info.generics.len() {
            let leaf = key.rsplit("::").next().unwrap_or(key);
            self.err_at(
                "LX0238",
                format!(
                    "泛型类型别名 `{leaf}` 需要 {} 个类型实参，实际给了 {}",
                    info.generics.len(),
                    args.len()
                ),
                span,
            );
            return Ty::Error;
        }
        self.alias_active.push(key.to_string());
        let saved = std::mem::replace(&mut self.mod_path, info.module);
        // 无实参调用（`lower_aliases` 校验路径）：泛型参数按占位 Param
        // 降低——别名体里的 `T` 解析成 Ty::Param 而不是「未知类型」。
        let ty = self.lower_ty_at(&info.ty, &info.generics, span, 0);
        self.mod_path = saved;
        self.alias_active.pop();
        if args.is_empty() {
            if !info.generics.is_empty() {
                // 泛型别名的无实参形态只用于声明校验，不缓存（缓存键含实参）
                return ty;
            }
            self.alias_tys.insert(key.to_string(), ty.clone());
            return ty;
        }
        // 泛型别名：把调用点实参替换进目标类型（别名是透明的）
        let mut bound = std::collections::HashMap::new();
        for (g, a) in info.generics.iter().zip(args) {
            let at = self.lower_ty_at(a, outer_generics, span, 0);
            bound.insert(g.clone(), at);
        }
        subst_ty(&ty, &bound)
    }

    /// 别名的类型实参个数校验（泛型名义别名按参数个数；函数类型别名不接受实参）。
    fn alias_args_check(&mut self, key: &str, args: &[Type], span: Span) -> bool {
        let Some(info) = self.type_aliases.get(key) else {
            return true;
        };
        if info.generics.is_empty() {
            if args.is_empty() {
                return true;
            }
            let leaf = key.rsplit("::").next().unwrap_or(key);
            self.err_at(
                "LX0238",
                format!(
                    "`{leaf}` 是函数类型别名，不接受类型实参（泛型别名请写成 `type Name[T] = …`）"
                ),
                span,
            );
            return false;
        }
        if args.len() == info.generics.len() {
            return true;
        }
        let leaf = key.rsplit("::").next().unwrap_or(key);
        self.err_at(
            "LX0238",
            format!(
                "泛型类型别名 `{leaf}` 需要 {} 个类型实参，实际给了 {}",
                info.generics.len(),
                args.len()
            ),
            span,
        );
        false
    }

    fn lower_ty(&mut self, t: &Type, generics: &[String], span: Span) -> Ty {
        self.lower_ty_at(t, generics, span, 0)
    }

    /// 顶层也不许出现 `&mut` 的类型位置（结构体字段、枚举载荷、返回类型）：
    /// 这些值会活过被借用者的作用域。形参和 `let` 别名不走这里。
    /// 标准库（`@core/*.lx`）自己要用 `Option<&mut T>`（`Vec::get_mut`），
    /// 那份代码是我们审过的内部实现；限制只针对用户程序。
    fn in_std(&self) -> bool {
        self.force_std || self.mod_path.first().map(|s| s == "core").unwrap_or(false)
    }

    /// 解析外部不透明类型的全路径键（`FILE` / `@m::FILE`）。
    fn extern_type_key_of(&self, path: &[String]) -> Option<String> {
        if path.len() == 1 {
            self.name_keys(&path[0])
                .into_iter()
                .find(|k| self.extern_types.contains(k))
        } else {
            self.path_keys(path)
                .into_iter()
                .find(|k| self.extern_types.contains(k))
        }
    }

    /// 降低 `Ptr<T>` 的标记实参：不透明类型 `extern type Handle<T>;` 可以直接
    /// 作为标记（包括嵌套在别的外部类型实参里），且不会像正常值类型那样报 LX0328。
    fn lower_marker_ty(&mut self, t: &Type, generics: &[String], span: Span, depth: usize) -> Ty {
        if let Type::Path { path, args } = t
            && let Some(key) = self.extern_type_key_of(path)
        {
            if !self.require_visible(&key, span, "类型") {
                return Ty::Error;
            }
            let want = *self.extern_type_generics.get(&key).unwrap_or(&0);
            if args.len() != want {
                self.err_at(
                    "LX0238",
                    format!(
                        "外部类型 `{key}` 需要 {want} 个类型实参，实际给了 {}",
                        args.len()
                    ),
                    span,
                );
                return Ty::Error;
            }
            let lowered = args
                .iter()
                .map(|a| self.lower_marker_ty(a, generics, span, depth + 1))
                .collect();
            return Ty::Named {
                name: key,
                args: lowered,
            };
        }
        self.lower_ty_at(t, generics, span, depth)
    }

    fn lower_ty_stored(&mut self, t: &Type, generics: &[String], span: Span, what: &str) -> Ty {
        if matches!(t, Type::Ref { mutable: true, .. }) && !self.in_std() {
            self.err_at(
                "LX0303",
                format!(
                    "`&mut` 引用不能出现在{what}：它的生命周期只到这次调用，存下来会在源作用域退出后悬垂——需要写回就用形参 `&mut` 或下标赋值"
                ),
                span,
            );
        }
        self.lower_ty_at(t, generics, span, 0)
    }

    // ---- RawBuf 稿 §4：线性无托管数据块的类型检查辅助 ----

    fn rawbuf_elem_ok(&self, t: &Ty) -> bool {
        matches!(
            t,
            Ty::Int(_) | Ty::Float(FloatTy::F32) | Ty::Float(FloatTy::F64) | Ty::Bool | Ty::Char
        )
    }

    /// RawBuf 稿 §4.4（P5=A）：`unsafe share struct/enum` 里不许含 `RawBuf`——
    /// 跨线程共享不可变/可变别名会让确定性释放失去唯一所有者。
    fn check_rawbuf_unsafe_share(&mut self) {
        // 分层检查：基线类型（`base_keys`）在基线阶段已校验过，跳过
        let keys: Vec<String> = self
            .unsafe_share
            .iter()
            .filter(|k| !self.base_keys.contains(*k))
            .cloned()
            .collect();
        for key in keys {
            if let Some(info) = self.structs.get(&key).cloned() {
                if info
                    .fields
                    .iter()
                    .any(|(_, ft)| self.ty_contains_rawbuf(ft))
                {
                    self.err_at(
                        "LX0391",
                        "含 `RawBuf` 的类型不能声明为 `unsafe share`：跨线程共享会让确定性释放失去唯一所有者",
                        info.span,
                    );
                }
            }
            if let Some(info) = self.enums.get(&key).cloned() {
                let has = info.variants.iter().any(|(_, vf)| match vf {
                    VarFields::Unit => false,
                    VarFields::Tuple(ts) => ts.iter().any(|t| self.ty_contains_rawbuf(t)),
                    VarFields::Struct(fs) => fs.iter().any(|(_, t)| self.ty_contains_rawbuf(t)),
                });
                if has {
                    self.err_at(
                        "LX0391",
                        "含 `RawBuf` 的类型不能声明为 `unsafe share`：跨线程共享会让确定性释放失去唯一所有者",
                        info.span,
                    );
                }
            }
        }
    }

    /// 递归判断类型是否含 `RawBuf`（用于 LX0391：禁止进 GC 容器 / 闭包捕获 / GC 装箱）
    fn ty_contains_rawbuf(&self, t: &Ty) -> bool {
        let mut seen = HashSet::new();
        self.ty_contains_rawbuf_rec(t, &mut seen)
    }

    fn ty_contains_rawbuf_rec(&self, t: &Ty, seen: &mut HashSet<String>) -> bool {
        match t {
            Ty::Named { name, args } => {
                if name == "RawBuf" {
                    return true;
                }
                if args.iter().any(|a| self.ty_contains_rawbuf_rec(a, seen)) {
                    return true;
                }
                let key = format!(
                    "{}<{}>",
                    name,
                    args.iter()
                        .map(|a| a.render())
                        .collect::<Vec<_>>()
                        .join(",")
                );
                if !seen.insert(key) {
                    return false;
                }
                if let Some(info) = self.struct_of(name) {
                    for (_, ft) in &info.fields {
                        let f = substitute(&info.generics, args, ft);
                        if self.ty_contains_rawbuf_rec(&f, seen) {
                            return true;
                        }
                    }
                }
                if let Some(info) = self.enum_of(name) {
                    for (_, vf) in &info.variants {
                        let tys: Vec<&Ty> = match vf {
                            VarFields::Unit => Vec::new(),
                            VarFields::Tuple(ts) => ts.iter().collect(),
                            VarFields::Struct(fs) => fs.iter().map(|(_, t)| t).collect(),
                        };
                        for ft in tys {
                            let f = substitute(&info.generics, args, ft);
                            if self.ty_contains_rawbuf_rec(&f, seen) {
                                return true;
                            }
                        }
                    }
                }
                false
            }
            Ty::Array(inner, _) => self.ty_contains_rawbuf_rec(inner, seen),
            Ty::Tuple(items) => items.iter().any(|a| self.ty_contains_rawbuf_rec(a, seen)),
            Ty::Ref { inner, .. } | Ty::Slice(inner) => self.ty_contains_rawbuf_rec(inner, seen),
            Ty::Fn { params, ret, .. } => {
                params.iter().any(|p| self.ty_contains_rawbuf_rec(p, seen))
                    || self.ty_contains_rawbuf_rec(ret, seen)
            }
            _ => false,
        }
    }

    fn rawbuf_int_arg(&mut self, e: &Expr) -> Ty {
        let t = self.expr(e, Some(&Ty::Int(IntTy::Usize)));
        if !t.is_error() && !self.is_int(&t) {
            self.err_at("LX0210", "`RawBuf` 的长度/偏移参数必须是整数", e.span);
            return Ty::Error;
        }
        if !t.is_error()
            && matches!(
                t,
                Ty::Int(IntTy::I8 | IntTy::I16 | IntTy::I32 | IntTy::I64 | IntTy::Isize)
            )
        {
            // 有符号整数允许，运行时按负值 panic
        }
        t
    }

    /// `RawBuf<f32>::zeroed(4)` 这类关联函数调用
    fn rawbuf_generic_call(
        &mut self,
        path: &[String],
        ty_args: &[Type],
        args: &[Expr],
        span: Span,
    ) -> Ty {
        let ok_path = path.len() == 2 && path[0] == "RawBuf";
        if !ok_path {
            for a in args {
                let _ = self.expr(a, None);
            }
            self.err_at(
                "LX0250",
                "泛型路径只支持内建 `RawBuf<T>::with_capacity / zeroed / filled / from_slice`",
                span,
            );
            return Ty::Error;
        }
        let method = path[1].as_str();
        if ty_args.len() != 1 {
            for a in args {
                let _ = self.expr(a, None);
            }
            self.err_at(
                "LX0392",
                "`RawBuf<T>` 需要正好 1 个类型实参（如 `RawBuf<f32>::zeroed(4)`）",
                span,
            );
            return Ty::Error;
        }
        let gens = self.cur_generics.clone();
        let elem = self.lower_ty_at(&ty_args[0], &gens, span, 0);
        if elem.is_error() {
            for a in args {
                let _ = self.expr(a, None);
            }
            return Ty::Error;
        }
        if !self.rawbuf_elem_ok(&elem) {
            for a in args {
                let _ = self.expr(a, None);
            }
            self.err_at(
                "LX0390",
                format!(
                    "`RawBuf<T>` 的元素类型必须是标量 Copy 类型\
                     （i8/i16/i32/i64/isize、u8/u16/u32/u64/usize、f32/f64、bool、char），\
                     实际是 {}",
                    elem.render()
                ),
                span,
            );
            return Ty::Error;
        }
        let ret = Ty::Named {
            name: "RawBuf".into(),
            args: vec![elem.clone()],
        };
        match method {
            "with_capacity" | "zeroed" => {
                if args.len() != 1 {
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    self.err_at(
                        "LX0210",
                        format!("`RawBuf<{}>::{method}` 需要 1 个整数参数", elem.render()),
                        span,
                    );
                    return ret;
                }
                let _ = self.rawbuf_int_arg(&args[0]);
            }
            "filled" => {
                if args.len() != 2 {
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    self.err_at(
                        "LX0210",
                        format!(
                            "`RawBuf<{}>::filled(len, value)` 需要 2 个参数",
                            elem.render()
                        ),
                        span,
                    );
                    return ret;
                }
                let _ = self.rawbuf_int_arg(&args[0]);
                let vt = self.expr(&args[1], Some(&elem));
                self.eq_or_report(&vt, &elem, "`RawBuf::filled` 的填充值类型不匹配");
            }
            "from_slice" => {
                if args.len() != 1 {
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    self.err_at(
                        "LX0210",
                        format!(
                            "`RawBuf<{}>::from_slice(&[T])` 需要 1 个切片参数",
                            elem.render()
                        ),
                        span,
                    );
                    return ret;
                }
                let want = Ty::Ref {
                    mutable: false,
                    inner: Box::new(Ty::Slice(Box::new(elem.clone()))),
                };
                let st = self.expr(&args[0], Some(&want));
                self.eq_or_report(&st, &want, "`RawBuf::from_slice` 需要 `&[T]` 切片参数");
            }
            _ => {
                for a in args {
                    let _ = self.expr(a, None);
                }
                self.err_at(
                    "LX0246",
                    format!(
                        "`RawBuf` 没有关联函数 `{method}`（可用：`with_capacity`、`zeroed`、`filled`、`from_slice`）"
                    ),
                    span,
                );
                return Ty::Error;
            }
        }
        ret
    }

    fn rawbuf_read_access(&mut self, base: &Expr) {
        if let Some((local, path)) = self.place_path(base) {
            self.access(local, path, AccessKind::Read);
        }
    }

    /// 对 `RawBuf` 做破坏性操作：写访问 + 开启可变借用（让与已有借用的冲突按 LX0216/LX0217 报出）
    fn rawbuf_write_borrow(&mut self, base: &Expr) {
        self.require_base_writable(base);
        self.point += 1;
        if let Some((local, path)) = self.place_path(base) {
            self.access(local, path, AccessKind::Write);
        }
        self.point += 1;
        let _ = self.borrow(base, true);
    }

    /// `RawBuf<T>` 的方法检查（RawBuf 稿 §4.3；不提供 `new`/迭代器/排序等）
    fn rawbuf_method(&mut self, base: &Expr, name: &str, args: &[Expr], elem: &Ty) -> Ty {
        let disp = format!("RawBuf<{}>", elem.render());
        let check_arity = |this: &mut Self, n: usize| -> bool {
            if args.len() != n {
                for a in args {
                    let _ = this.expr(a, None);
                }
                this.err(
                    "LX0210",
                    format!(
                        "`{disp}::{name}` 需要 {n} 个参数，实际给了 {} 个",
                        args.len()
                    ),
                );
                return false;
            }
            true
        };
        match name {
            "len" | "is_empty" | "capacity" => {
                if !check_arity(self, 0) {
                    return Ty::Error;
                }
                self.rawbuf_read_access(base);
                match name {
                    "len" => Ty::Int(IntTy::Usize),
                    "capacity" => Ty::Int(IntTy::Usize),
                    _ => Ty::Bool,
                }
            }
            "clear" => {
                if !check_arity(self, 0) {
                    return Ty::Error;
                }
                self.rawbuf_write_borrow(base);
                Ty::Unit
            }
            "free" => {
                if !check_arity(self, 0) {
                    return Ty::Error;
                }
                self.rawbuf_write_borrow(base);
                Ty::Unit
            }
            "reserve" => {
                if !check_arity(self, 1) {
                    return Ty::Error;
                }
                self.rawbuf_write_borrow(base);
                let _ = self.rawbuf_int_arg(&args[0]);
                Ty::Unit
            }
            "push" | "fill" => {
                if !check_arity(self, 1) {
                    return Ty::Error;
                }
                self.rawbuf_write_borrow(base);
                let vt = self.expr(&args[0], Some(elem));
                self.eq_or_report(&vt, elem, &format!("`{disp}::{name}` 的元素类型不匹配"));
                Ty::Unit
            }
            "pop" => {
                if !check_arity(self, 0) {
                    return Ty::Error;
                }
                self.rawbuf_write_borrow(base);
                Ty::Named {
                    name: "Option".into(),
                    args: vec![elem.clone()],
                }
            }
            "resize" => {
                if !check_arity(self, 2) {
                    return Ty::Error;
                }
                self.rawbuf_write_borrow(base);
                let _ = self.rawbuf_int_arg(&args[0]);
                let vt = self.expr(&args[1], Some(elem));
                self.eq_or_report(&vt, elem, "`RawBuf::resize` 的填充值类型不匹配");
                Ty::Unit
            }
            "copy_from_slice" => {
                if !check_arity(self, 1) {
                    return Ty::Error;
                }
                self.rawbuf_write_borrow(base);
                let want = Ty::Ref {
                    mutable: false,
                    inner: Box::new(Ty::Slice(Box::new(elem.clone()))),
                };
                let st = self.expr(&args[0], Some(&want));
                self.eq_or_report(&st, &want, "`RawBuf::copy_from_slice` 需要 `&[T]` 切片参数");
                Ty::Unit
            }
            "copy_within" => {
                if !check_arity(self, 3) {
                    return Ty::Error;
                }
                self.rawbuf_write_borrow(base);
                for a in args {
                    let _ = self.rawbuf_int_arg(a);
                }
                Ty::Unit
            }
            "as_slice" => {
                if !check_arity(self, 0) {
                    return Ty::Error;
                }
                self.rawbuf_read_access(base);
                // 直接借用（不走 borrow_escape）：`let s = b.as_slice()` 的借用区间
                // 由载体 `s` 的最后一次使用决定，之后仍可继续写 `b`
                let _ = self.borrow(base, false);
                Ty::Ref {
                    mutable: false,
                    inner: Box::new(Ty::Slice(Box::new(elem.clone()))),
                }
            }
            "as_mut_slice" => {
                if !check_arity(self, 0) {
                    return Ty::Error;
                }
                self.require_base_writable(base);
                self.point += 1;
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Write);
                }
                let _ = self.borrow(base, true);
                Ty::Ref {
                    mutable: true,
                    inner: Box::new(Ty::Slice(Box::new(elem.clone()))),
                }
            }
            "to_vec" => {
                if !check_arity(self, 0) {
                    return Ty::Error;
                }
                self.rawbuf_read_access(base);
                Ty::Named {
                    name: "Vec".into(),
                    args: vec![elem.clone()],
                }
            }
            _ => {
                for a in args {
                    let _ = self.expr(a, None);
                }
                self.err(
                    "LX0246",
                    format!(
                        "`{disp}` 没有方法 `{name}`（可用：len/is_empty/capacity/clear/reserve/\
                         resize/push/pop/free/fill/copy_from_slice/copy_within/as_slice/\
                         as_mut_slice/to_vec；遍历用 `0..b.len()` 或 `b.as_slice()`）"
                    ),
                );
                Ty::Error
            }
        }
    }

    fn lower_ty_at(&mut self, t: &Type, generics: &[String], span: Span, depth: usize) -> Ty {
        match t {
            Type::Path { path, args } => {
                // `Self::Item`：按当前 impl 块的关联类型绑定回落成具体类型。
                if args.is_empty() && path.len() == 2 && path[0] == "Self" {
                    if let Some(ty) = self.cur_assoc.get(&path[1]).cloned() {
                        return ty;
                    }
                    if let Some(p) = self.cur_self_param.clone() {
                        if let Some((tr, assoc)) = self.find_generic_assoc(&p, &path[1]) {
                            return Ty::Projection {
                                param: Box::new(Ty::Param(p)),
                                trait_name: tr,
                                assoc,
                            };
                        }
                    }
                    self.err_at(
                        "LX0254",
                        format!("`Self::{}` 不是当前 trait 的关联类型", path[1]),
                        span,
                    );
                    return Ty::Error;
                }
                // `T::Item`：泛型参数上的关联类型投影，约束里必须声明该关联类型。
                if args.is_empty() && path.len() == 2 && generics.contains(&path[0]) {
                    let p = path[0].clone();
                    match self.find_generic_assoc_strict(&p, &path[1]) {
                        Ok((tr, assoc)) => {
                            return Ty::Projection {
                                param: Box::new(Ty::Param(p)),
                                trait_name: tr,
                                assoc,
                            };
                        }
                        Err(Some(msg)) => {
                            self.err_at("LX0262", msg, span);
                            return Ty::Error;
                        }
                        Err(None) => {
                            self.err_at(
                                "LX0254",
                                format!(
                                    "`{p}::{}`：泛型参数 `{p}` 的约束里没有关联类型 `{}`",
                                    path[1], path[1]
                                ),
                                span,
                            );
                            return Ty::Error;
                        }
                    }
                }
                // 限定类型路径（`@shape::Rect`）：先按模块路径解析出全路径键
                if path.len() > 1 {
                    let lowered: Vec<Ty> = args
                        .iter()
                        .map(|a| self.lower_ty_at(a, generics, span, depth + 1))
                        .collect();
                    if let Some(key) = self.path_keys(path).into_iter().find(|k| {
                        self.structs.contains_key(k)
                            || self.enums.contains_key(k)
                            || self.type_aliases.contains_key(k)
                    }) {
                        if self.type_aliases.contains_key(&key) {
                            if !self.require_visible(&key, span, "类型") {
                                return Ty::Error;
                            }
                            if !self.alias_args_check(&key, args, span) {
                                return Ty::Error;
                            }
                            return self.resolve_alias_ty(&key, args, generics, span);
                        }
                        if !self.require_visible(&key, span, "类型") {
                            return Ty::Error;
                        }
                        return Ty::Named {
                            name: key,
                            args: lowered,
                        };
                    }
                    if let Some(key) = self
                        .path_keys(path)
                        .into_iter()
                        .find(|k| self.extern_types.contains(k))
                    {
                        if !self.require_visible(&key, span, "类型") {
                            return Ty::Error;
                        }
                        self.err_at(
                            "LX0328",
                            format!(
                                "外部不透明类型 `{}` 不能直接当值类型，只能作为 `Ptr<...>` 的类型标记",
                                path.iter()
                                    .filter(|s| s.as_str() != "@" && s.as_str() != "self")
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join("::")
                            ),
                            span,
                        );
                        return Ty::Error;
                    }
                    let shown: Vec<&str> = path
                        .iter()
                        .filter(|s| s.as_str() != "@" && s.as_str() != "self")
                        .map(|s| s.as_str())
                        .collect();
                    if shown.len() == 1 && shown[0] == "RawBuf" && !self.user_type_named("RawBuf") {
                        self.err_at(
                            "LX0392",
                            "`RawBuf<T>` 需要正好 1 个类型实参（如 `RawBuf<f32>`）",
                            span,
                        );
                        return Ty::Error;
                    }
                    self.err_at("LX0207", format!("未知类型 `{}`", shown.join("::")), span);
                    return Ty::Error;
                }
                let name = path.last().cloned().unwrap_or_default();
                if let Some(k) = IntTy::from_name(&name) {
                    return Ty::Int(k);
                }
                let user_box = name == "Box" && self.user_type_named("Box");
                match name.as_str() {
                    // FFI 稿 P8：`Ptr<T>` 复用泛型路径，parser 零改动；T 只作标记，
                    // 允许 `Ptr<()>`（纯地址）。缺实参/多实参报 LX0325。
                    "Ptr" => {
                        if args.len() != 1 {
                            self.err_at(
                                "LX0325",
                                "`Ptr<T>` 需要正好 1 个类型实参（纯地址句柄写 `Ptr<()>`）",
                                span,
                            );
                            return Ty::Error;
                        }
                        let inner = self.lower_marker_ty(&args[0], generics, span, depth + 1);
                        return Ty::Ptr(Box::new(inner));
                    }
                    // FFI 阶段 6：保活回调句柄（`ffi_cb_keep` 返回），只接受一个回调签名
                    "FfiCallback" => {
                        if args.len() != 1 {
                            self.err_at(
                                "LX0238",
                                "`FfiCallback<fn(...): ...>` 需要正好 1 个回调签名类型实参",
                                span,
                            );
                            return Ty::Error;
                        }
                        let inner = self.lower_ty_at(&args[0], generics, span, depth + 1);
                        if !inner.is_error() && !matches!(inner, Ty::Fn { .. }) {
                            self.err_at(
                                "LX0332",
                                format!(
                                    "`FfiCallback` 的类型实参必须是 `fn(...): ...` 回调签名，实际给了 {}",
                                    inner.render()
                                ),
                                span,
                            );
                            return Ty::Error;
                        }
                        return Ty::Named {
                            name: "FfiCallback".into(),
                            args: vec![inner],
                        };
                    }
                    "f32" => return Ty::Float(FloatTy::F32),
                    "f64" => return Ty::Float(FloatTy::F64),
                    "bool" => return Ty::Bool,
                    "char" => return Ty::Char,
                    "str" => return Ty::Str,
                    "Box" if !user_box => {
                        if args.len() != 1 {
                            self.err_at("LX0238", "`Box<T>` 需要 1 个类型实参", span);
                            return Ty::Error;
                        }
                        let inner = self.lower_ty_at(&args[0], generics, span, depth + 1);
                        if inner.is_error() {
                            return Ty::Error;
                        }
                        // `Box<dyn Trait>` 与拥有式 `dyn Trait` 同型。
                        if matches!(inner, Ty::Dyn { .. }) {
                            return inner;
                        }
                        if matches!(&inner, Ty::Named { name, .. } if name == "Box") {
                            self.err_at(
                                "LX0211",
                                "`Box<T>` 暂不支持嵌套装箱（`Box<Box<...>>`）",
                                span,
                            );
                            return Ty::Error;
                        }
                        if matches!(
                            &inner,
                            Ty::Ref { .. } | Ty::Slice(_) | Ty::Array(..) | Ty::Fn { .. }
                        ) {
                            self.err_at(
                                "LX0211",
                                format!(
                                    "`Box<T>` 的类型实参不能是借用/切片/数组/函数类型（实际 {}）",
                                    inner.render()
                                ),
                                span,
                            );
                            return Ty::Error;
                        }
                        if self.ty_contains_rawbuf(&inner) {
                            self.err_at(
                                "LX0391",
                                "含 `RawBuf` 的类型不能装箱到 GC 堆（`Box<...>`）：`RawBuf` 需要确定性释放；请用本地值或 `.to_vec()`",
                                span,
                            );
                            return Ty::Named {
                                name: "Box".into(),
                                args: vec![inner],
                            };
                        }
                        return Ty::Named {
                            name: "Box".into(),
                            args: vec![inner],
                        };
                    }
                    // RawBuf 稿 §4.4（P4=A）：线性无托管数据块，元素限标量 Copy 白名单
                    "RawBuf" => {
                        if args.len() != 1 {
                            self.err_at(
                                "LX0392",
                                "`RawBuf<T>` 需要正好 1 个类型实参（如 `RawBuf<f32>`）",
                                span,
                            );
                            return Ty::Error;
                        }
                        let e = self.lower_ty_at(&args[0], generics, span, depth + 1);
                        if e.is_error() {
                            return Ty::Error;
                        }
                        if !self.rawbuf_elem_ok(&e) {
                            self.err_at(
                                "LX0390",
                                format!(
                                    "`RawBuf<T>` 的元素类型必须是标量 Copy 类型（i8/i16/i32/i64/isize、u8/u16/u32/u64/usize、f32/f64、bool、char），实际是 {}；不支持嵌套 `RawBuf<RawBuf<T>>`、`str`、引用、`Ptr<T>`、struct/enum",
                                    e.render()
                                ),
                                span,
                            );
                            return Ty::Error;
                        }
                        return Ty::Named {
                            name: "RawBuf".into(),
                            args: vec![e],
                        };
                    }
                    "Vec" => {
                        if args.len() != 1 {
                            self.err_at("LX0238", "`Vec<T>` 需要 1 个类型实参", span);
                            return Ty::Error;
                        }
                        let a = self.lower_ty_at(&args[0], generics, span, depth + 1);
                        if self.ty_contains_rawbuf(&a) {
                            self.err_at(
                                "LX0391",
                                "含 `RawBuf` 的类型不能放进 GC 容器 `Vec<T>`：容器回收时机不确定，不会执行确定性释放；请用 `.to_vec()` 拷贝或显式 `.free()`",
                                span,
                            );
                            return Ty::Named {
                                name: "Vec".into(),
                                args: vec![a],
                            };
                        }
                        return Ty::Named {
                            name: "Vec".into(),
                            args: vec![a],
                        };
                    }
                    "Iter" => {
                        if args.len() != 1 {
                            self.err_at("LX0238", "`Iter<T>` 需要 1 个类型实参", span);
                            return Ty::Error;
                        }
                        let a = self.lower_ty_at(&args[0], generics, span, depth + 1);
                        if self.ty_contains_rawbuf(&a) {
                            self.err_at(
                                "LX0391",
                                "含 `RawBuf` 的类型不能放进 GC 容器 `Iter<T>`",
                                span,
                            );
                            return Ty::Named {
                                name: "Iter".into(),
                                args: vec![a],
                            };
                        }
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![a],
                        };
                    }
                    "Map" => {
                        if args.len() != 2 {
                            self.err_at("LX0238", "`Map<K, V>` 需要 2 个类型实参", span);
                            return Ty::Error;
                        }
                        let k = self.lower_ty_at(&args[0], generics, span, depth + 1);
                        let v = self.lower_ty_at(&args[1], generics, span, depth + 1);
                        if self.ty_contains_rawbuf(&k) || self.ty_contains_rawbuf(&v) {
                            self.err_at(
                                "LX0391",
                                "含 `RawBuf` 的类型不能放进 GC 容器 `Map<K, V>`：请用 `.to_vec()` 拷贝或显式 `.free()`",
                                span,
                            );
                            return Ty::Named {
                                name: "Map".into(),
                                args: vec![k, v],
                            };
                        }
                        self.check_map_key_ty(&k, span);
                        return Ty::Named {
                            name: "Map".into(),
                            args: vec![k, v],
                        };
                    }
                    "Set" => {
                        if args.len() != 1 {
                            self.err_at("LX0238", "`Set<T>` 需要 1 个类型实参", span);
                            return Ty::Error;
                        }
                        let t = self.lower_ty_at(&args[0], generics, span, depth + 1);
                        if self.ty_contains_rawbuf(&t) {
                            self.err_at(
                                "LX0391",
                                "含 `RawBuf` 的类型不能放进 GC 容器 `Set<T>`",
                                span,
                            );
                            return Ty::Named {
                                name: "Set".into(),
                                args: vec![t],
                            };
                        }
                        self.check_map_key_ty(&t, span);
                        return Ty::Named {
                            name: "Set".into(),
                            args: vec![t],
                        };
                    }
                    // 表条目句柄（`Map::entry` 的返回值）：只在 `m.entry(k)` 之后
                    // 用方法链操作，类型标注里可写 `MapEntry<K, V>`。它内部持有表的
                    // 可变借用，按 Unique 算（不能复制）
                    "MapEntry" => {
                        if args.len() != 2 {
                            self.err_at("LX0238", "`MapEntry<K, V>` 需要 2 个类型实参", span);
                            return Ty::Error;
                        }
                        let k = self.lower_ty_at(&args[0], generics, span, depth + 1);
                        let v = self.lower_ty_at(&args[1], generics, span, depth + 1);
                        return Ty::Named {
                            name: "MapEntry".into(),
                            args: vec![k, v],
                        };
                    }
                    // 任务句柄（§17.3 / §17.4）：spawn / spawn_blocking / spawn_thread
                    // 返回的句柄类型，允许在类型标注位置书写（结果类型为 T）。
                    "TaskHandle" | "JoinHandle" => {
                        if args.len() != 1 {
                            self.err_at("LX0238", format!("`{name}<T>` 需要 1 个类型实参"), span);
                            return Ty::Error;
                        }
                        let t = self.lower_ty_at(&args[0], generics, span, depth + 1);
                        return Ty::Named {
                            name: name.clone(),
                            args: vec![t],
                        };
                    }
                    _ => {}
                }
                if generics.iter().any(|g| *g == name) {
                    return Ty::Param(name);
                }
                let lowered: Vec<Ty> = args
                    .iter()
                    .map(|a| self.lower_ty_at(a, generics, span, depth + 1))
                    .collect();
                // 用户类型用全路径键（`m::Rect`），这样跨模块引用不会互相串
                if let Some(key) = self
                    .keys_for(&name)
                    .into_iter()
                    .find(|k| {
                        self.structs.contains_key(k)
                            || self.enums.contains_key(k)
                            || self.type_aliases.contains_key(k)
                    })
                    .or_else(|| {
                        if args.is_empty()
                            && self
                                .keys_for(&name)
                                .iter()
                                .all(|k| !self.type_aliases.contains_key(k))
                        {
                            self.struct_key_of(&name)
                        } else {
                            None
                        }
                    })
                {
                    if self.type_aliases.contains_key(&key) {
                        if !self.require_visible(&key, span, "类型") {
                            return Ty::Error;
                        }
                        if !self.alias_args_check(&key, args, span) {
                            return Ty::Error;
                        }
                        return self.resolve_alias_ty(&key, args, generics, span);
                    }
                    return Ty::Named {
                        name: key,
                        args: lowered,
                    };
                }
                if self.methods.keys().any(|(t, _)| *t == name) {
                    // 内建/原始类型上的 impl 目标（如 impl Display for i32）
                    return Ty::Named {
                        name,
                        args: lowered,
                    };
                }
                if let Some(key) = self
                    .name_keys(&name)
                    .into_iter()
                    .find(|k| self.extern_types.contains(k))
                {
                    if !self.require_visible(&key, span, "类型") {
                        return Ty::Error;
                    }
                    self.err_at(
                        "LX0328",
                        format!(
                            "外部不透明类型 `{name}` 不能直接当值类型，只能作为 `Ptr<...>` 的类型标记"
                        ),
                        span,
                    );
                    return Ty::Error;
                }
                self.err_at("LX0207", format!("未知类型 `{name}`"), span);
                Ty::Error
            }
            Type::Ref { mutable, inner } => {
                // `&dyn Trait` / `&mut dyn Trait`：借用胖指针（第一批 trait object）。
                if let Type::Dyn(parts) = inner.as_ref() {
                    let d = self.lower_dyn_type(parts, generics, span, depth);
                    if matches!(d, Ty::Error) {
                        return Ty::Error;
                    }
                    return Ty::Ref {
                        mutable: *mutable,
                        inner: Box::new(d),
                    };
                }
                // §5.2：`&mut` 不是可存储的引用。它只在「形参 / `let` 局部别名」
                // 这两个位置有意义——生命周期止于这次调用或这个块。一旦嵌进
                // 泛型实参、元组、数组、切片元素（`Vec<&mut T>`、`Option<&mut T>`），
                // 源缓冲区扩容或作用域退出后就是悬垂，而现行借用检查只认本地槽位。
                if *mutable && depth > 0 && !self.in_std() {
                    self.err_at(
                        "LX0303",
                        "`&mut` 引用不能嵌进类型：它只在形参和 `let` 别名里有效，不能存进 `Vec`/`Map`/`Option`/元组/数组——改元素用下标（`v[i] = x`）或 `iter_mut()`",
                        span,
                    );
                }
                Ty::Ref {
                    mutable: *mutable,
                    inner: Box::new(self.lower_ty_at(inner, generics, span, depth + 1)),
                }
            }
            Type::Array { elem, len } => {
                let e = self.lower_ty_at(elem, generics, span, depth + 1);
                // 长度可以是编译期整数：字面量、顶层 `const`、它们的算术组合。
                // 模块视角取**使用处**的 `mod_path`（常量本身在求值器里用声明处的）。
                let ctx = self.mod_path.clone();
                match self.const_inits.eval(len, &ctx) {
                    Ok(n) if n > 0 => Ty::Array(Box::new(e), n as usize),
                    Ok(_) => {
                        self.err_at("LX0239", "数组长度必须是正整数", span);
                        Ty::Error
                    }
                    Err(msg) => {
                        self.err_at("LX0239", format!("数组长度必须是编译期整数：{msg}"), span);
                        Ty::Error
                    }
                }
            }
            Type::Slice(inner) => {
                Ty::Slice(Box::new(self.lower_ty_at(inner, generics, span, depth + 1)))
            }
            Type::Tuple(items) => Ty::Tuple(
                items
                    .iter()
                    .map(|t| self.lower_ty_at(t, generics, span, depth + 1))
                    .collect(),
            ),
            Type::Fn {
                is_mut,
                params,
                ret,
            } => Ty::Fn {
                is_mut: *is_mut,
                // 函数类型的形参等价于普通函数形参：顶层允许 `&mut T`（调用点只借用一次），
                // 其内部仍按嵌套位置收紧（`Vec<&mut T>` 等继续 LX0303）。
                // 返回类型继续按嵌套位置处理：函数不能返回 `&mut`（生命周期会逃逸）。
                params: params
                    .iter()
                    .map(|t| self.lower_ty_at(t, generics, span, 0))
                    .collect(),
                ret: Box::new(
                    ret.as_ref()
                        .map(|t| self.lower_ty_at(t, generics, span, depth + 1))
                        .unwrap_or(Ty::Unit),
                ),
            },
            Type::Dyn(parts) => self.lower_dyn_type(parts, generics, span, depth),
            // 注意：`T raise E` 只在返回类型位合法；真正的效应拆解在 check_fn /
            // 函数类型 lowering 里做（P2）。这里兜底只取成功类型，避免级联报错。
            Type::Raise { base, .. } => self.lower_ty_at(base, generics, span, depth + 1),
            Type::Never => Ty::Never,
        }
    }

    /// `dyn Trait` / `dyn Trait<Assoc = Ty>` / `dyn A + B` 的共同降级：解析成员 trait 键、
    /// 规范化交集成员与关联类型绑定，并登记到 `dyn_refs` 供对象安全检查。借用与拥有式共用。
    fn lower_dyn_type(
        &mut self,
        parts_ast: &[DynTrait],
        generics: &[String],
        span: Span,
        depth: usize,
    ) -> Ty {
        if parts_ast.is_empty() {
            self.err_at("LX0263", "`dyn` 后缺少 trait 名", span);
            return Ty::Error;
        }
        let mut resolved: Vec<(String, Vec<Ty>)> = Vec::new();
        let mut provided = Vec::new();
        for part in parts_ast {
            if part.path.is_empty() {
                self.err_at("LX0263", "`dyn` 后缺少 trait 名", span);
                return Ty::Error;
            }
            let tr = TraitRef {
                path: part.path.clone(),
                args: part.args.clone(),
            };
            let name = match self.resolve_trait_ref(&tr, generics, span) {
                Some(key) => key,
                None => {
                    // 未知 trait（或实参个数错已报 LX0238）：沿用旧路径文本，
                    // 由 check_dyn_trait 负责报未知/对象安全诊断。
                    if part.args.is_empty() {
                        part.path
                            .iter()
                            .filter(|s| s.as_str() != "@" && s.as_str() != "self")
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("::")
                    } else {
                        tr.render()
                    }
                }
            };
            let args = self.trait_inst_args.get(&name).cloned().unwrap_or_default();
            resolved.push((name, args));
            for (bn, bt) in &part.bindings {
                let bty = self.lower_ty_at(bt, generics, span, depth + 1);
                provided.push((bn.clone(), bty));
            }
        }
        let keys: Vec<String> = resolved.iter().map(|(k, _)| k.clone()).collect();
        let canon = self.canonical_dyn_members(keys);
        let (trait_name, trait_args, members) = if canon.len() <= 1 {
            let key = canon
                .first()
                .cloned()
                .unwrap_or_else(|| resolved[0].0.clone());
            let args = resolved
                .iter()
                .find(|(k, _)| k == &key)
                .map(|(_, a)| a.clone())
                .unwrap_or_default();
            (key.clone(), args.clone(), vec![(key, args)])
        } else {
            let synth = self.ensure_dyn_join(canon.clone(), span);
            let members = canon
                .iter()
                .map(|m| {
                    let args = resolved
                        .iter()
                        .find(|(k, _)| k == m)
                        .map(|(_, a)| a.clone())
                        .unwrap_or_default();
                    (m.clone(), args)
                })
                .collect();
            (synth, Vec::new(), members)
        };
        let bindings = self.dyn_resolve_bindings(&trait_name, provided, generics, span);
        self.dyn_refs
            .push((trait_name.clone(), bindings.clone(), span));
        Ty::Dyn {
            trait_name,
            trait_args,
            bindings,
            parts: members,
        }
    }

    /// 展示用 trait 名：多 trait 交集身份展示为 `A + B`。
    fn dyn_display(&self, tr: &str) -> String {
        match self.dyn_join_members.get(tr) {
            Some(ms) => ms.join(" + "),
            None => tr.to_string(),
        }
    }

    /// 取多 trait 交集身份的成员列表；泛型替换产生的交集键可能尚未登记，
    /// 按规范化拼接格式 `"A + B"` 兜底拆出成员。
    fn dyn_members_of(&self, tr: &str) -> Option<Vec<String>> {
        if let Some(ms) = self.dyn_join_members.get(tr) {
            return Some(ms.clone());
        }
        split_dyn_join(tr)
    }

    /// `tr` 及其祖先链；多 trait 交集按成员并集兜底计算。
    fn dyn_ancestors_of(&self, tr: &str) -> Vec<String> {
        if let Some(v) = self.trait_ancestors.get(tr) {
            return v.clone();
        }
        let Some(ms) = self.dyn_members_of(tr) else {
            return Vec::new();
        };
        let mut union = Vec::new();
        for m in ms {
            if !union.contains(&m) {
                union.push(m.clone());
            }
            if let Some(anc) = self.trait_ancestors.get(&m) {
                for a in anc {
                    if !union.contains(a) {
                        union.push(a.clone());
                    }
                }
            }
        }
        union
    }

    /// 多 trait object 的成员规范化：去重、排序、去掉被其他成员蕴含的冗余成员。
    fn canonical_dyn_members(&self, keys: Vec<String>) -> Vec<String> {
        let mut uniq = keys;
        uniq.sort();
        uniq.dedup();
        if uniq.len() <= 1 {
            return uniq;
        }
        let mut out: Vec<String> = Vec::new();
        for m in &uniq {
            if uniq.iter().any(|n| n != m && self.trait_implies(n, m)) {
                continue;
            }
            out.push(m.clone());
        }
        if out.is_empty() { uniq } else { out }
    }

    /// 登记多 trait 交集身份及其祖先集合；关联类型重名报 `LX0264`。
    fn ensure_dyn_join(&mut self, members: Vec<String>, span: Span) -> String {
        let key = members.join(" + ");
        if self.dyn_join_members.contains_key(&key) {
            return key;
        }
        // 关联类型名不能在两个不同成员（及其祖先链）之间重名
        let mut seen: HashMap<String, String> = HashMap::new();
        let mut reported: HashSet<(String, String, String)> = HashSet::new();
        for m in &members {
            for (aname, decl_tr) in self.dyn_assoc_info(m) {
                if let Some(prev) = seen.get(&aname) {
                    if prev != &decl_tr {
                        let mut pair = [prev.clone(), decl_tr.clone()];
                        pair.sort();
                        let sig = (aname.clone(), pair[0].clone(), pair[1].clone());
                        if reported.insert(sig) {
                            self.err_at(
                                "LX0264",
                                format!(
                                    "多 trait object 的关联类型 `{aname}` 在 trait `{}` 与 `{}` 中重名，无法绑定",
                                    pair[0], pair[1]
                                ),
                                span,
                            );
                        }
                    }
                } else {
                    seen.insert(aname, decl_tr);
                }
            }
        }
        let mut union: Vec<String> = Vec::new();
        for m in &members {
            if !union.contains(m) {
                union.push(m.clone());
            }
            if let Some(anc) = self.trait_ancestors.get(m).cloned() {
                for a in anc {
                    if !union.contains(&a) {
                        union.push(a);
                    }
                }
            }
        }
        self.dyn_join_members.insert(key.clone(), members.clone());
        self.trait_ancestors.insert(key.clone(), union);
        self.trait_supers.insert(key.clone(), members);
        key
    }

    fn class(&self, t: &Ty) -> Class {
        match t {
            Ty::Projection { .. } => Class::Move,
            Ty::Unit | Ty::Never | Ty::Bool | Ty::Char => Class::Copy,
            Ty::Int(_) | Ty::Float(_) => Class::Copy,
            Ty::Str => Class::Share,
            Ty::Ref { mutable, .. } => {
                if *mutable {
                    Class::Unique
                } else {
                    Class::Copy
                }
            }
            Ty::Array(e, _) => match self.class(e) {
                Class::Copy | Class::Share => Class::Copy,
                _ => Class::Move,
            },
            Ty::Slice(_) => Class::Share,
            // Ptr 不 Copy：两个副本谁负责释放无法推断（P8）；语义上是 Move
            Ty::Ptr(_) => Class::Move,
            Ty::Tuple(items) => {
                if items.iter().all(|t| self.class(t).is_copy()) {
                    Class::Copy
                } else {
                    Class::Move
                }
            }
            Ty::Fn { is_mut, .. } => {
                if *is_mut {
                    Class::Unique
                } else {
                    Class::Copy
                }
            }
            Ty::Named { name, args } => {
                if name == "Vec" {
                    return Class::Unique;
                }
                // `RawBuf<T>` 是唯一所有者的线性类型：不可 Copy，读后即 move
                if name == "RawBuf" {
                    return Class::Unique;
                }
                // 迭代器句柄只是 {状态指针, next 函数指针}，复制句柄等于共享游标
                if name == "Iter" {
                    return Class::Copy;
                }
                if name == "Map" || name == "Set" || name == "MapEntry" {
                    return Class::Unique;
                }
                if name == "str" {
                    return Class::Share;
                }
                // 阶段 6：保活回调句柄是线性的 Move 值，只应由 `ffi_cb_release` 消费一次
                if name == "FfiCallback" {
                    return Class::Move;
                }
                if let Some(s) = self.structs.get(name) {
                    if s.is_copy {
                        return Class::Copy;
                    }
                }
                if let Some(e) = self.enums.get(name) {
                    if e.is_copy {
                        return Class::Copy;
                    }
                }
                let _ = args;
                Class::Move
            }
            // 匿名 Future 是一次性值（await 消费），复制没有意义
            Ty::Future(_) => Class::Move,
            Ty::Dyn { .. } => Class::Move,
            Ty::Param(_) => Class::Move,
            Ty::Error => Class::Copy,
        }
    }

    /// `tr` 及其父 trait 的关联类型声明：`(关联类型名, 声明它的 trait)`，自身优先。
    fn dyn_assoc_info(&self, tr: &str) -> Vec<(String, String)> {
        let mut chain = vec![tr.to_string()];
        for a in self.dyn_ancestors_of(tr) {
            if !chain.contains(&a) {
                chain.push(a);
            }
        }
        let mut out: Vec<(String, String)> = Vec::new();
        for t in chain {
            if let Some(names) = self.trait_assocs.get(&t) {
                for n in names {
                    if !out.iter().any(|(x, _)| x == n) {
                        out.push((n.clone(), t.clone()));
                    }
                }
            }
        }
        out
    }

    /// 解析 `&dyn Trait<Assoc = Ty, ...>` 的绑定：校验未知/重复/缺失，补齐默认绑定，
    /// 按关联类型名排序返回。
    fn dyn_resolve_bindings(
        &mut self,
        tr: &str,
        provided: Vec<(String, Ty)>,
        generics: &[String],
        span: Span,
    ) -> Vec<(String, Ty)> {
        let shown = self.dyn_display(tr);
        let infos = self.dyn_assoc_info(tr);
        let mut map: HashMap<String, Ty> = HashMap::new();
        for (name, ty) in provided {
            if !infos.iter().any(|(n, _)| n == &name) {
                self.err_at(
                    "LX0254",
                    format!("`dyn {shown}` 绑定的关联类型 `{name}` 不存在"),
                    span,
                );
                continue;
            }
            if map.contains_key(&name) {
                self.err_at(
                    "LX0264",
                    format!("`dyn {shown}` 重复绑定了关联类型 `{name}`"),
                    span,
                );
                continue;
            }
            map.insert(name, ty);
        }
        for (name, decl_tr) in &infos {
            if map.contains_key(name) {
                continue;
            }
            let default = self
                .trait_assoc_defaults
                .get(decl_tr)
                .and_then(|m| m.get(name))
                .cloned();
            match default {
                Some(dt) => {
                    let ty = self.lower_ty_at(&dt, generics, span, 0);
                    map.insert(name.clone(), ty);
                }
                None => {
                    self.err_at(
                        "LX0253",
                        format!(
                            "`dyn {shown}` 缺少关联类型绑定 `{name}`：需要写 `dyn {shown}<{name} = …>`"
                        ),
                        span,
                    );
                }
            }
        }
        let mut out: Vec<(String, Ty)> = map.into_iter().collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn dyn_bindings_subset(a: &[(String, Ty)], b: &[(String, Ty)]) -> bool {
        b.iter().all(|(n, _)| a.iter().any(|(an, _)| an == n))
    }

    fn dyn_bindings_compatible(&self, got: &[(String, Ty)], want: &[(String, Ty)]) -> bool {
        if !Self::dyn_bindings_subset(got, want) {
            return false;
        }
        want.iter().all(|(n, wt)| {
            got.iter()
                .find(|(gn, _)| gn == n)
                .is_some_and(|(_, gt)| self.compatible(gt, wt))
        })
    }

    /// 具体类型 `ty` 在 `tr` 的 impl 里把关联类型 `assoc` 绑成了什么（解析不了返回 None）。
    fn dyn_impl_assoc_resolved(&self, ty: &Ty, decl_tr: &str, assoc: &str) -> Option<Ty> {
        let proj = Ty::Projection {
            param: Box::new(ty.clone()),
            trait_name: decl_tr.to_string(),
            assoc: assoc.to_string(),
        };
        let resolved = self.resolve_projections(proj);
        if matches!(resolved, Ty::Projection { .. }) {
            None
        } else {
            Some(resolved)
        }
    }

    /// 引用内层类型能否强转成 `dyn Trait<bindings>`（不检查外层的 `&`/`&mut` 可变性）。
    fn dyn_inner_compatible(&self, got: &Ty, tr: &str, want_bindings: &[(String, Ty)]) -> bool {
        // 泛型函数形参里的 `dyn Trait<T>`（实参未定）在实参预检阶段只要求
        // 实际类型实现了该 trait 的某个实例；具体实参在泛型调用推断后复核。
        if let Some(targs) = self.trait_inst_args.get(tr) {
            if targs.iter().any(|t| t.has_param()) {
                let base = tr.split('<').next().unwrap_or(tr);
                match got {
                    Ty::Named { name, .. } => {
                        if self
                            .trait_impl_refs
                            .get(name)
                            .is_some_and(|refs| refs.iter().any(|(b, _)| b == base))
                        {
                            return true;
                        }
                    }
                    Ty::Dyn {
                        trait_name: gtr, ..
                    } => {
                        let gbase = self
                            .trait_base_of
                            .get(gtr)
                            .map(|s| s.as_str())
                            .unwrap_or_else(|| gtr.split('<').next().unwrap_or(gtr));
                        if gbase == base {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(members) = self.dyn_members_of(tr) {
            for m in &members {
                let infos = self.dyn_assoc_info(m);
                let m_bind: Vec<(String, Ty)> = want_bindings
                    .iter()
                    .filter(|(n, _)| infos.iter().any(|(an, _)| an == n))
                    .cloned()
                    .collect();
                if !self.dyn_inner_compatible(got, m, &m_bind) {
                    return false;
                }
            }
            return true;
        }
        match got {
            Ty::Error => true,
            Ty::Dyn {
                trait_name,
                bindings,
                ..
            } => {
                if !self.dyn_trait_satisfies(trait_name, tr) {
                    return false;
                }
                if trait_name == tr {
                    bindings.len() == want_bindings.len()
                        && self.dyn_bindings_compatible(bindings, want_bindings)
                        && self.dyn_bindings_compatible(want_bindings, bindings)
                } else {
                    self.dyn_bindings_compatible(bindings, want_bindings)
                }
            }
            // `&Box<T>` / `&mut Box<T>` 借用后按 `T` 参与 trait object 分派
            Ty::Named { name, args } if name == "Box" && args.len() == 1 => {
                self.dyn_inner_compatible(&args[0], tr, want_bindings)
            }
            other => {
                if !want_bindings.is_empty() {
                    let infos = self.dyn_assoc_info(tr);
                    for (name, wt) in want_bindings {
                        let Some((_, decl_tr)) = infos.iter().find(|(n, _)| n == name) else {
                            return false;
                        };
                        let Some(gt) = self.dyn_impl_assoc_resolved(other, decl_tr, name) else {
                            return false;
                        };
                        if !(self.compatible(&gt, wt) && self.compatible(wt, &gt)) {
                            return false;
                        }
                    }
                }
                self.satisfies(other, tr)
            }
        }
    }

    fn compatible(&self, a: &Ty, b: &Ty) -> bool {
        let (a, b) = (a, b);
        if a.is_error() || b.is_error() {
            return true;
        }
        match (a, b) {
            (_, Ty::Never) => true,
            (Ty::Never, _) => true,
            // 源码里写出来的 `()` 解析成空元组（Tuple(empty)），块值/表达式
            // 推断出的是 Ty::Unit——两者是同一个类型，都渲染成 `()`。只豁免
            // (Unit, Unit) 会让「期望 ()，实际 ()」这种自相矛盾的诊断冒出来
            // （`let u = f()` 后 `g(u)`、`fn f(): () { }` 都撞过）。
            (Ty::Unit, Ty::Tuple(t)) | (Ty::Tuple(t), Ty::Unit) if t.is_empty() => true,
            (Ty::Unit, Ty::Unit) => true,
            (Ty::Bool, Ty::Bool) | (Ty::Char, Ty::Char) | (Ty::Str, Ty::Str) => true,
            (Ty::Int(x), Ty::Int(y)) => x == y,
            (Ty::Float(x), Ty::Float(y)) => x == y,
            (Ty::Named { name: n1, args: a1 }, Ty::Named { name: n2, args: a2 }) => {
                n1 == n2
                    && a1.len() == a2.len()
                    && a1.iter().zip(a2).all(|(x, y)| self.compatible(x, y))
            }
            (
                Ty::Ref {
                    mutable: m1,
                    inner: i1,
                },
                Ty::Ref {
                    mutable: m2,
                    inner: i2,
                },
            ) => {
                // &mut T 可协变为 &T
                if let Ty::Dyn {
                    trait_name,
                    bindings,
                    ..
                } = i2.as_ref()
                {
                    // `&T` / `&mut T` → `&dyn Trait` / `&mut dyn Trait`；
                    // `&dyn Child` → `&dyn Parent`（父 trait 向上强转，父映射到其关联类型绑定）
                    (*m1 || !*m2) && self.dyn_inner_compatible(i1, trait_name, bindings)
                } else {
                    (*m1 || !*m2) && self.compatible(i1, i2)
                }
            }
            (
                Ty::Dyn {
                    trait_name: t1,
                    bindings: b1,
                    ..
                },
                Ty::Dyn {
                    trait_name: t2,
                    bindings: b2,
                    ..
                },
            ) => {
                self.dyn_trait_satisfies(t1, t2)
                    && self.dyn_bindings_compatible(b1, b2)
                    && (t1 != t2 || self.dyn_bindings_compatible(b2, b1))
            }
            // 拥有式 trait object 装箱：`Box<T>` → `dyn Trait`（复用盒指针）
            (
                Ty::Named { name, args },
                Ty::Dyn {
                    trait_name,
                    bindings,
                    ..
                },
            ) if name == "Box" && args.len() == 1 => {
                self.dyn_inner_compatible(&args[0], trait_name, bindings)
            }
            // 具体值 `T` → 拥有式 `dyn Trait`（隐式装箱；引用不自动装箱）
            (
                got,
                Ty::Dyn {
                    trait_name,
                    bindings,
                    ..
                },
            ) if !matches!(got, Ty::Ref { .. } | Ty::Dyn { .. } | Ty::Error) => {
                self.dyn_inner_compatible(got, trait_name, bindings)
            }
            // Ptr 的 T 只是标记；允许 `Ptr<()>` ↔ `Ptr<T>` 互传（类型擦除/还原场景）
            (Ty::Ptr(i1), Ty::Ptr(i2)) => {
                matches!(**i1, Ty::Unit) || matches!(**i2, Ty::Unit) || self.compatible(i1, i2)
            }
            (Ty::Array(e1, n1), Ty::Array(e2, n2)) => n1 == n2 && self.compatible(e1, e2),
            (Ty::Slice(e1), Ty::Slice(e2)) => self.compatible(e1, e2),
            (Ty::Tuple(t1), Ty::Tuple(t2)) => {
                t1.len() == t2.len() && t1.iter().zip(t2).all(|(x, y)| self.compatible(x, y))
            }
            (
                Ty::Fn {
                    is_mut: m1,
                    params: p1,
                    ret: r1,
                },
                Ty::Fn {
                    is_mut: m2,
                    params: p2,
                    ret: r2,
                },
            ) => {
                // `fn` 可协变为 `fn mut`：不修改捕获环境的闭包当然能顶替
                // 「可能修改捕获环境」的位置，调用方只是拿到一个更弱的承诺。
                // 反向不成立——`fn mut` 有独占要求，复制/共享它会把同一份
                // 捕获环境变成两个可变别名。
                (!*m1 || *m2)
                    && p1.len() == p2.len()
                    && p1.iter().zip(p2).all(|(x, y)| self.compatible(x, y))
                    && self.compatible(r1, r2)
            }
            (Ty::Future(f1), Ty::Future(f2)) => self.compatible(f1, f2),
            (
                Ty::Projection {
                    param: p1,
                    trait_name: t1,
                    assoc: a1,
                },
                Ty::Projection {
                    param: p2,
                    trait_name: t2,
                    assoc: a2,
                },
            ) => t1 == t2 && a1 == a2 && self.compatible(p1, p2),
            (Ty::Param(_), _) | (_, Ty::Param(_)) => true,
            _ => false,
        }
    }

    fn eq_or_report(&mut self, got: &Ty, want: &Ty, what: &str) {
        if !self.compatible(got, want) {
            self.future_mismatch(got, want, what);
        }
    }

    /// `()` 作实参：C 后端表达不了 void 参数（`static void f(void a0)` 编不过），
    /// 而 `()` 值本身是有用的（能绑 `let u = f()`、能标注 `let v: () = u`）。
    /// 边界一句话：unit 能绑不能传——实参位置直接给明确诊断，不生成非法 C。
    fn unit_arg_error(&mut self, got: &Ty, want: &Ty, arg: Option<&Expr>) {
        let unit_like = |t: &Ty| matches!(t, Ty::Unit) || matches!(t, Ty::Tuple(v) if v.is_empty());
        if unit_like(got) && unit_like(want) {
            self.diags.push(Diag::new(
                "LX0211",
                "unit 值不能作函数实参（unit 能绑不能传：写 `let u = …` 或返回值用 `()`）",
                arg.map(|e| e.span).unwrap_or(self.cur_span),
            ));
        }
    }

    fn expect(&mut self, got: &Ty, want: &Ty, what: &str) {
        if !self.compatible(got, want) {
            self.future_mismatch(got, want, what);
        }
    }

    /// §16.3 E0403：把 Future 当普通值使用（少写 `.await`）时给专门的诊断，
    /// 而不是泛泛的类型不匹配；其余情况照旧报 LX0211。
    /// §16.3 L0401（warning）：`.await` 不在链尾
    fn lint_await_not_tail(&mut self, base: &Expr) {
        if matches!(base.kind, ExprKind::Await { .. }) {
            self.err(
                "L0401",
                "`.await` 不在链尾（§16.3）：多个挂起点压进一个表达式会降低错误定位精度，建议把结果绑定到局部变量",
            );
        }
    }

    /// §16.3 L0401（warning）条件二：以表达式为根的嵌套调用深度超过三层内
    /// 出现 `.await`（如 `encode(wrap(normalize(load().await)))`）。
    /// `depth` = 从表达式根到当前节点的调用层数。
    fn lint_deep_await(&mut self, e: &Expr, depth: usize) {
        // 左结合二元链的 AST 很深，Binary 节点用显式工作栈遍历，避免 1MB
        // 工作线程栈在 lint 阶段递归溢出。
        let mut stack: Vec<(&Expr, usize)> = vec![(e, depth)];
        while let Some((cur, d)) = stack.pop() {
            if let ExprKind::Binary { lhs, rhs, .. } = &cur.kind {
                stack.push((rhs, d));
                stack.push((lhs, d));
            } else {
                self.lint_deep_await_node(cur, d);
            }
        }
    }

    fn lint_deep_await_node(&mut self, e: &Expr, depth: usize) {
        match &e.kind {
            ExprKind::Call { callee, args, .. } => {
                self.lint_deep_await(callee, depth);
                for a in args {
                    self.lint_deep_await(a, depth + 1);
                }
            }
            ExprKind::Await { base } => {
                if depth >= 3 {
                    self.err(
                        "L0401",
                        "嵌套调用深度超过三层的表达式内出现 `.await`（§16.3）：建议把 await 结果绑定到局部变量再传入",
                    );
                }
                self.lint_deep_await(base, depth);
            }
            ExprKind::Field { base, .. } => self.lint_deep_await(base, depth),
            ExprKind::Index { base, index } => {
                self.lint_deep_await(base, depth);
                self.lint_deep_await(index, depth);
            }
            ExprKind::Try(inner) => self.lint_deep_await(inner, depth),
            ExprKind::Unary { expr, .. } => self.lint_deep_await(expr, depth),
            // Binary 由 lint_deep_await 的显式工作栈处理
            ExprKind::Binary { .. } => {}
            ExprKind::Group(inner) | ExprKind::Cast { expr: inner, .. } => {
                self.lint_deep_await(inner, depth)
            }
            ExprKind::Array(items) | ExprKind::Tuple(items) => {
                for i in items {
                    self.lint_deep_await(i, depth);
                }
            }
            ExprKind::StructLit { fields, rest, .. } => {
                for f in fields {
                    if let Some(v) = &f.value {
                        self.lint_deep_await(v, depth);
                    }
                }
                if let Some(r) = rest {
                    self.lint_deep_await(r, depth);
                }
            }
            _ => {}
        }
    }

    /// §16.3 L0401（warning）条件二：以表达式为根的嵌套调用深度超过三层内
    /// 出现 `.await`。从 await 节点向根回溯不可行（无父指针），改为在前缀
    /// 记账：Call 臂把当前深度压栈，Await 臂读栈顶。
    fn future_mismatch(&mut self, got: &Ty, want: &Ty, what: &str) {
        if let Ty::Future(inner) = got {
            self.err(
                "E0403",
                format!(
                    "{what}：此处得到 `Future<Output = {}>`，是否缺少 `.await`？（§16.3：不做隐式自动 await）",
                    inner.render()
                ),
            );
            return;
        }
        let nested_hint = match want {
            Ty::Named { name, args }
                if name == "Option"
                    && args.len() == 1
                    && !matches!(got, Ty::Named { name: g, .. } if g == "Option") =>
            {
                match &args[0] {
                    Ty::Named { name, args }
                        if name == "Option"
                            && args.len() == 1
                            && self.compatible(got, &args[0]) =>
                    {
                        "；嵌套可选只提升一层，需要显式写 `Some(...)`（如 `Some(5)` 或 `Some(Some(5))`）"
                    }
                    _ => "",
                }
            }
            _ => "",
        };
        self.err(
            "LX0211",
            format!(
                "{what}：期望 {}，实际 {}{nested_hint}",
                want.render(),
                got.render()
            ),
        );
    }

    // ---- 语句与块 ------------------------------------------------------

    /// M7（§17.8.4）：控制流块体入口——块里的语句不再算顶层语句位置。
    /// 函数体 / 闭包体直接用 block()（不增计数），所以闭包体顶层的
    /// `let x = ....await` 仍能切挂起点。
    fn block_nested(&mut self, b: &Block, expected: Option<&Ty>) -> Ty {
        self.nest_depth += 1;
        let t = self.block(b, expected);
        self.nest_depth -= 1;
        t
    }

    fn block(&mut self, b: &Block, expected: Option<&Ty>) -> Ty {
        self.scope_locals.push(self.locals.len());
        self.scopes.push(HashMap::new());
        let try_before = self.try_count;
        let mut value = Ty::Unit;
        let mut no_ft = false;
        let mut exits_fn = false;
        let n = b.stmts.len();
        for (i, st) in b.stmts.iter().enumerate() {
            let saved = self.cur_span;
            self.cur_span = st.span;
            self.point += 1;
            self.fn_end = self.fn_end.max(self.point);
            let stmt_start = self.point;
            self.pending_borrows.clear();
            self.pending_captures.clear();
            self.last_block_no_ft = false;
            self.last_block_exits_fn = false;
            // M7：默认不允许顶层 await；仅 let 初始化 / 表达式语句的树根是
            // 挂起允许位置（M7 状态机按语句级 await 点切分）
            self.await_stmt_site = false;
            value = match &st.kind {
                StmtKind::Let {
                    pat,
                    ty,
                    init,
                    is_mut,
                } => {
                    if matches!(init.kind, ExprKind::Await { .. }) {
                        self.await_stmt_site = true;
                    }
                    self.let_stmt(pat, ty.as_ref(), init, *is_mut);
                    Ty::Unit
                }
                StmtKind::Defer(e) => {
                    let is_call = matches!(e.kind, ExprKind::Call { .. });
                    if !is_call {
                        self.err("LX0210", "`defer` 的参数必须是调用表达式");
                    }
                    // §6.5：求值期间把实参的 move 当作「捕获」，不触发 E0310
                    self.in_defer += 1;
                    let t = self.expr(e, None);
                    self.in_defer -= 1;
                    // §6.5：`defer conn.close()` 是标准形式，脱糖为
                    // `if let Err(e) = conn.close() { record_cleanup_error(e) }`，
                    // 因此返回 `Result` 的调用是允许的（错误进清理报告，不外抛）
                    let acceptable = matches!(t, Ty::Unit | Ty::Never | Ty::Error)
                        || matches!(&t, Ty::Named { name, .. } if name == "Result");
                    if is_call && !acceptable {
                        self.err(
                            "LX0211",
                            format!(
                                "`defer` 的调用必须返回 `()` 或 `Result<(), E>`（§6.5），实际是 {}",
                                t.render()
                            ),
                        );
                    }
                    self.mark_defer_captures(e, st.span);
                    Ty::Unit
                }
                StmtKind::ErrDefer(e) => {
                    // 设计稿 §5：与 `defer` 同形同约束，区别只在触发路径
                    let is_call = matches!(e.kind, ExprKind::Call { .. });
                    if !is_call {
                        self.err("LX0210", "`errdefer` 的参数必须是调用表达式");
                    }
                    self.in_defer += 1;
                    let t = self.expr(e, None);
                    self.in_defer -= 1;
                    let acceptable = matches!(t, Ty::Unit | Ty::Never | Ty::Error)
                        || matches!(&t, Ty::Named { name, .. } if name == "Result");
                    if is_call && !acceptable {
                        self.err(
                            "LX0211",
                            format!(
                                "`errdefer` 的调用必须返回 `()` 或 `Result<(), E>`，实际是 {}",
                                t.render()
                            ),
                        );
                    }
                    self.mark_defer_captures(e, st.span);
                    Ty::Unit
                }
                StmtKind::Assign { place, op, value } => {
                    self.assign(place, *op, value);
                    Ty::Unit
                }
                StmtKind::Return(e) => {
                    self.return_stmt(e.as_ref());
                    Ty::Never
                }
                StmtKind::Break(val) => {
                    let in_any = self.in_loop || !self.break_stack.is_empty();
                    if !in_any {
                        self.err("LX0240", "`break` 不在循环内");
                        if let Some(v) = val {
                            let _ = self.expr(v, None);
                        }
                    } else if let Some(v) = val {
                        let is_value = self.break_stack.last().is_some_and(|b| b.is_value);
                        if !is_value {
                            self.err("LX0240", "带值的 `break` 只能用在 `loop` 表达式里");
                            let _ = self.expr(v, None);
                        } else {
                            let want = self.break_stack.last().unwrap().ty.clone();
                            let vt = self.expr(v, want.as_ref());
                            let prev = {
                                let top = self.break_stack.last_mut().unwrap();
                                match &top.ty {
                                    Some(t) => Some(t.clone()),
                                    None => {
                                        top.ty = Some(vt.clone());
                                        None
                                    }
                                }
                            };
                            if let Some(t) = prev {
                                self.eq_or_report(&vt, &t, "`loop` 的多个 `break` 值类型不一致");
                            }
                        }
                    }
                    self.note_loop_exit();
                    Ty::Never
                }
                StmtKind::Continue => {
                    if !self.in_loop {
                        self.err("LX0240", "`continue` 不在循环内");
                    }
                    self.note_loop_exit();
                    Ty::Never
                }
                StmtKind::While { cond, body } => {
                    let c = self.expr(cond, Some(&Ty::Bool));
                    self.expect(&c, &Ty::Bool, "`while` 条件必须是 bool");
                    let saved_loop = std::mem::replace(&mut self.in_loop, true);
                    self.break_stack.push(BreakTarget {
                        is_value: false,
                        ty: None,
                    });
                    let snap = self.snapshot_moved();
                    self.loop_exit.push(Vec::new());
                    let _ = self.block_nested(body, None);
                    // 循环体只丢「所有路径都退出函数」的记账：那条路径回不到循环之后；
                    // `break` / `continue` 会回到循环外/循环头，它们的记账要保留
                    let body_exits = self.last_block_exits_fn;
                    let body_state = self.snapshot_moved();
                    let exits_acc = self.loop_exit.pop().unwrap_or_default();
                    self.restore_moved(&snap);
                    self.merge_loop_moved(&snap, body_exits, body_state, exits_acc);
                    self.break_stack.pop();
                    self.in_loop = saved_loop;
                    // 循环可能一次都不跑、也可能 break 出来，按「会落回」保守处理
                    self.last_block_no_ft = false;
                    self.last_block_exits_fn = false;
                    Ty::Unit
                }
                StmtKind::Loop(body) => {
                    let saved_loop = std::mem::replace(&mut self.in_loop, true);
                    self.break_stack.push(BreakTarget {
                        is_value: false,
                        ty: None,
                    });
                    let snap = self.snapshot_moved();
                    self.loop_exit.push(Vec::new());
                    let _ = self.block_nested(body, None);
                    let body_exits = self.last_block_exits_fn;
                    let body_state = self.snapshot_moved();
                    let exits_acc = self.loop_exit.pop().unwrap_or_default();
                    self.restore_moved(&snap);
                    self.merge_loop_moved(&snap, body_exits, body_state, exits_acc);
                    self.break_stack.pop();
                    self.in_loop = saved_loop;
                    self.last_block_no_ft = false;
                    self.last_block_exits_fn = false;
                    Ty::Never
                }
                StmtKind::For {
                    pat,
                    index_pat,
                    iter,
                    body,
                } => {
                    self.for_stmt(pat, index_pat, iter, body);
                    Ty::Unit
                }
                StmtKind::Expr { expr, semi } => {
                    if matches!(expr.kind, ExprKind::Await { .. }) {
                        self.await_stmt_site = true;
                    }
                    // §16.6：语句位置的 `task_group { .. }` 展平进外层状态机，
                    // 组体顶层语句与函数体顶层同级（codegen 同一判据）
                    self.group_stmt_root = matches!(expr.kind, ExprKind::TaskGroup { .. });
                    self.lint_deep_await(expr, 0);
                    let want = if i + 1 == n && !*semi { expected } else { None };
                    let ty = self.expr(expr, want);
                    self.group_stmt_root = false;
                    // 错误路径设计稿 §7.1 第 1 条：语句位置裸丢弃 `Result`/`Option`
                    // 给 `W0121`。块尾不带分号的表达式是块值，不算丢弃。
                    if !(i + 1 == n && !*semi) {
                        self.warn_dropped_result(expr, &ty, st.span);
                    }
                    // §16.6 E0411：句柄不得丢弃——裸 `spawn` 语句没有 await/cancel 点
                    if matches!(expr.kind, ExprKind::Spawn { .. }) {
                        self.err(
                            "E0411",
                            "`spawn` 的句柄必须在 `task_group` 块内被 `await` 或显式 `cancel()`，不得丢弃（§16.6）",
                        );
                    }
                    if i + 1 == n && !*semi { ty } else { Ty::Unit }
                }
            };
            // 语句类型是 `Never` 说明它不落回（`return` / `break` / `continue` /
            // 两分支都不落回的 `if` / 全臂不落回的 `match`），块内的后续语句到不了。
            // `loop` 除外：带 `break` 的 `loop` 类型也是 `Never`，但它会落回循环外，
            // 这里按「可能落回」保守处理，免得把真该报的 move 漏掉。
            if matches!(value, Ty::Never) && !matches!(st.kind, StmtKind::Loop(_)) {
                no_ft = true;
            }
            // `return` 是唯一「退出函数」的语句；`break` / `continue` 只到块外
            if matches!(st.kind, StmtKind::Return(_)) {
                exits_fn = true;
            }
            // 语句是块/if/match 时，它们的收尾属性在语句末尾写在这两个字段上
            if self.last_block_no_ft {
                no_ft = true;
            }
            if self.last_block_exits_fn {
                exits_fn = true;
            }
            self.cur_span = saved;
            // 本语句创建的借用至少活到语句末尾。限定 `b.scope` 与当前深度一致：
            // 块/循环/if 作为一条语句时，内层语句已经按各自语句末尾定过区间，
            // 外层再拉伸会把整块当作一条语句，让块内前后两次 `&mut` 方法调用互撞。
            let stmt_end = self.point;
            let here = self.scopes.len();
            for b in &mut self.borrows {
                if b.start >= stmt_start && b.scope == here && b.min_end < stmt_end {
                    b.min_end = stmt_end;
                }
            }
        }
        // §6.7：块内声明的 `MustClose` 值在离开块前应收尾
        self.check_unclosed();
        // 错误路径设计稿 §5.2：`errdefer` 只在本块有错误退出路径时才有触发机会。
        // 口径按设计稿：返回类型不是 Result/Option 且块内没有 `?` 时报 W0122
        //（panic 展开仍会触发，但那是兜底不是常规路径，所以这里仍提示）。
        let ret_is_result_or_option = matches!(
            &self.ret_ty,
            Ty::Named { name, .. } if name == "Result" || name == "Option"
        );
        if !ret_is_result_or_option && self.try_count == try_before {
            for st in &b.stmts {
                if matches!(st.kind, StmtKind::ErrDefer(_)) {
                    self.diags.push(Diag::new(
                        "W0122",
                        "`errdefer` 在本作用域没有错误退出路径（返回类型不是 Result 或可选值 `T?` 且块内没有 `?`，panic 展开仍会触发）",
                        st.span,
                    ));
                }
            }
        }
        self.scope_locals.pop();
        self.scopes.pop();
        self.last_block_no_ft = no_ft;
        self.last_block_exits_fn = exits_fn;
        value
    }

    /// 分支合并用的 move 记账快照：每个局部量当前「已移出」的路径列表。
    /// 只在 `if` / `match` 的分支边界上用，规模是「局部量个数 × 已移出条数」，
    /// 通常几乎为空，代价可以忽略。
    fn snapshot_moved(&self) -> Vec<Vec<Vec<String>>> {
        self.locals.iter().map(|l| l.moved.clone()).collect()
    }

    fn restore_moved(&mut self, snap: &[Vec<Vec<String>>]) {
        for (i, m) in snap.iter().enumerate() {
            if let Some(l) = self.locals.get_mut(i) {
                l.moved = m.clone();
            }
        }
    }

    /// 汇合点的 move 记账 = 快照 ∪ 各「会落回」的分支状态。
    /// 取并集而不是交集：一条分支移走了就算「可能已移出」，后面再用仍然报
    /// `LX0201`（与 Rust 的口径一致）；而发散（`return` 等）的分支到不了这里，
    /// 不参与合并——这正是 `if k > 0 { return out }` 之后还能用 `out` 的原因。
    /// `break` / `continue` 离体那一刻，把当前「已移出」记账并进最内层的循环累加器。
    fn note_loop_exit(&mut self) {
        let n = self.locals.len();
        if let Some(acc) = self.loop_exit.last_mut() {
            acc.resize_with(n.max(acc.len()), Vec::new);
            for (i, l) in self.locals.iter().enumerate() {
                for p in &l.moved {
                    if !acc[i].contains(p) {
                        acc[i].push(p.clone());
                    }
                }
            }
        }
    }

    /// 循环语句收尾的记账合并：快照 ∪（若体可能落回）体末状态 ∪（若有）break/continue 离体状态。
    fn merge_loop_moved(
        &mut self,
        base: &[Vec<Vec<String>>],
        body_exits: bool,
        body_state: Vec<Vec<Vec<String>>>,
        exits_acc: Vec<Vec<Vec<String>>>,
    ) {
        let mut branches: Vec<Vec<Vec<Vec<String>>>> = Vec::new();
        if !body_exits {
            branches.push(body_state);
        }
        if !exits_acc.is_empty() && exits_acc.iter().any(|l| !l.is_empty()) {
            branches.push(exits_acc);
        }
        self.merge_moved(base, &branches);
    }

    fn merge_moved(&mut self, base: &[Vec<Vec<String>>], branches: &[Vec<Vec<Vec<String>>>]) {
        for i in 0..self.locals.len() {
            let mut acc: Vec<Vec<String>> = base.get(i).cloned().unwrap_or_default();
            for b in branches {
                if let Some(list) = b.get(i) {
                    for p in list {
                        if !acc.contains(p) {
                            acc.push(p.clone());
                        }
                    }
                }
            }
            self.locals[i].moved = acc;
        }
    }

    fn let_stmt(&mut self, pat: &Pat, ty: Option<&Type>, init: &Expr, is_mut: bool) {
        let let_span = self.cur_span;
        self.lint_deep_await(init, 0);
        // §16.6 E0411：句柄赋给 `_` = 丢弃
        if matches!(pat, Pat::Wild) && matches!(init.kind, ExprKind::Spawn { .. }) {
            self.err(
                "E0411",
                "`spawn` 的句柄必须在 `task_group` 块内被 `await` 或显式 `cancel()`，不得丢弃（§16.6）",
            );
        }
        let gens = self.cur_generics.clone();
        let want = ty.map(|t| self.lower_ty(t, &gens, self.cur_span));
        let got = self.expr(init, want.as_ref());
        let bind_ty = match want {
            Some(w) => {
                self.cur_span = init.span;
                self.eq_or_report(&got, &w, "变量初值类型与标注不符");
                w
            }
            None => got,
        };
        let before = self.locals.len();
        self.bind_pat(pat, &bind_ty, is_mut, false);

        // 只有一个简单绑定时，把借用/闭包环境挂到新变量上
        let new_local = if self.locals.len() == before + 1 && matches!(pat, Pat::Binding(..)) {
            Some(before)
        } else {
            None
        };
        let Some(new_local) = new_local else {
            self.pending_borrows.clear();
            self.pending_captures.clear();
            return;
        };

        // 泛型函数作值：`let f = ident`。这里先记下候选局部；调用点
        // `f(6)` 再从实参反推 `T = i32`，回填 `let` 的类型标注供 codegen 单态化。
        if ty.is_none()
            && let ExprKind::Path(p) = &init.kind
            && p.len() == 1
            && let Some(info) = self.unshadowed_fn(&p[0])
            && !info.generics.is_empty()
        {
            self.fn_value_generics
                .insert(new_local, (info.generics.clone(), let_span));
        }

        let is_direct_ref = direct_ref(init) || ret_borrow_kind(&bind_ty).is_some();
        // 迭代器句柄也是借用的载体：`let it = v.iter()` 之后写 v 应当冲突，
        // 而 `let n = v.iter().count()` 的迭代器止于本语句，不登记借用。
        let binds_iter = matches!(&bind_ty, Ty::Named { name, args }
            if name == "Iter" && args.len() == 1);
        if is_direct_ref || binds_iter {
            let pending = std::mem::take(&mut self.pending_borrows);
            for id in pending {
                self.borrows[id].carriers.push(new_local);
                if self.borrows[id].end < self.point {
                    self.borrows[id].end = self.point;
                }
                // 方法返回的引用一绑成具名变量就按逃逸处理：它的最后一次使用
                // 可能藏在 `match` 解构或解引用转手之后，NLL 追不全
                if self.borrows[id].escape_on_bind {
                    self.borrows[id].escaped = true;
                }
                self.carriers.entry(new_local).or_default().push(id);
            }
        } else if let Some((src, _)) = self.place_path(init)
            // `let pre = *r` 是解引用拷贝：拿到的是所有权值，不是引用的转移，
            // 借用不应延伸进新变量的生命周期（§16.4 的跨挂起点检查依赖
            // 真实的借用区间，这里过保守会产生假阳性）
            && !matches!(init.kind, ExprKind::Unary { op: UnOp::Deref, .. })
        {
            // `let s = r`：引用值的所有权/句柄转移到新变量
            if let Some(ids) = self.carriers.get(&src).cloned() {
                for id in ids {
                    self.borrows[id].carriers.push(new_local);
                    self.carriers.entry(new_local).or_default().push(id);
                }
            }
        }

        // 闭包的可变捕获 = 对捕获变量的长期可变借用，终止于闭包变量的最后一次使用
        let caps = std::mem::take(&mut self.pending_captures);
        for (cap_local, mutated) in caps {
            if !mutated {
                continue;
            }
            let id = self.borrows.len();
            self.borrows.push(Borr {
                local: cap_local,
                path: Vec::new(),
                mutable: true,
                start: self.point,
                end: self.point,
                escaped: false,
                escape_on_bind: false,
                min_end: self.point,
                carriers: vec![new_local],
                span: self.cur_span,
                region: self.region(),
                scope: self.scopes.len(),
            });
            self.carriers.entry(new_local).or_default().push(id);
        }
    }

    fn assign(&mut self, place: &Expr, op: AssignOp, value: &Expr) {
        let pt = self.place_read(place);
        let vt = self.expr(value, Some(&pt));
        if op != AssignOp::Assign {
            if !self.is_numeric(&pt) {
                self.err("LX0221", "复合赋值的左边必须是数值类型");
            }
        }
        self.eq_or_report(&vt, &pt, "赋值类型不匹配");
        self.place_write(place);
    }

    fn return_stmt(&mut self, e: Option<&Expr>) {
        let ret = self.ret_ty.clone();
        if self.infer_closure_ret && ret.is_error() {
            if let Some(e) = e {
                let got = self.expr(e, None);
                if !got.is_error() {
                    self.ret_ty = got;
                }
                if let Some((local, _)) = self.place_path(e) {
                    self.escape_borrows_of(local);
                }
                return;
            }
        }
        match e {
            Some(e) => {
                let got = self.expr(e, Some(&ret));
                self.eq_or_report(&got, &ret, "返回值类型不匹配");
                if let Some((local, _)) = self.place_path(e) {
                    self.escape_borrows_of(local);
                }
            }
            None => {
                if !self.compatible(&Ty::Unit, &ret) {
                    self.err("LX0223", format!("函数返回 {}，但这里返回空", ret.render()));
                }
            }
        }
    }

    fn for_stmt(&mut self, pat: &Pat, index_pat: &Option<Pat>, iter: &Expr, body: &Block) {
        let it = self.expr_nc(iter, None);
        // 迭代对象若是具名位置（`for x in it`），必须补一次访问记录：借用区间的
        // 右端点只由载体上的访问推出来，`for` 不记账的话 `let it = v.iter()` 的
        // 借用区间会被算成零长度，之后 `v.push(…)` 漏诊。共享迭代器只会读到
        // push 前的 `len` 快照，可变迭代器则是写穿已 realloc 的旧缓冲区。
        if let Some((local, path)) = self.place_path(iter) {
            self.access(local, path, AccessKind::Read);
        }
        // `for x in v`（v 是 Vec）在代码生成里把句柄复制成循环局部，整个循环体
        // 都沿用这份副本的 `data`/`len`。循环体内 push 触发 realloc 之后，副本里
        // 的 `data` 就是悬垂指针（实测 ASan: heap-use-after-free）。因此按一次
        // 贯穿循环体的共享借用处理：体内改写源向量报 LX0217，只读不受影响。
        // `Map` 同理：迭代器直接扫桶数组，体内 `insert`/`remove`/`clear` 会重排
        // 甚至释放桶数组（与 `m.pairs()` 在方法调用处的登记同一口径）。
        if matches!(&it, Ty::Named { name, args }
            if (name == "Vec" && args.len() == 1) || (name == "Map" && args.len() == 2))
        {
            if let Some((local, path)) = self.place_path(iter) {
                self.borrows.push(Borr {
                    local,
                    path,
                    mutable: false,
                    start: self.point,
                    end: self.point,
                    escaped: false,
                    escape_on_bind: false,
                    min_end: self.point,
                    carriers: Vec::new(),
                    span: iter.span,
                    region: self.region(),
                    scope: self.scopes.len(),
                });
            }
        }
        // `Map` 可以直接 `for`：元素是 `pairs()` 的 `(K, V)`。双绑定
        // `for k, v in m` 把第一个模式绑键、第二个绑值（与 `for i, v in xs` 的
        // 「索引、元素」同一形状——Map 的「索引概念」就是键）；元组模式
        // `for (k, v) in m` 与单绑定 `for pair in m` 照常按 `(K, V)` 走。
        // 代码生成把源换成 `m.pairs()`，不新增一条遍历生成路径。
        let map_pair = match &it {
            Ty::Named { name, args } if name == "Map" && args.len() == 2 => {
                Some((args[0].clone(), args[1].clone()))
            }
            _ => None,
        };
        let elem = match (&map_pair, self.iter_elem(&it)) {
            (Some((k, v)), _) => Ty::Tuple(vec![k.clone(), v.clone()]),
            (None, Some(t)) => t,
            (None, None) => {
                self.err(
                    "LX0227",
                    format!("{} 不能用作 `for` 的迭代对象", it.render()),
                );
                Ty::Error
            }
        };
        self.scope_locals.push(self.locals.len());
        self.scopes.push(HashMap::new());
        // 元素类型自带可变引用（`Iter<&mut T>` 或 `Iter<(K, &mut V)>`）时，
        // 循环变量按可变绑定：`*p.1 = …` 要先能可变借出字段 `p.1`，
        // 否则元组形式的可变迭代写不进去。`*x = …`（单个 `&mut T`）本来就
        // 走引用解引用，不受这一项影响。
        let elem_mut = elem_carries_mut_ref(&elem);
        // 下标类型统一 `usize`（与 `len()` / `enumerate()` 的下标同口径）。
        // 源序在前：先绑下标，元素同名时元素遮蔽下标。
        // `Map` 的双绑定不是「下标 + 元素」而是「键 + 值」，单绑定/元组模式按
        // `(K, V)` 绑——三种形状在代码生成里都落到 `m.pairs()` 的元组解构。
        match (&map_pair, index_pat) {
            (Some((k, v)), Some(ip)) => {
                self.bind_pat(ip, k, false, false);
                self.bind_pat(pat, v, false, false);
            }
            (Some(_), None) => self.bind_pat(pat, &elem, false, false),
            (None, Some(ip)) => {
                self.bind_pat(ip, &Ty::Int(IntTy::Usize), false, false);
                self.bind_pat(pat, &elem, elem_mut, false);
            }
            (None, None) => self.bind_pat(pat, &elem, elem_mut, false),
        }
        let saved = std::mem::replace(&mut self.in_loop, true);
        self.break_stack.push(BreakTarget {
            is_value: false,
            ty: None,
        });
        let snap = self.snapshot_moved();
        self.loop_exit.push(Vec::new());
        let _ = self.block_nested(body, None);
        // 与 `while` 同口径：只有「所有路径都退出函数」的记账才能丢
        let body_exits = self.last_block_exits_fn;
        let body_state = self.snapshot_moved();
        let exits_acc = self.loop_exit.pop().unwrap_or_default();
        self.restore_moved(&snap);
        self.merge_loop_moved(&snap, body_exits, body_state, exits_acc);
        self.last_block_no_ft = false;
        self.last_block_exits_fn = false;
        self.break_stack.pop();
        self.in_loop = saved;
        self.check_unclosed();
        self.scope_locals.pop();
        self.scopes.pop();
    }

    fn iter_elem(&self, t: &Ty) -> Option<Ty> {
        match t {
            Ty::Named { name, args } if name == "Range" && args.len() == 1 => Some(args[0].clone()),
            Ty::Named { name, args } if name == "Vec" && args.len() == 1 => Some(args[0].clone()),
            Ty::Named { name, args } if name == "Iter" && args.len() == 1 => Some(args[0].clone()),
            Ty::Array(e, _) => Some((**e).clone()),
            Ty::Slice(e) => Some((**e).clone()),
            Ty::Dyn {
                trait_name,
                bindings,
                ..
            } => {
                if self.trait_implies(trait_name, "IntoIterator") {
                    bindings
                        .iter()
                        .find(|(n, _)| n == "Item")
                        .map(|(_, ty)| ty.clone())
                } else {
                    None
                }
            }
            Ty::Ref { inner, .. } => match &**inner {
                Ty::Slice(e) => Some((**e).clone()),
                Ty::Array(e, _) => Some((**e).clone()),
                Ty::Dyn { .. } => self.iter_elem(inner),
                Ty::Named { .. } if self.type_impls_trait(inner, "IntoIterator") => {
                    self.iter_elem(inner)
                }
                _ => None,
            },
            Ty::Named { .. } if self.type_impls_trait(t, "IntoIterator") => {
                let elem = self.resolve_projections(Ty::Projection {
                    param: Box::new(t.clone()),
                    trait_name: "IntoIterator".to_string(),
                    assoc: "Item".to_string(),
                });
                if matches!(elem, Ty::Projection { .. }) {
                    None
                } else {
                    Some(elem)
                }
            }
            _ => None,
        }
    }

    // ---- 位置与借用 -----------------------------------------------------

    /// 接收者链的根局部量：`v.iter_mut().for_each(…)` 的接收者是 `v.iter_mut()`
    /// 这个调用表达式，`root_local` 认不出它，但闭包改的往往正是 `v` 本身。
    fn recv_root_local(&self, e: &Expr) -> Option<usize> {
        match &e.kind {
            ExprKind::Call { callee, .. } => self.recv_root_local(callee),
            _ => self.root_local(e),
        }
    }

    fn root_local(&self, e: &Expr) -> Option<usize> {
        match &e.kind {
            ExprKind::Path(p) if p.len() == 1 => self.lookup_local(&p[0]),
            ExprKind::Group(inner) => self.root_local(inner),
            ExprKind::Field { base, .. } => self.root_local(base),
            ExprKind::Index { base, .. } => self.root_local(base),
            ExprKind::Unary {
                op: UnOp::Deref,
                expr,
            } => self.root_local(expr),
            _ => None,
        }
    }

    /// `Entry` 句柄背后被独占借用的表变量：链式 `m.entry(k)` 取 `m`，
    /// 已绑定的 `e` 则顺着借用载体找回 `m`。
    fn entry_guard_roots(&self, base: &Expr) -> Vec<usize> {
        let mut roots = Vec::new();
        if let Some(r) = self.root_local(base) {
            roots.push(r);
        }
        if let Some((local, _)) = self.place_path(base) {
            if let Some(ids) = self.carriers.get(&local).cloned() {
                for id in ids {
                    if let Some(b) = self.borrows.get(id) {
                        if !roots.contains(&b.local) {
                            roots.push(b.local);
                        }
                    }
                }
            }
        }
        roots
    }

    /// 求值 `Entry` 方法的实参期间，不许改写句柄独占借用的那张表。
    fn check_entry_arg_writes(&mut self, roots: &[usize], before: usize, what: &str) {
        let hit = self.accesses[before..].iter().any(|acc| {
            matches!(acc.kind, AccessKind::Write | AccessKind::Move) && roots.contains(&acc.local)
        });
        if hit {
            self.err(
                "LX0217",
                format!(
                    "`{what}` 的实参不能改写这张表：调用期间它正被独占借用（插/删会重排桶数组）"
                ),
            );
        }
    }

    /// `Entry` 方法的闭包实参不能捕获句柄背后的表。
    fn check_entry_captures(&mut self, roots: &[usize], caps: &[(usize, bool)], what: &str) {
        for (c, mutated) in caps {
            if roots.contains(c) {
                if *mutated {
                    self.err(
                        "LX0217",
                        format!(
                            "`{what}` 的闭包不能改这张表：调用它的时候槽位地址还活着，插/删会重排桶数组"
                        ),
                    );
                } else {
                    self.err(
                        "LX0216",
                        format!("`{what}` 的闭包不能引用这张表：调用它的时候它正被独占借用"),
                    );
                }
                break;
            }
        }
    }

    /// 以只读身份解析位置：取类型，同时检查移动与借用状态。
    fn place_read(&mut self, e: &Expr) -> Ty {
        let saved = self.cur_span;
        let t = self.expr_nc_read(e);
        self.cur_span = saved;
        t
    }

    fn expr_nc_read(&mut self, e: &Expr) -> Ty {
        self.cur_span = e.span;
        match &e.kind {
            ExprKind::Path(p) if p.len() == 1 => match self.lookup_local(&p[0]) {
                Some(idx) => self.read_local(idx, false),
                None => self.path_value(p),
            },
            // `self` 只取类型：作为 `self.field` 的前缀时，访问事件由外层按
            // 完整路径发射；这里若按值处理会把 `&mut self` 记成整体 move
            ExprKind::SelfExpr => match self.lookup_local("self") {
                Some(idx) => self.locals[idx].ty.clone(),
                None => self.expr(e, None),
            },
            ExprKind::Field { base, name } => {
                let b = self.expr_nc_read(base);
                self.field_ty(&b, name)
            }
            ExprKind::Index { base, index } => {
                self.lint_await_not_tail(base);
                let b = self.expr_nc_read(base);
                let _ = self.index_expr(&b, index);
                let t = self.index_ty(&b);
                // 下标读取也算对底层位置的一次读，用于确定借用最后使用点。
                // `Map` 的下标是查表（等价一次 `get_or` 读），访问记在基址上；
                // 其它容器的下标是槽位，路径带 `[]` 段。
                let at = if self.map_key_ty(&b).is_some() {
                    self.place_path(base)
                } else {
                    self.place_path(e)
                };
                if let Some((local, path)) = at {
                    self.access(local, path, AccessKind::Read);
                }
                t
            }
            ExprKind::Unary {
                op: UnOp::Deref,
                expr,
            } => {
                let inner = self.expr_nc_read(expr);
                // 解引用算一次对“引用值”的读，用于确定借用的最后使用点
                if let Some((local, path)) = self.place_path(expr) {
                    self.access(local, path, AccessKind::Read);
                }
                match inner {
                    Ty::Ref { inner, .. } => (*inner).clone(),
                    Ty::Error => Ty::Error,
                    other => {
                        self.err(
                            "LX0228",
                            format!("`*` 只能作用于引用，实际是 {}", other.render()),
                        );
                        Ty::Error
                    }
                }
            }
            ExprKind::Group(inner) => self.expr_nc_read(inner),
            _ => self.expr(e, None),
        }
    }

    fn place_write(&mut self, e: &Expr) {
        let write_span = self.cur_span;
        if let Some((idx, path)) = self.place_path(e) {
            if let ExprKind::Index { base, .. } = &e.kind {
                let bt = self.place_read(base);
                if matches!(strip_ref(&bt), Ty::Str) {
                    self.err("LX0203", "字符串不能按字节写入");
                    return;
                }
                // v1 的 `m[k]` 只做读：要写入用 `insert`（`get_or_insert` 给的是槽位地址）
                if self.map_key_ty(&bt).is_some() {
                    self.err("LX0203", "`m[k]` 只支持读；要写入请用 `insert`");
                    return;
                }
            }
            let _ = self.read_local(idx, true);
            self.require_writable(idx);
            self.cur_span = write_span;
            self.access(idx, path, AccessKind::Write);
            return;
        }
        if let Some((_, gm)) = self.global_root_expr(e) {
            if !gm {
                self.err(
                    "LX0204",
                    "不可变全局变量不能被赋值或可变借用（声明为 `let mut` 才可写）",
                );
                return;
            }
            if let ExprKind::Index { base, .. } = &e.kind {
                let bt = self.place_read(base);
                if matches!(strip_ref(&bt), Ty::Str) {
                    self.err("LX0203", "字符串不能按字节写入");
                } else if self.map_key_ty(&bt).is_some() {
                    self.err("LX0203", "`m[k]` 只支持读；要写入请用 `insert`");
                }
            }
            return;
        }
        match &e.kind {
            ExprKind::Path(p) if p.len() == 1 => match self.lookup_local(&p[0]) {
                Some(idx) => {
                    let _ = self.read_local(idx, true);
                    self.check_mutable(idx);
                }
                None => self.err("LX0203", "这里不是可赋值的目标"),
            },
            ExprKind::Field { base, .. } => {
                let root = self.root_local(base);
                match root {
                    Some(idx) => {
                        self.require_writable(idx);
                    }
                    None => {
                        let _ = self.place_read(base);
                    }
                }
            }
            ExprKind::Index { base, index } => {
                let bt = self.place_read(base);
                if let Some(k) = self.map_key_ty(&bt) {
                    self.err("LX0203", "`m[k]` 只支持读；要写入请用 `insert`");
                    let _ = self.expr(index, Some(&k));
                    return;
                }
                let _ = self.expr(index, None);
                if matches!(strip_ref(&bt), Ty::Str) {
                    self.err("LX0203", "字符串不能按字节写入");
                    return;
                }
                match self.root_local(base) {
                    Some(idx) => self.require_writable(idx),
                    None => self.err("LX0203", "这里不是可赋值的目标"),
                }
            }
            ExprKind::Unary {
                op: UnOp::Deref,
                expr,
            } => match self.place_read(expr) {
                Ty::Ref { mutable: true, .. } | Ty::Error => {}
                Ty::Ref { mutable: false, .. } => {
                    self.err("LX0204", "不能通过共享引用 `&` 修改数据（需要 `&mut`）")
                }
                _ => self.err("LX0228", "`*` 只能作用于引用"),
            },
            ExprKind::Group(inner) => self.place_write(inner),
            _ => self.err("LX0203", "这里不是可赋值的目标"),
        }
    }

    /// 路径指向全局变量时返回（符号键，是否 `let mut`）；局部/常量遮蔽优先。
    fn global_binding(&self, p: &Path) -> Option<(String, bool)> {
        if p.len() == 1 {
            if self.lookup_local(&p[0]).is_some() || self.const_of(&p[0]).is_some() {
                return None;
            }
            let k = self
                .name_keys(&p[0])
                .into_iter()
                .find(|k| self.globals.contains_key(k))?;
            let (_, m) = self.globals.get(&k)?;
            Some((k, *m))
        } else {
            let k = self.resolve_path(p)?;
            let (_, m) = self.globals.get(&k)?;
            Some((k, *m))
        }
    }

    /// 位置表达式（Path / Group / Field / Index / Slice）的根是全局变量时返回它。
    fn global_root_expr(&self, e: &Expr) -> Option<(String, bool)> {
        match &e.kind {
            ExprKind::Path(p) => self.global_binding(p),
            ExprKind::Group(inner) => self.global_root_expr(inner),
            ExprKind::Field { base, .. }
            | ExprKind::Index { base, .. }
            | ExprKind::Slice { base, .. } => self.global_root_expr(base),
            _ => None,
        }
    }

    /// 对接收者/基址做可写检查：局部根照旧走借用与可变检查，全局根只认 `let mut`。
    fn require_base_writable(&mut self, base: &Expr) {
        if let Some(idx) = self.root_local(base) {
            self.require_writable(idx);
        } else if let Some((_, gm)) = self.global_root_expr(base) {
            if !gm {
                let span = base.span;
                self.cur_span = span;
                self.err(
                    "LX0204",
                    "不可变全局变量不能被赋值或可变借用（声明为 `let mut` 才可写）",
                );
            }
        }
    }

    /// 按值消费一个位置：局部登记 Move；全局非 Copy 类型按 LX0374 拒绝移出。
    fn consume_base(&mut self, base: &Expr) {
        if let Some((local, path)) = self.place_path(base) {
            self.access(local, path, AccessKind::Move);
        } else if let Some((gkey, _)) = self.global_root_expr(base) {
            let ty = self
                .globals
                .get(&gkey)
                .map(|(t, _)| t.clone())
                .unwrap_or(Ty::Error);
            let ty = if matches!(base.kind, ExprKind::Path(_)) {
                ty
            } else {
                self.cur_span = base.span;
                self.expr_nc_read(base)
            };
            self.check_global_move(&gkey, &ty);
        }
    }

    fn check_global_move(&mut self, gkey: &str, ty: &Ty) {
        if ty.is_error() || ty.has_param() {
            return;
        }
        if !self.class(ty).is_copy() {
            let name = gkey.rsplit("::").next().unwrap_or(gkey).to_string();
            self.err(
                "LX0374",
                format!(
                    "不能从全局变量 `{name}` 按值移出 {} 类型的值；请用字段/下标/方法访问，或先借用 `&`/`&mut`",
                    ty.render()
                ),
            );
        }
    }

    /// 写入/可变借用某个位置时的权限检查：通过引用访问时看引用是否可变。
    fn require_writable(&mut self, idx: usize) {
        match self.locals[idx].ty.clone() {
            Ty::Ref { mutable: true, .. } => {}
            Ty::Ref { mutable: false, .. } => {
                self.err("LX0204", "不能通过共享引用 `&` 修改数据（需要 `&mut`）")
            }
            _ => self.check_mutable(idx),
        }
    }

    fn check_mutable(&mut self, idx: usize) {
        let local = &self.locals[idx];
        if !local.mutable {
            self.err("LX0204", "不可变变量不能被赋值或可变借用（需要 `let mut`）");
        } else if local.borrowed {
            self.err("LX0214", "借用的数据不可修改");
        }
    }

    /// 返回引用时登记的借用：区间按「逃逸到函数末尾」算。
    /// NLL 的终点靠“持有者最后一次访问”，但引用可能经 `match` 解构、
    /// 解引用转手到别的绑定上，这条链现在跟不全——追不到就会把
    /// `let r = m.get(k)` 之后的 `m.insert(..)`（可能重排桶数组）放过去。
    /// 宁可多报，也不要静默生成悬垂指针。
    fn borrow_escape(&mut self, e: &Expr, mutable: bool) {
        let before = self.borrows.len();
        let _ = self.borrow(e, mutable);
        if self.borrows.len() > before {
            self.borrows[before].escape_on_bind = true;
        }
    }

    fn borrow(&mut self, e: &Expr, mutable: bool) -> Ty {
        self.borrow_expect(e, mutable, None)
    }

    fn borrow_expect(&mut self, e: &Expr, mutable: bool, expected_inner: Option<&Ty>) -> Ty {
        let borrow_span = self.cur_span;
        // 带期望类型时，JSON 字面量（`&{ ... }`）由期望类型决定为 `Json`；
        // 变量/字段等位置表达式仍走不触发 move 的读取路径。
        let inner = match expected_inner {
            Some(want) if Self::is_json_ty(want) && self.place_path(e).is_none() => {
                self.expr(e, Some(want))
            }
            _ => self.place_read_borrow(e),
        };
        // `&mut x` 的借用目标是 `x`，不是这个借用表达式本身
        let target: &Expr = match &e.kind {
            ExprKind::Unary {
                op: UnOp::Ref | UnOp::RefMut,
                expr,
            } => &**expr,
            ExprKind::Group(g) => &**g,
            _ => e,
        };
        if self.place_path(target).is_none() {
            if let Some((_, gm)) = self.global_root_expr(target) {
                if mutable && !gm {
                    self.err(
                        "LX0204",
                        "不可变全局变量不能被可变借用（声明为 `let mut` 才可借用 `&mut`）",
                    );
                }
            }
        }
        if let Some((idx, rel)) = self.place_path(target) {
            if mutable {
                let _ = self.read_local(idx, true);
                self.require_writable(idx);
            }
            // 借用表达式自身的读取先发生，借用区间从表达式完成后的顺序点开始
            self.point += 1;
            let id = self.borrows.len();
            self.borrows.push(Borr {
                local: idx,
                path: rel,
                mutable,
                start: self.point,
                end: self.point,
                escaped: false,
                escape_on_bind: false,
                min_end: self.point,
                carriers: Vec::new(),
                span: borrow_span,
                region: self.region(),
                scope: self.scopes.len(),
            });
            self.pending_borrows.push(id);
        }
        if !mutable && matches!(inner, Ty::Str) && matches!(e.kind, ExprKind::Slice { .. }) {
            // `str` 是 Share 类型，字符串切片不需要再套一层引用；
            // `&s[lo..hi]` 与 Rust 的 &str 用法对应到同一个 `str` 值。
            return Ty::Str;
        }
        Ty::Ref {
            mutable,
            inner: Box::new(inner),
        }
    }

    /// 借出位置时读取类型，但不消耗移动语义。
    fn place_read_borrow(&mut self, e: &Expr) -> Ty {
        self.expr_nc_read(e)
    }

    /// 局部变量持有的全部借用都标记为“逃逸”（返回值、存入结构体等）。
    fn escape_borrows_of(&mut self, local: usize) {
        if let Some(ids) = self.carriers.get(&local).cloned() {
            for id in ids {
                if let Some(b) = self.borrows.get_mut(id) {
                    b.escaped = true;
                }
            }
        }
    }

    // ---- 模式 ----------------------------------------------------------

    /// `pat as name` 的绑定类型：普通模式绑当前类型；Json 的直接容器/字面量模式
    /// 绑定提取后的原生值（`[..] as xs` → `Vec<Json>`，`{..} as obj` → Object 负载，
    /// `"x" as s` → `str` 等）；Json 枚举变体模式仍绑定整体 Json 视图。
    fn as_bind_ty(&self, pat: &Pat, dty: &Ty) -> Ty {
        if !Self::is_json_ty(dty) {
            return dty.clone();
        }
        match pat {
            Pat::Array { .. } => Ty::Named {
                name: "Vec".into(),
                args: vec![dty.clone()],
            },
            Pat::JsonObject { .. } => Ty::Named {
                name: "Vec".into(),
                args: vec![Ty::Tuple(vec![Ty::Str, dty.clone()])],
            },
            Pat::Literal(e) => {
                let mut lit = e.as_ref();
                while let ExprKind::Group(inner) = &lit.kind {
                    lit = inner;
                }
                match &lit.kind {
                    ExprKind::Str(_) => Ty::Str,
                    ExprKind::Bool(_) => Ty::Bool,
                    ExprKind::Int { .. } | ExprKind::Float { .. } => Ty::Str,
                    ExprKind::Unary {
                        op: UnOp::Neg,
                        expr: inner,
                    } if matches!(&inner.kind, ExprKind::Int { .. } | ExprKind::Float { .. }) => {
                        Ty::Str
                    }
                    _ => dty.clone(),
                }
            }
            _ => dty.clone(),
        }
    }

    fn bind_pat(&mut self, p: &Pat, ty: &Ty, mutable: bool, borrowed: bool) {
        match p {
            Pat::Wild => {}
            Pat::Binding(name, span) => {
                self.declare_local(name, ty.clone(), mutable, borrowed, *span);
            }
            Pat::Literal(e) => {
                if Self::is_json_ty(&strip_ref(ty)) {
                    let json_ty = Self::json_literal_ty();
                    match &e.kind {
                        ExprKind::Str(_)
                        | ExprKind::Bool(_)
                        | ExprKind::Int { .. }
                        | ExprKind::Float { .. } => {}
                        ExprKind::Unary {
                            op: UnOp::Neg,
                            expr: inner,
                        } if matches!(
                            &inner.kind,
                            ExprKind::Int { .. } | ExprKind::Float { .. }
                        ) => {}
                        ExprKind::Path(p) if p.len() == 1 && p[0] == "null" => {}
                        _ => {
                            self.err(
                                "LX0241",
                                "JSON 模式里的字面量只能是字符串、数字、true/false 或 null",
                            );
                            return;
                        }
                    }
                    let lt = self.expr(e, Some(&json_ty));
                    if !lt.is_error() && !Self::is_json_ty(&lt) {
                        self.err(
                            "LX0241",
                            format!(
                                "JSON 字面量模式需要 Json 标量字面量，实际是 {}",
                                lt.render()
                            ),
                        );
                    }
                } else {
                    let lt = self.expr(e, Some(ty));
                    self.eq_or_report(&lt, ty, "字面量模式类型不匹配");
                }
            }
            Pat::Tuple(ps) => match strip_ref(ty) {
                Ty::Tuple(ts) if ts.len() == ps.len() => {
                    let was_borrowed = matches!(ty, Ty::Ref { .. }) || borrowed;
                    for (p, t) in ps.iter().zip(ts.iter()) {
                        self.bind_pat(p, t, mutable, was_borrowed);
                    }
                }
                Ty::Tuple(ts) => {
                    self.err(
                        "LX0241",
                        format!(
                            "元组模式形状不匹配：模式 {} 项，类型 {}",
                            ps.len(),
                            ts.len()
                        ),
                    );
                }
                Ty::Error => {}
                other => {
                    self.err(
                        "LX0241",
                        format!("{} 不能用于元组模式（需先解引用）", other.render()),
                    );
                }
            },
            Pat::Array {
                items,
                rest,
                rest_name,
            } => {
                let was_borrowed = matches!(ty, Ty::Ref { .. }) || borrowed;
                let declare_rest = |this: &mut Self, elem: &Ty| {
                    if let Some((name, span)) = rest_name {
                        this.declare_local(
                            name,
                            Ty::Slice(Box::new(elem.clone())),
                            mutable,
                            was_borrowed,
                            *span,
                        );
                    }
                };
                if Self::is_json_ty(&strip_ref(ty)) {
                    let json_ty = Self::json_literal_ty();
                    for p in items.iter() {
                        self.bind_pat(p, &json_ty, mutable, was_borrowed);
                    }
                    declare_rest(self, &json_ty);
                    return;
                }
                match strip_ref(ty) {
                    Ty::Array(e, n) => {
                        if rest.is_none() && items.len() != n {
                            self.err(
                                "LX0241",
                                format!("数组模式 {} 项，类型有 {} 项", items.len(), n),
                            );
                        } else if rest.is_some() && items.len() > n {
                            self.err(
                                "LX0241",
                                format!("数组模式至少 {} 项，类型只有 {} 项", items.len(), n),
                            );
                        } else {
                            for p in items.iter() {
                                self.bind_pat(p, &e, mutable, was_borrowed);
                            }
                            declare_rest(self, &e);
                        }
                    }
                    Ty::Slice(e) => {
                        for p in items.iter() {
                            self.bind_pat(p, &e, mutable, was_borrowed);
                        }
                        declare_rest(self, &e);
                    }
                    Ty::Named { name, args }
                        if (name == "Vec" || name == "Iter") && args.len() == 1 =>
                    {
                        for p in items.iter() {
                            self.bind_pat(p, &args[0], mutable, was_borrowed);
                        }
                        declare_rest(self, &args[0]);
                    }
                    Ty::Error => {}
                    other => {
                        self.err(
                            "LX0241",
                            format!("{} 不能用于数组模式（需数组 / 切片 / Vec）", other.render()),
                        );
                    }
                }
            }
            Pat::Struct { path, fields, rest } => {
                self.bind_struct_pat(path, fields, *rest, ty, mutable, borrowed);
            }
            Pat::JsonObject { fields, .. } => {
                let dty = strip_ref(ty);
                if !Self::is_json_ty(&dty) {
                    if !dty.is_error() {
                        self.err(
                            "LX0241",
                            format!(
                                "JSON 对象模式只能用于 `core::json::Json`，实际是 {}；要不先 `match &value` 或标注 Json 类型",
                                dty.render()
                            ),
                        );
                    }
                    return;
                }
                let was_borrowed = matches!(ty, Ty::Ref { .. }) || borrowed;
                let json_ty = Self::json_literal_ty();
                let mut seen = std::collections::HashSet::new();
                for (raw_key, optional, p) in fields {
                    let Some(key) = self.resolve_json_pat_key(raw_key) else {
                        continue;
                    };
                    if !seen.insert(key.clone()) {
                        self.err(
                            "LX0241",
                            format!("JSON 对象模式里键 `{key}` 重复；每个键只能写一次"),
                        );
                        continue;
                    }
                    if *optional {
                        // MoonBit Map 可选键语义：`"k"? : None` 匹配缺失，
                        // `"k"? : Some(pat)` 匹配存在且值满足 pat，`_` 不限制存在性。
                        let ok = match p {
                            Pat::Wild => true,
                            Pat::Variant { path, fields, .. } => {
                                let v = path.last().map(String::as_str).unwrap_or("");
                                match (v, fields) {
                                    ("None", None) => true,
                                    ("None", Some(ps)) if ps.is_empty() => true,
                                    ("Some", Some(ps)) if ps.len() == 1 => {
                                        self.bind_pat(&ps[0], &json_ty, mutable, was_borrowed);
                                        true
                                    }
                                    ("Some", Some(ps)) if ps.len() != 1 => {
                                        self.err(
                                            "LX0241",
                                            format!(
                                                "可选键 `{key}?` 的 `Some` 模式需要恰好 1 个子模式，实际 {} 个",
                                                ps.len()
                                            ),
                                        );
                                        true
                                    }
                                    _ => false,
                                }
                            }
                            _ => false,
                        };
                        if !ok {
                            self.err(
                                "LX0241",
                                format!(
                                    "可选键 `{key}?` 的模式需写 `None`、`Some(pat)` 或 `_`（键缺失对应 None，存在对应 Some(值)）"
                                ),
                            );
                        }
                    } else {
                        self.bind_pat(p, &json_ty, mutable, was_borrowed);
                    }
                }
            }
            Pat::As { pat, name, span } => {
                let dty = strip_ref(ty);
                let bind_ty = self.as_bind_ty(pat, &dty);
                let was_borrowed = matches!(ty, Ty::Ref { .. }) || borrowed;
                self.declare_local(name, bind_ty, mutable, was_borrowed, *span);
                self.bind_pat(pat, ty, mutable, borrowed);
            }
            Pat::Variant { path, fields, rest } => {
                self.bind_variant_pat(path, fields.as_deref(), *rest, ty)
            }
            Pat::With { pat, defaults } => {
                let mut inner_names = Vec::new();
                pat.binding_names(&mut inner_names);
                for (name, e, span) in defaults {
                    if inner_names.iter().any(|n| n == name) {
                        self.err(
                            "LX0241",
                            format!("默认绑定 `{name}` 与该分支内层模式已绑定的变量重名"),
                        );
                        continue;
                    }
                    let dt = self.expr(e, None);
                    if !dt.is_error() {
                        self.declare_local(name, dt, mutable, borrowed, *span);
                    }
                }
                self.bind_pat(pat, ty, mutable, borrowed);
            }
            Pat::Or(ps) => {
                if ps.iter().any(Pat::binds) {
                    self.err(
                        "LX0251",
                        "`|` 组合的模式暂不支持内部绑定变量（各分支绑定不同来源，v0 未实现）",
                    );
                    return;
                }
                // 无绑定：每个分支都要查（变体名存在性、字面量类型）
                for alt in ps {
                    self.bind_pat(alt, ty, mutable, borrowed);
                }
            }
        }
    }

    /// 一个模式在顶层覆盖到的变体名；`None` 表示它能匹配任意值（通配或绑定）。
    ///
    /// Json 的变体覆盖要求真正“能匹配该变体全部值”：`"x"` 只匹配部分字符串、
    /// `[1, ..]` 只匹配部分数组、`{ "a": 1 }` 只匹配部分对象，都不能算覆盖整个变体。
    /// Bool 用 `Bool:true` / `Bool:false` 两格分别记录，`true | false` 合起来才算覆盖。
    fn pat_covers_variants(pat: &Pat, is_json: bool) -> Option<Vec<String>> {
        match pat {
            Pat::Wild | Pat::Binding(..) => None,
            Pat::Variant { path, fields, rest } => {
                let name = path.last().cloned().unwrap_or_default();
                if !is_json {
                    return Some(vec![name]);
                }
                // `..` 省略的剩余字段不再附加条件，所以覆盖率只看列出的字段。
                let _ = rest;
                let irrefutable_fields = match fields {
                    None => true,
                    Some(ps) => ps
                        .iter()
                        .all(Self::pat_is_irrefutable_for_json_variant_field),
                };
                if !irrefutable_fields {
                    return Some(Vec::new());
                }
                if name == "Bool" {
                    // `Bool(b)` / `Bool(_)` 覆盖 true 和 false；`Bool(true)` 这类
                    // 字面量字段由 `irrefutable_fields` 判为不可覆盖，不会走到这里。
                    return Some(vec!["Bool".into()]);
                }
                Some(vec![name])
            }
            Pat::Or(ps) => {
                let mut out = Vec::new();
                for p in ps {
                    match Self::pat_covers_variants(p, is_json) {
                        None => return None,
                        Some(mut v) => out.append(&mut v),
                    }
                }
                Some(out)
            }
            Pat::As { pat, .. } | Pat::With { pat, .. } => Self::pat_covers_variants(pat, is_json),
            Pat::JsonObject { fields, rest } => {
                if is_json {
                    if *rest && fields.is_empty() {
                        Some(vec!["Object".into()])
                    } else {
                        Some(Vec::new())
                    }
                } else {
                    Some(Vec::new())
                }
            }
            Pat::Array { items, rest, .. } => {
                if is_json {
                    if rest.is_some() && items.is_empty() {
                        Some(vec!["Array".into()])
                    } else {
                        Some(Vec::new())
                    }
                } else {
                    Some(Vec::new())
                }
            }
            // 具名字段变体模式（`Shape::Rect { w, h }`）也记它最后一段；
            // 普通结构体模式（`Point { x, y }`）的最后一段不会等于任何变体名，按没覆盖算
            Pat::Struct { path, .. } => Some(vec![path.last().cloned().unwrap_or_default()]),
            Pat::Literal(e) => {
                if is_json {
                    let v = match &e.kind {
                        ExprKind::Str(_) => return Some(Vec::new()),
                        ExprKind::Bool(true) => "Bool:true",
                        ExprKind::Bool(false) => "Bool:false",
                        ExprKind::Int { .. } | ExprKind::Float { .. } => return Some(Vec::new()),
                        ExprKind::Unary {
                            op: UnOp::Neg,
                            expr: inner,
                        } if matches!(
                            &inner.kind,
                            ExprKind::Int { .. } | ExprKind::Float { .. }
                        ) =>
                        {
                            return Some(Vec::new());
                        }
                        ExprKind::Path(p) if p.len() == 1 && p[0] == "null" => "Null",
                        _ => return Some(Vec::new()),
                    };
                    Some(vec![v.to_string()])
                } else {
                    // 字面量在枚举上不成立；当作"没有覆盖任何变体"，避免误报
                    Some(Vec::new())
                }
            }
            // 元组模式不适用；当作"没有覆盖任何变体"，避免误报
            Pat::Tuple(_) => Some(Vec::new()),
        }
    }

    /// 变体构造器字段模式是否一定能匹配该字段的所有值（用于变体覆盖判定）。
    fn pat_is_irrefutable_for_json_variant_field(p: &Pat) -> bool {
        let p = Self::unwrap_pat(p);
        match p {
            Pat::Wild | Pat::Binding(..) => true,
            Pat::Or(ps) => ps
                .iter()
                .any(|q| Self::pat_is_irrefutable_for_json_variant_field(q)),
            Pat::Array { items, rest, .. } => {
                // `[..]` 对 Vec/切片恒真；`[]`/`[x, ..]` 都有额外形状约束
                rest.is_some() && items.is_empty()
            }
            Pat::JsonObject { fields, .. } => {
                // 开放语义下 `{}`、`{ .. }` 与只含可选通配键的对象模式匹配所有对象
                fields.iter().all(|(_, optional, p)| {
                    *optional && matches!(Self::unwrap_pat(p), Pat::Wild | Pat::Binding(..))
                })
            }
            _ => false,
        }
    }

    fn unwrap_pat(mut p: &Pat) -> &Pat {
        loop {
            match p {
                Pat::As { pat, .. } | Pat::With { pat, .. } => p = pat,
                _ => return p,
            }
        }
    }

    /// 匹配任意 Json 值（不只是某一变体）的模式：通配/绑定/可展开为通配的 as/with/or。
    fn json_any_value_irrefutable(p: &Pat) -> bool {
        let p = Self::unwrap_pat(p);
        match p {
            Pat::Wild | Pat::Binding(..) => true,
            Pat::Or(ps) => ps.iter().any(Self::json_any_value_irrefutable),
            _ => false,
        }
    }

    fn json_number_key(e: &Expr) -> Option<u64> {
        let (neg, inner) = match &e.kind {
            ExprKind::Unary {
                op: UnOp::Neg,
                expr,
            } => (true, expr.as_ref()),
            _ => (false, e),
        };
        let text = match &inner.kind {
            ExprKind::Int { raw, suffix } if suffix.is_none() => raw.clone(),
            ExprKind::Float { raw, suffix } if suffix.is_none() => raw.clone(),
            _ => return None,
        };
        let v: f64 = text.replace('_', "").parse().ok()?;
        let v = if neg { -v } else { v };
        let v = if v == 0.0 { 0.0 } else { v };
        Some(v.to_bits())
    }

    fn json_literal_atom(e: &Expr) -> Option<JsonAtom> {
        match &e.kind {
            ExprKind::Str(s) => Some(JsonAtom::Str(s.clone())),
            ExprKind::Bool(b) => Some(JsonAtom::Bool(*b)),
            ExprKind::Int { .. } | ExprKind::Float { .. } => {
                Some(JsonAtom::Number(Self::json_number_key(e)?))
            }
            ExprKind::Unary {
                op: UnOp::Neg,
                expr,
            } if matches!(expr.kind, ExprKind::Int { .. } | ExprKind::Float { .. }) => {
                Some(JsonAtom::Number(Self::json_number_key(e)?))
            }
            ExprKind::Path(p) if p.len() == 1 && p[0] == "null" => Some(JsonAtom::Null),
            _ => None,
        }
    }

    /// 识别同时以字面量模式和构造器模式书写的同一 JSON 原子值：
    /// `true` ↔ `Bool(true)`、`"s"` ↔ `Str("s")`、`null` ↔ `Null`。
    fn json_pat_atom(p: &Pat) -> Option<JsonAtom> {
        let p = Self::unwrap_pat(p);
        match p {
            Pat::Literal(e) => Self::json_literal_atom(e),
            Pat::Variant { path, fields, .. } => {
                let name = path.last().map(String::as_str)?;
                let fs = fields.as_ref();
                match name {
                    "Null" if fs.is_none_or(|v| v.is_empty()) => Some(JsonAtom::Null),
                    "Bool" => {
                        let fs = fs?;
                        if fs.len() != 1 {
                            return None;
                        }
                        match Self::json_pat_atom(&fs[0])? {
                            JsonAtom::Bool(b) => Some(JsonAtom::Bool(b)),
                            _ => None,
                        }
                    }
                    "Str" => {
                        let fs = fs?;
                        if fs.len() != 1 {
                            return None;
                        }
                        match Self::json_pat_atom(&fs[0])? {
                            JsonAtom::Str(s) => Some(JsonAtom::Str(s)),
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn json_pat_subsumes_atom(&self, a: &Pat, atom: &JsonAtom) -> bool {
        let a = Self::unwrap_pat(a);
        if matches!(a, Pat::Wild | Pat::Binding(..)) {
            return true;
        }
        if let Pat::Or(ps) = a {
            return ps.iter().any(|p| self.json_pat_subsumes_atom(p, atom));
        }
        if let Some(aa) = Self::json_pat_atom(a) {
            return &aa == atom;
        }
        let Pat::Variant { path, fields, .. } = a else {
            return false;
        };
        let name = path.last().map(String::as_str).unwrap_or("");
        let fs = fields.as_ref();
        match atom {
            JsonAtom::Null => name == "Null" && fs.is_none_or(|v| v.is_empty()),
            JsonAtom::Bool(b) => {
                name == "Bool"
                    && fs.is_some_and(|v| {
                        v.len() == 1 && self.json_pat_subsumes_atom(&v[0], &JsonAtom::Bool(*b))
                    })
            }
            JsonAtom::Str(s) => {
                name == "Str"
                    && fs.is_some_and(|v| {
                        v.len() == 1
                            && self.json_pat_subsumes_atom(&v[0], &JsonAtom::Str(s.clone()))
                    })
            }
            JsonAtom::Number(n) => {
                name == "Number"
                    && fs.is_some_and(|v| {
                        !v.is_empty() && self.json_pat_subsumes_atom(&v[0], &JsonAtom::Number(*n))
                    })
            }
        }
    }

    /// 对象模式若能用「键在/不在」约束表达则返回约束列表；含不可判定值约束时返回 None
    /// （保守地不参与"覆盖全部对象"判定，避免误报穷尽）。
    fn json_object_constraints(
        &self,
        fields: &[(JsonPatKey, bool, Pat)],
    ) -> Option<Vec<(String, JsonObjReq)>> {
        let mut out = Vec::new();
        for (raw_key, optional, p) in fields {
            let key = self.resolve_json_pat_key_quiet(raw_key)?;
            let p = Self::unwrap_pat(p);
            if *optional {
                if matches!(p, Pat::Wild | Pat::Binding(..)) {
                    continue;
                }
                if let Pat::Variant { path, fields, .. } = p {
                    let v = path.last().map(String::as_str).unwrap_or("");
                    if v == "None" && fields.as_ref().is_none_or(|fs| fs.is_empty()) {
                        out.push((key, JsonObjReq::Absent));
                        continue;
                    }
                    if v == "Some"
                        && fields.as_ref().is_some_and(|fs| {
                            fs.len() == 1 && Self::json_any_value_irrefutable(&fs[0])
                        })
                    {
                        out.push((key, JsonObjReq::Present));
                        continue;
                    }
                }
                return None;
            }
            if Self::json_any_value_irrefutable(p) {
                out.push((key, JsonObjReq::Present));
            } else {
                return None;
            }
        }
        Some(out)
    }

    fn json_cover_add(&self, cov: &mut JsonCover, pat: &Pat) {
        let pat = Self::unwrap_pat(pat);
        match pat {
            Pat::Wild | Pat::Binding(..) => cov.wildcard = true,
            Pat::Or(ps) => {
                for p in ps {
                    self.json_cover_add(cov, p);
                }
            }
            Pat::Literal(e) => match Self::json_literal_atom(e) {
                Some(JsonAtom::Null) => cov.null = true,
                Some(JsonAtom::Bool(true)) => cov.bool_true = true,
                Some(JsonAtom::Bool(false)) => cov.bool_false = true,
                _ => {}
            },
            Pat::Variant { path, fields, rest } => {
                let name = path.last().map(String::as_str).unwrap_or("");
                match name {
                    "Null" if fields.as_ref().is_none_or(|v| v.is_empty()) => cov.null = true,
                    "Bool" => {
                        if let Some(fs) = fields {
                            if fs.len() == 1 {
                                match Self::json_pat_atom(&fs[0]) {
                                    Some(JsonAtom::Bool(true)) => cov.bool_true = true,
                                    Some(JsonAtom::Bool(false)) => cov.bool_false = true,
                                    _ if Self::json_any_value_irrefutable(&fs[0]) => {
                                        cov.bool_true = true;
                                        cov.bool_false = true;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    "Number" => {
                        if fields.as_ref().is_none_or(|fs| {
                            fs.iter()
                                .all(|p| Self::pat_is_irrefutable_for_json_variant_field(p))
                        }) {
                            cov.number = true;
                        }
                    }
                    "Str" => {
                        if fields.as_ref().is_none_or(|fs| {
                            fs.iter()
                                .all(|p| Self::pat_is_irrefutable_for_json_variant_field(p))
                        }) {
                            cov.string = true;
                        }
                    }
                    "Array" => {
                        if fields.as_ref().is_none_or(|fs| {
                            fs.iter()
                                .all(|p| Self::pat_is_irrefutable_for_json_variant_field(p))
                        }) {
                            cov.array_any = true;
                        } else if let Some(fs) = fields {
                            if fs.len() == 1 {
                                self.json_cover_add_array(cov, &fs[0]);
                            }
                        }
                    }
                    "Object" => {
                        if fields.as_ref().is_none_or(|fs| {
                            fs.iter()
                                .all(|p| Self::pat_is_irrefutable_for_json_variant_field(p))
                        }) {
                            cov.object_any = true;
                        } else if let Some(fs) = fields {
                            if fs.len() == 1 {
                                self.json_cover_add(cov, &fs[0]);
                            }
                        }
                    }
                    _ => {
                        let _ = rest;
                    }
                }
            }
            Pat::JsonObject { fields, .. } => {
                if let Some(c) = self.json_object_constraints(fields) {
                    if c.is_empty() {
                        cov.object_any = true;
                    } else {
                        cov.object_pats.push(c);
                    }
                }
            }
            Pat::Array { items, rest, .. } => {
                if items.iter().all(Self::json_any_value_irrefutable) {
                    if rest.is_some() {
                        cov.array_thresholds.push(items.len());
                    } else {
                        cov.array_exact.insert(items.len());
                    }
                }
            }
            _ => {}
        }
    }

    fn json_cover_add_array(&self, cov: &mut JsonCover, pat: &Pat) {
        let p = Self::unwrap_pat(pat);
        match p {
            Pat::Array { items, rest, .. } => {
                if items.iter().all(Self::json_any_value_irrefutable) {
                    if rest.is_some() {
                        cov.array_thresholds.push(items.len());
                    } else {
                        cov.array_exact.insert(items.len());
                    }
                }
            }
            Pat::Variant { .. } | Pat::Or(_) => self.json_cover_add(cov, p),
            _ => {}
        }
    }

    fn json_array_covered(cov: &JsonCover) -> bool {
        if cov.array_any {
            return true;
        }
        let Some(&threshold) = cov.array_thresholds.iter().min() else {
            return false;
        };
        (0..threshold).all(|len| cov.array_exact.contains(&len))
    }

    fn json_object_covered(cov: &JsonCover) -> bool {
        if cov.object_any {
            return true;
        }
        if cov.object_pats.is_empty() {
            return false;
        }
        let mut keys: Vec<String> = Vec::new();
        for cons in &cov.object_pats {
            for (k, _) in cons {
                if !keys.contains(k) {
                    keys.push(k.clone());
                }
            }
        }
        // 键存在性空间最多 12 个键（4096 种组合）；超过时保守判未覆盖。
        if keys.len() > 12 {
            return false;
        }
        let total = 1usize << keys.len();
        for mask in 0..total {
            let covered = cov.object_pats.iter().any(|cons| {
                cons.iter().all(|(k, req)| {
                    let idx = keys.iter().position(|x| x == k).unwrap();
                    let present = (mask >> idx) & 1 == 1;
                    match req {
                        JsonObjReq::Present => present,
                        JsonObjReq::Absent => !present,
                    }
                })
            });
            if !covered {
                return false;
            }
        }
        true
    }

    fn json_cover_total(cov: &JsonCover) -> bool {
        cov.wildcard
            || (cov.null
                && cov.bool_true
                && cov.bool_false
                && cov.number
                && cov.string
                && Self::json_array_covered(cov)
                && Self::json_object_covered(cov))
    }

    /// `a` 是否覆盖 `b` 能匹配的全部值（用于不可达分支告警，保守优先不误报）。
    fn pat_subsumes_json(&self, a: &Pat, b: &Pat) -> bool {
        let a = Self::unwrap_pat(a);
        let b = Self::unwrap_pat(b);
        if matches!(a, Pat::Wild | Pat::Binding(..)) {
            return true;
        }
        if matches!(b, Pat::Wild | Pat::Binding(..)) {
            return false;
        }
        if let Pat::Or(ps) = b {
            return ps.iter().all(|p| self.pat_subsumes_json(a, p));
        }
        if let Pat::Or(ps) = a {
            return ps.iter().any(|p| self.pat_subsumes_json(p, b));
        }
        if let Some(bb) = Self::json_pat_atom(b) {
            return self.json_pat_subsumes_atom(a, &bb);
        }
        match (a, b) {
            (Pat::JsonObject { fields: fa, .. }, Pat::JsonObject { fields: fb, .. }) => {
                let mut bfields: Vec<(String, bool, &Pat)> = Vec::new();
                for (k, opt, p) in fb {
                    let Some(k) = self.resolve_json_pat_key_quiet(k) else {
                        return false;
                    };
                    bfields.push((k, *opt, p));
                }
                for (raw_k, opt_a, pa) in fa {
                    let Some(ka) = self.resolve_json_pat_key_quiet(raw_k) else {
                        return false;
                    };
                    let pa = Self::unwrap_pat(pa);
                    if *opt_a && matches!(pa, Pat::Wild | Pat::Binding(..)) {
                        continue;
                    }
                    let Some((_, opt_b, pb)) = bfields.iter().find(|(k, _, _)| *k == ka) else {
                        return false;
                    };
                    let pb = Self::unwrap_pat(pb);
                    if *opt_a {
                        let Pat::Variant {
                            path,
                            fields: Some(fs),
                            ..
                        } = pa
                        else {
                            return false;
                        };
                        let v = path.last().map(String::as_str).unwrap_or("");
                        if v == "None" && fs.is_empty() {
                            let b_none = matches!(
                                pb,
                                Pat::Variant { path, fields, .. }
                                    if path.last().map(String::as_str) == Some("None")
                                        && fields.as_ref().is_none_or(|f| f.is_empty())
                            );
                            if !(*opt_b && b_none) {
                                return false;
                            }
                            continue;
                        }
                        if v == "Some" && fs.len() == 1 {
                            let inner_b = if *opt_b {
                                let Pat::Variant {
                                    path,
                                    fields: Some(fbs),
                                    ..
                                } = pb
                                else {
                                    return false;
                                };
                                if path.last().map(String::as_str) != Some("Some") || fbs.len() != 1
                                {
                                    return false;
                                }
                                &fbs[0]
                            } else {
                                pb
                            };
                            if !self.pat_subsumes_json(&fs[0], inner_b) {
                                return false;
                            }
                            continue;
                        }
                        return false;
                    }
                    let inner_b = if *opt_b {
                        let Pat::Variant {
                            path,
                            fields: Some(fbs),
                            ..
                        } = pb
                        else {
                            return false;
                        };
                        if path.last().map(String::as_str) != Some("Some") || fbs.len() != 1 {
                            return false;
                        }
                        &fbs[0]
                    } else {
                        pb
                    };
                    if !self.pat_subsumes_json(pa, inner_b) {
                        return false;
                    }
                }
                true
            }
            (
                Pat::Array {
                    items: ia,
                    rest: ra,
                    ..
                },
                Pat::Array {
                    items: ib,
                    rest: rb,
                    ..
                },
            ) => {
                if ra.is_some() && ia.is_empty() {
                    return true;
                }
                if ra.is_some() && ia.iter().all(Self::json_any_value_irrefutable) {
                    return ib.len() >= ia.len();
                }
                ra == rb
                    && ia.len() == ib.len()
                    && ia
                        .iter()
                        .zip(ib.iter())
                        .all(|(x, y)| self.pat_subsumes_json(x, y))
            }
            (
                Pat::Variant {
                    path: pa,
                    fields: fa,
                    rest: ra,
                },
                Pat::Variant {
                    path: pb,
                    fields: fb,
                    rest: rb,
                },
            ) => {
                let na = pa.last().map(String::as_str).unwrap_or("");
                let nb = pb.last().map(String::as_str).unwrap_or("");
                if na != nb {
                    return false;
                }
                match (fa.as_ref(), fb.as_ref()) {
                    (None, None) => true,
                    (Some(fa), Some(fb)) => {
                        if *ra {
                            if fa.len() > fb.len() {
                                return false;
                            }
                            for i in 0..fa.len() {
                                if i < fb.len() {
                                    if !self.pat_subsumes_json(&fa[i], &fb[i]) {
                                        return false;
                                    }
                                } else if !Self::json_any_value_irrefutable(&fa[i])
                                    && !matches!(Self::unwrap_pat(&fa[i]), Pat::Literal(_))
                                {
                                    return false;
                                }
                            }
                            true
                        } else {
                            if *rb || fa.len() != fb.len() {
                                return false;
                            }
                            fa.iter()
                                .zip(fb.iter())
                                .all(|(x, y)| self.pat_subsumes_json(x, y))
                        }
                    }
                    (None, Some(fb)) => fb.is_empty(),
                    (Some(fa), None) => fa.is_empty(),
                }
            }
            _ => false,
        }
    }

    fn pat_fully_subsumed_by_prior(&self, prior: &[&Pat], pat: &Pat) -> bool {
        let pat = Self::unwrap_pat(pat);
        if let Pat::Or(ps) = pat {
            return ps
                .iter()
                .all(|p| self.pat_fully_subsumed_by_prior(prior, p));
        }
        prior.iter().any(|a| self.pat_subsumes_json(a, pat))
    }

    /// 穷尽性检查：枚举被匹配值；Json 还做 Bool/数组长度/对象键存在性的嵌套覆盖，
    /// 并对被前面无守卫模式完全覆盖的分支给 `W0127` 不可达告警。
    fn check_match_exhaustive(&mut self, scrutinee: &Ty, arms: &[MatchArm]) {
        // 只检查枚举；标量、元组等不检查，避免误报
        let mut ty = scrutinee;
        while let Ty::Ref { inner, .. } = ty {
            ty = inner;
        }
        let Ty::Named { name, .. } = ty else {
            return;
        };
        let Some(info) = self.enums.get(name).cloned() else {
            return;
        };
        let is_json = Self::is_json_ty(ty);

        if is_json {
            let mut prior = JsonCover::default();
            let mut prior_pats: Vec<&Pat> = Vec::new();
            for arm in arms {
                let unreachable = Self::json_cover_total(&prior)
                    || self.pat_fully_subsumed_by_prior(&prior_pats, &arm.pat);
                if unreachable && arm.span != Span::default() {
                    self.diags.push(Diag::new(
                        "W0127",
                        "该分支不可达：已被前面的模式完全覆盖",
                        arm.span,
                    ));
                }
                if arm.guard.is_none() {
                    self.json_cover_add(&mut prior, &arm.pat);
                    prior_pats.push(&arm.pat);
                }
            }
            let mut missing: Vec<String> = Vec::new();
            if !prior.wildcard {
                for (vn, _) in &info.variants {
                    let miss = match vn.as_str() {
                        "Null" => (!prior.null).then(|| "`Json::Null`".to_string()),
                        "Bool" => match (prior.bool_true, prior.bool_false) {
                            (true, true) => None,
                            (false, false) => Some("`Json::Bool`".to_string()),
                            (true, false) => Some("`Json::Bool(false)`".to_string()),
                            (false, true) => Some("`Json::Bool(true)`".to_string()),
                        },
                        "Number" => (!prior.number).then(|| "`Json::Number`".to_string()),
                        "Str" => (!prior.string).then(|| "`Json::Str`".to_string()),
                        "Array" => {
                            (!Self::json_array_covered(&prior)).then(|| "`Json::Array`".to_string())
                        }
                        "Object" => (!Self::json_object_covered(&prior))
                            .then(|| "`Json::Object`".to_string()),
                        _ => (!prior.wildcard).then(|| format!("`Json::{vn}`")),
                    };
                    if let Some(m) = miss {
                        missing.push(m);
                    }
                }
            }
            if !missing.is_empty() {
                let list = missing.join("、");
                self.err(
                    "LX0237",
                    format!(
                        "`match` 没有覆盖所有情况，缺少 {list}；不需要处理的分支可以写 `_ => {{ }}`"
                    ),
                );
            }
            return;
        }

        let mut covered: Vec<String> = Vec::new();
        for arm in arms {
            // 带守卫的分支不保证命中，保守地不算覆盖
            if arm.guard.is_some() {
                continue;
            }
            match Self::pat_covers_variants(&arm.pat, false) {
                None => return,
                Some(mut v) => covered.append(&mut v),
            }
        }
        let missing: Vec<String> = info
            .variants
            .iter()
            .map(|(n, _)| n.clone())
            .filter(|n| !covered.iter().any(|c| c == n))
            .collect();
        if !missing.is_empty() {
            let list = missing
                .iter()
                .map(|n| format!("`{name}::{n}`"))
                .collect::<Vec<_>>()
                .join("、");
            self.err(
                "LX0237",
                format!(
                    "`match` 没有覆盖所有情况，缺少 {list}；不需要处理的分支可以写 `_ => {{ }}`"
                ),
            );
        }
    }

    /// 具名变体模式（`E::V { … }` 或短写 `V { … }`）的目标枚举与变体名。
    ///
    /// 短写的枚举名直接取被匹配值类型本身——纯类型驱动，不去全局猜名字。
    /// 普通结构体名优先：`self.structs` 里能查到就按结构体模式走（那里还会校验
    /// 被匹配值确实是该结构体），查不到才落到这里当变体。
    fn struct_pat_variant_target(&self, path: &Path, dty: &Ty) -> Option<(String, String)> {
        let vname = path.last().cloned().unwrap_or_default();
        if path.len() >= 2 {
            return Some((path[path.len() - 2].clone(), vname));
        }
        match dty {
            Ty::Named { name: tn, .. } if self.enum_key_of(tn).is_some() => {
                Some((tn.clone(), vname))
            }
            _ => None,
        }
    }

    /// 结构体模式：字段名对齐；不带 `..` 时必须写全所有字段
    fn bind_struct_pat(
        &mut self,
        path: &Path,
        fields: &[(String, Pat)],
        rest: bool,
        ty: &Ty,
        mutable: bool,
        borrowed: bool,
    ) {
        let name = path.last().cloned().unwrap_or_default();
        let dty = strip_ref(ty);
        let was_borrowed = matches!(ty, Ty::Ref { .. }) || borrowed;
        // 字段表：普通 struct，或枚举的具名字段变体（`Color::Red { r, g, b }`）
        let fdefs: Vec<(String, Ty)> = if let Some(info) = self.structs.get(&name).cloned() {
            match dty {
                Ty::Named { name: tn, .. } if *tn == name => {}
                Ty::Error => {}
                other => {
                    self.err(
                        "LX0241",
                        format!("结构体模式 `{name}` 不能用于 {}", other.render()),
                    );
                    return;
                }
            }
            info.fields
        } else if let Some((ename, vname)) = self.struct_pat_variant_target(path, &dty) {
            // 短名兜底：`Ordering::Less` 在 core 模块里
            let ekey = self.enum_key_of(&ename);
            match dty {
                Ty::Named { name: tn, .. }
                    if *tn == ename || ekey.as_deref() == Some(tn.as_str()) => {}
                Ty::Error => {}
                other => {
                    self.err(
                        "LX0241",
                        format!("变体模式 `{ename}::{vname}` 不能用于 {}", other.render()),
                    );
                    return;
                }
            }
            match ekey
                .and_then(|k| self.enums.get(&k))
                .map(|i| i.variants.clone())
            {
                Some(vs) => match vs.iter().find(|(n, _)| *n == vname) {
                    Some((_, VarFields::Struct(fs))) => fs.clone(),
                    Some(_) => {
                        self.err("LX0209", format!("`{ename}::{vname}` 没有具名字段载荷"));
                        return;
                    }
                    None => {
                        self.err("LX0209", format!("`{ename}` 没有变体 `{vname}`"));
                        return;
                    }
                },
                None => {
                    self.err("LX0207", format!("未知类型 `{ename}`"));
                    return;
                }
            }
        } else if path.len() < 2 {
            // 短写但被匹配值不是枚举：`V { … }` 既不是结构体名，也取不到枚举名
            if matches!(dty, Ty::Error) {
                return;
            }
            self.err(
                "LX0209",
                format!(
                    "`{name}` 是具名变体短写，需要被匹配值是枚举，实际是 {}",
                    dty.render()
                ),
            );
            return;
        } else {
            self.err("LX0207", format!("未知类型 `{name}`"));
            return;
        };
        let mut used = vec![false; fdefs.len()];
        for (fname, p) in fields {
            match fdefs.iter().enumerate().find(|(_, (n, _))| n == fname) {
                Some((i, (_, fty))) => {
                    used[i] = true;
                    self.bind_pat(p, fty, mutable, was_borrowed);
                }
                None => {
                    self.err("LX0208", format!("`{name}` 没有字段 `{fname}`"));
                }
            }
        }
        if !rest {
            let missing: Vec<&str> = fdefs
                .iter()
                .enumerate()
                .filter(|(i, _)| !used[*i])
                .map(|(_, (n, _))| n.as_str())
                .collect();
            if !missing.is_empty() {
                let list = missing
                    .iter()
                    .map(|m| format!("`{m}`"))
                    .collect::<Vec<_>>()
                    .join("、");
                self.err(
                    "LX0241",
                    format!("结构体模式 `{name}` 缺少字段 {list}；不想逐个处理可在末尾写 `..`"),
                );
            }
        }
    }

    /// 解析 JSON 对象模式的键为字符串；常量键必须是 `str` 类型且初值可编译期求值。
    /// 只读解析常量键（不报诊断），供穷尽性/不可达的覆盖判定使用；
    /// 真正的诊断由 bind_pat 阶段的 resolve_json_pat_key 发。
    fn resolve_json_pat_key_quiet(&self, key: &crate::ast::JsonPatKey) -> Option<String> {
        use crate::ast::JsonPatKey;
        match key {
            JsonPatKey::Str(s) => Some(s.clone()),
            JsonPatKey::Path(path, _) => {
                let k = self.path_keys(path).into_iter().find(|k| {
                    self.const_inits.defs.contains_key(k) && self.consts.contains_key(k)
                })?;
                if !matches!(self.consts.get(&k), Some(Ty::Str)) {
                    return None;
                }
                let def = self.const_inits.defs.get(&k)?;
                let mut stack = Vec::new();
                self.const_inits
                    .eval_str(&def.value, &def.ctx, &mut stack)
                    .ok()
            }
        }
    }

    fn resolve_json_pat_key(&mut self, key: &crate::ast::JsonPatKey) -> Option<String> {
        use crate::ast::JsonPatKey;
        match key {
            JsonPatKey::Str(s) => Some(s.clone()),
            JsonPatKey::Path(path, span) => {
                let found = self
                    .path_keys(path)
                    .into_iter()
                    .find(|k| self.const_inits.defs.contains_key(k) && self.consts.contains_key(k));
                let Some(k) = found else {
                    self.err(
                        "LX0241",
                        format!(
                            "JSON 对象模式的键 `{}` 不是字符串字面量或 str 常量",
                            path.join("::")
                        ),
                    );
                    return None;
                };
                if !matches!(self.consts.get(&k), Some(Ty::Str)) {
                    self.err(
                        "LX0241",
                        format!(
                            "JSON 对象模式的常量键 `{}` 必须是 str 类型",
                            path.join("::")
                        ),
                    );
                    return None;
                }
                let def = self.const_inits.defs.get(&k).cloned();
                let Some(def) = def else { return None };
                let mut stack = Vec::new();
                match self.const_inits.eval_str(&def.value, &def.ctx, &mut stack) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        self.err(
                            "LX0241",
                            format!(
                                "JSON 对象模式的常量键 `{}` 无法在编译期求值为字符串：{msg}",
                                path.join("::")
                            ),
                        );
                        let _ = span;
                        None
                    }
                }
            }
        }
    }

    fn bind_variant_pat(&mut self, path: &Path, fields: Option<&[Pat]>, rest: bool, ty: &Ty) {
        let variant = path.last().cloned().unwrap_or_default();
        // 枚举前缀可以是模块路径（`@m::C::Red`），先折成全路径键。
        //
        // 短写（`Row`）没有前缀，枚举名只能从被匹配值类型取：纯类型驱动，
        // 不做「全局变体名索引」那套猜测（对齐 MoonBit 的
        // 「when `tree` has a known type」——lx 没有构造子进作用域的机制，
        // 建全局索引还要处理跨模块同名歧义，收益不值）。
        let enum_name = if path.len() < 2 {
            let dty = strip_ref(ty);
            if matches!(dty, Ty::Error) {
                return;
            }
            let Ty::Named { name: tn, .. } = &dty else {
                self.err(
                    "LX0209",
                    format!(
                        "`{variant}` 是变体短写，需要被匹配值是枚举，实际是 {}",
                        dty.render()
                    ),
                );
                return;
            };
            match self.enum_key_of(tn) {
                Some(k) => k,
                None => {
                    self.err(
                        "LX0209",
                        format!(
                            "`{variant}` 是变体短写，但被匹配值类型 {} 不是枚举",
                            dty.render()
                        ),
                    );
                    return;
                }
            }
        } else {
            self.path_keys(&path[..path.len() - 1])
                .into_iter()
                .find(|k| self.enums.contains_key(k))
                .or_else(|| self.enum_key_of(&path[path.len() - 2]))
                .unwrap_or_else(|| path[path.len() - 2].clone())
        };
        if enum_name.contains("::") {
            let span = self.cur_span;
            if !self.require_visible(&enum_name, span, "类型") {
                return;
            }
        }
        let info = match self.enums.get(&enum_name) {
            Some(i) => i.clone(),
            None => {
                self.err("LX0207", format!("未知类型 `{enum_name}`"));
                return;
            }
        };
        let Some((_, vf)) = info.variants.iter().find(|(n, _)| *n == variant) else {
            self.err("LX0209", format!("`{enum_name}` 没有变体 `{variant}`"));
            return;
        };
        let field_tys: Vec<Ty> = match vf {
            VarFields::Unit => Vec::new(),
            VarFields::Tuple(ts) => ts.clone(),
            VarFields::Struct(fs) => fs.iter().map(|(_, t)| t.clone()).collect(),
        };
        let pats_len = fields.map(|f| f.len()).unwrap_or(0);
        let bad_arity = if rest {
            pats_len > field_tys.len()
        } else {
            field_tys.len() != pats_len
        };
        if bad_arity {
            self.err(
                "LX0242",
                format!(
                    "变体 `{variant}` 有 {} 个字段，模式里有 {} 个",
                    field_tys.len(),
                    pats_len
                ),
            );
            return;
        }
        let was_borrowed = matches!(ty, Ty::Ref { .. });
        let args = ty_args(ty, &enum_name);
        if let Some(ps) = fields {
            for (p, t) in ps.iter().zip(field_tys.iter()) {
                let t = substitute(&info.generics, &args, t);
                self.bind_pat(p, &t, false, was_borrowed);
            }
        }
    }

    // ---- 表达式 --------------------------------------------------------

    /// `T?` / `Option<T>` 的期望内层类型；其它期望类型原样返回。
    /// 只用于「该表达式不可能自己产出 Option」的位置（数字字面量、元组/数组/结构体字面量、
    /// 内建构造器）——让它们仍按内层类型落字面量/推断泛型，外层再由 `maybe_lift` 包 Some。
    fn value_expected(expected: Option<&Ty>) -> Option<&Ty> {
        match expected {
            Some(Ty::Named { name, args }) if name == "Option" && args.len() == 1 => Some(&args[0]),
            _ => expected,
        }
    }

    /// 在 `self.lowered` 里给表达式挂一个「提升」标记（与调用归一/字段补齐可叠加）。
    fn mark_lift(&mut self, e: &Expr) {
        let key = (e.span.start, e.span.end);
        let prev = self.lowered.remove(&key).map(Box::new);
        self.lowered.insert(key, crate::lower::Lowered::Lift(prev));
    }

    /// 无参数枚举构造靠期望类型补齐实参；实参仍无法确定的泛型 enum 尽早报错。
    fn fix_enum_expected(&mut self, e: &Expr, mut ty: Ty, expected: Option<&Ty>) -> Ty {
        if let (Ty::Named { name, args }, Some(Ty::Named { name: en, args: ea })) = (&ty, expected)
        {
            if args.is_empty() && name == en && !ea.is_empty() {
                ty = Ty::Named {
                    name: name.clone(),
                    args: ea.clone(),
                };
            }
        }
        if let Ty::Named { name, args } = &ty {
            if args.is_empty()
                && name != "Self"
                && self
                    .enums
                    .get(name)
                    .map(|i| !i.generics.is_empty())
                    .unwrap_or(false)
            {
                self.cur_span = e.span;
                if name == "Option" {
                    self.err(
                        "LX0252",
                        "无法推断 `None` 的内层类型，请写出类型标注（如 `let x: i32? = None`）",
                    );
                } else {
                    self.err(
                        "LX0252",
                        format!("无法推断 `{name}` 的泛型实参，请写出类型标注"),
                    );
                }
                ty = Ty::Error;
            }
        }
        ty
    }

    /// 期望类型是 `T?`；如果表达式本身不是 `T?` 而是 `T`，标记提升并返回 `T?`。
    /// 只提升一层：`Option<T>` 不会被自动包成 `Option<Option<T>>`（嵌套要显式 `Some`）。
    fn maybe_lift(&mut self, e: &Expr, ty: Ty, expected: Option<&Ty>) -> Ty {
        let Some(Ty::Named { name: en, args: ea }) = expected else {
            return ty;
        };
        if en != "Option" || ea.len() != 1 {
            return ty;
        }
        let inner = &ea[0];
        if ty.is_error()
            || matches!(ty, Ty::Never)
            || inner.is_error()
            || is_option_ty(&ty)
            || !self.compatible(&ty, inner)
        {
            return ty;
        }
        self.mark_lift(e);
        Ty::Named {
            name: "Option".into(),
            args: ea.clone(),
        }
    }

    fn expr(&mut self, e: &Expr, expected: Option<&Ty>) -> Ty {
        // 诊断定位到子表达式本身，而不是整条语句
        let saved = self.cur_span;
        self.cur_span = e.span;
        let ty = self.expr_inner(e, expected);
        let mut ty = self.fix_enum_expected(e, ty, expected);
        let access_ty = ty.clone();
        if let Some((local, path)) = self.place_path(e) {
            // 经引用访问字段是“重借用”，不是移动句柄；移出非 Copy 字段则不允许。
            // 唯一例外是 §7.1：`drop` 体内允许把 `self` 的静态字段路径 move 成局部量，
            // 此时释放责任随 move 一起转移，glue 会跳过该字段（§7.2）。
            let self_move_in_drop = self.in_drop_body > 0
                && self.lookup_local("self") == Some(local)
                && !path.is_empty()
                && !path.iter().any(|s| s == "[]" || s == "*");
            let through_ref = matches!(self.locals[local].ty, Ty::Ref { .. })
                && !path.is_empty()
                && !self_move_in_drop;
            let kind = if through_ref {
                if !self.class(&access_ty).is_copy()
                    && !access_ty.is_error()
                    && !access_ty.has_param()
                {
                    self.cur_span = e.span;
                    self.err(
                        "LX0217",
                        format!("不能从借用中移出 {} 类型的值", access_ty.render()),
                    );
                }
                AccessKind::Read
            } else if self.class(&access_ty).is_copy() {
                AccessKind::Read
            } else {
                AccessKind::Move
            };
            self.cur_span = e.span;
            self.access(local, path, kind);
        } else if let Some((gkey, _)) = self.global_root_expr(e) {
            self.cur_span = e.span;
            self.check_global_move(&gkey, &access_ty);
        }
        ty = self.maybe_lift(e, ty, expected);
        self.cur_span = saved;
        ty
    }

    /// 只读实参（`println`/`print`/`to_string`）：类型照常推断，但不触发移动；
    /// 位置形式的实参仍要补一次 Read 事件，否则字段移出后再打印不会被
    /// `LX0201`/`E0301` 捕获（§8.5）。
    fn read_arg(&mut self, e: &Expr) -> Ty {
        self.read_arg_expect(e, None)
    }

    /// `read_arg` 的带期望类型版本：比较运算用它——Rust 的
    /// `PartialOrd::lt(&self, &other)` 是借比较，结构体不该被 move 走。
    fn read_arg_expect(&mut self, e: &Expr, expected: Option<&Ty>) -> Ty {
        let saved = self.cur_span;
        let t = self.expr_nc(e, expected);
        if let Some((local, path)) = self.place_path(e) {
            self.cur_span = e.span;
            self.access(local, path, AccessKind::Read);
        }
        self.cur_span = saved;
        t
    }

    fn expr_nc(&mut self, e: &Expr, expected: Option<&Ty>) -> Ty {
        self.cur_span = e.span;
        let ty = self.expr_inner(e, expected);
        let ty = self.fix_enum_expected(e, ty, expected);
        self.maybe_lift(e, ty, expected)
    }

    fn consume(&mut self, e: &Expr) {
        self.cur_span = e.span;
        if let Some((local, path)) = self.place_path(e) {
            self.access(local, path, AccessKind::Move);
        }
    }

    fn json_literal_ty() -> Ty {
        Ty::Named {
            name: "core::json::Json".into(),
            args: Vec::new(),
        }
    }

    fn is_json_ty(t: &Ty) -> bool {
        matches!(t, Ty::Named { name, args } if name == "core::json::Json" && args.is_empty())
    }

    fn check_json_number(&mut self, raw: &str, suffix: Option<&str>, neg: bool, span: Span) {
        if suffix.is_some() {
            self.err_at(
                "LX0338",
                "JSON 数字字面量不能带类型后缀（如 `1i64`）；JSON 数字按原始文本保存，直接写 `1` 即可",
                span,
            );
            return;
        }
        let digits = raw.replace('_', "");
        let text = if neg { format!("-{digits}") } else { digits };
        if !json_number_syntax(&text) {
            self.err_at(
                "LX0338",
                format!(
                    "`{text}` 不是合法的 JSON 数字字面量：JSON 只接受十进制数字，不能有前导零或 `0x`/`0o`/`0b` 前缀"
                ),
                span,
            );
        }
    }

    fn check_json_value(&mut self, e: &Expr) -> Ty {
        let want = Self::json_literal_ty();
        let t = self.expr(e, Some(&want));
        if !t.is_error() && !Self::is_json_ty(&t) {
            self.err_at(
                "LX0338",
                format!(
                    "JSON 字面量里的值必须是 JSON 字面量或 `Json` 值，实际是 {}；变量请先用 `number_i64(...)` / `number_f64(...)` 或 `Json::...` 显式构造",
                    t.render()
                ),
                e.span,
            );
        }
        want
    }

    fn expr_inner(&mut self, e: &Expr, expected: Option<&Ty>) -> Ty {
        if expected.is_some_and(Self::is_json_ty) {
            match &e.kind {
                ExprKind::Int { raw, suffix } => {
                    self.check_json_number(raw, suffix.as_deref(), false, e.span);
                    return Self::json_literal_ty();
                }
                ExprKind::Float { raw, suffix } => {
                    self.check_json_number(raw, suffix.as_deref(), false, e.span);
                    return Self::json_literal_ty();
                }
                ExprKind::Str(_) | ExprKind::Bool(_) => return Self::json_literal_ty(),
                ExprKind::Path(p) if self.is_null_path(p, e.span) => {
                    return Self::json_literal_ty();
                }
                ExprKind::Unary {
                    op: UnOp::Neg,
                    expr: inner,
                } => {
                    if let ExprKind::Int { raw, suffix } = &inner.kind {
                        self.check_json_number(raw, suffix.as_deref(), true, e.span);
                        return Self::json_literal_ty();
                    }
                    if let ExprKind::Float { raw, suffix } = &inner.kind {
                        self.check_json_number(raw, suffix.as_deref(), true, e.span);
                        return Self::json_literal_ty();
                    }
                }
                ExprKind::Array(items) => {
                    for it in items {
                        self.check_json_value(it);
                    }
                    return Self::json_literal_ty();
                }
                ExprKind::JsonObject(fields) => {
                    for (_, v) in fields {
                        self.check_json_value(v);
                    }
                    return Self::json_literal_ty();
                }
                ExprKind::Block(b) if b.stmts.is_empty() => return Self::json_literal_ty(),
                _ => {}
            }
        }
        match &e.kind {
            ExprKind::Int { raw, suffix } => {
                let expected = Self::value_expected(expected);
                let kind =
                    suffix
                        .as_deref()
                        .and_then(IntTy::from_name)
                        .or_else(|| match expected {
                            Some(Ty::Int(k)) => Some(*k),
                            _ => None,
                        });
                // 无后缀整数字面量遇到浮点上下文（`1 + 2.5`、`f(1)` 而 `f` 收 `f64`）
                // 时直接落成浮点：这不是类型转换，只是字面量自己挑表示法。
                if kind.is_none()
                    && let Some(Ty::Float(k)) = expected
                {
                    let neg = self.neg_lit;
                    self.check_int_range(raw, IntTy::I64, neg);
                    return Ty::Float(*k);
                }
                let kind = kind.unwrap_or(IntTy::I32);
                let neg = self.neg_lit;
                self.check_int_range(raw, kind, neg);
                Ty::Int(kind)
            }
            ExprKind::Float { raw, suffix } => {
                let expected = Self::value_expected(expected);
                let kind = match suffix.as_deref() {
                    Some("f32") => FloatTy::F32,
                    Some("f64") => FloatTy::F64,
                    _ => match expected {
                        Some(Ty::Float(k)) => *k,
                        _ => FloatTy::F64,
                    },
                };
                let _ = raw;
                Ty::Float(kind)
            }
            ExprKind::Str(_) => Ty::Str,
            ExprKind::Char(_) => Ty::Char,
            ExprKind::Byte(_) => Ty::Int(IntTy::U8),
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::GenericPath { .. } => {
                self.err(
                    "LX0250",
                    "泛型路径只能用作构造器调用的被调者（如 `RawBuf<f32>::zeroed(4)`）",
                );
                Ty::Error
            }
            ExprKind::Path(p) => {
                if self.is_null_path(p, e.span) {
                    match expected {
                        Some(t @ Ty::Ptr(_)) => return t.clone(),
                        _ => {
                            self.err(
                                "LX0329",
                                "无法推断 `null` 的指针类型，请写类型标注（如 `let p: Ptr<FILE> = null`）或与 `Ptr` 比较",
                            );
                            return Ty::Error;
                        }
                    }
                }
                self.path_value(p)
            }
            ExprKind::SelfExpr => {
                // `self` 是一个真正的局部：`&self` 里它是 `&T`，按值方法里是 `T`。
                // 这里只取类型，不发访问事件——`self` 作为 `self.field` 的前缀时
                // 整体读会与「字段已移出」冲突；精确的访问由外层 `expr()` 按
                // place_path 的完整路径发射（`self` 单独出现时路径为空，即整体读）。
                if let Some(idx) = self.lookup_local("self") {
                    self.locals[idx].ty.clone()
                } else if let Some(t) = &self.self_ty {
                    let saved = self.cur_span;
                    let ty = t.clone();
                    self.consume_self(&ty);
                    self.cur_span = saved;
                    ty
                } else {
                    self.err("LX0243", "`self` 只能出现在方法内");
                    Ty::Error
                }
            }
            ExprKind::Unary { op, expr } => self.unary(*op, expr, Self::value_expected(expected)),
            ExprKind::Binary { .. } => self.binary(e),
            ExprKind::Call {
                callee,
                args,
                labels,
            } => self.call(callee, args, labels, expected),
            ExprKind::Index { base, index } => {
                let b = self.expr_nc(base, None);
                if matches!(b, Ty::Ptr(_)) {
                    self.err(
                        "LX0327",
                        "`Ptr<T>` 是不透明句柄，不能下标访问（P8：v1 只支持持有/传递）",
                    );
                    let _ = self.expr(index, None);
                    return Ty::Error;
                }
                let _ = self.index_expr(&b, index);
                let t = self.index_ty(&b);
                if let Some((local, path)) = self.place_path(e) {
                    self.access(local, path, AccessKind::Read);
                }
                t
            }
            ExprKind::Slice {
                base,
                lo,
                hi,
                inclusive,
            } => {
                let b = self.expr_nc(base, None);
                let _ = inclusive;
                let mut bad_bounds = false;
                if let Some(lo) = lo {
                    let t = self.expr(lo, None);
                    if !t.is_error() && !self.is_int(&t) {
                        self.err("LX0229", "切片下标必须是整数");
                        bad_bounds = true;
                    }
                }
                if let Some(hi) = hi {
                    let t = self.expr(hi, None);
                    if !t.is_error() && !self.is_int(&t) {
                        self.err("LX0229", "切片下标必须是整数");
                        bad_bounds = true;
                    }
                }
                if matches!(b, Ty::Str) {
                    if bad_bounds {
                        return Ty::Error;
                    }
                    return Ty::Str;
                }
                match self.index_ty(&b) {
                    Ty::Error => Ty::Error,
                    t => Ty::Slice(Box::new(t)),
                }
            }
            ExprKind::Field { base, name } => {
                self.lint_await_not_tail(base);
                let b = self.expr_nc(base, None);
                self.field_ty(&b, name)
            }
            ExprKind::OrElse { operand, block } => {
                // `expr or { … }` 是 `match` 的糖：拿到操作数类型后展开成
                // 一棵普通 `match` 再走既有检查（§6.1/§6.2）。这样移动/借用/
                // 分支汇合全部复用 match 的记账，不新增一套。
                // 先探测左侧类型决定按 Result 还是 T? 展开；探测会记录一次
                // 位置访问（例如 `x.flatten()` 会移动 x），若不回滚，展开后的
                // match 再次检查操作数就会误报 LX0201 / 重复诊断。
                let saved_locals = self.locals.clone();
                let saved_accesses = self.accesses.clone();
                let saved_borrows = self.borrows.clone();
                let saved_pending_borrows = self.pending_borrows.clone();
                let saved_pending_captures = self.pending_captures.clone();
                let saved_point = self.point;
                let saved_diags = self.diags.len();
                let saved_refs = self.local_syms.refs.len();
                let t = self.expr_nc(operand, None);
                let base = match &t {
                    Ty::Named { name, .. } if name == "Result" => Some(OrBase::Result),
                    Ty::Named { name, .. } if name == "Option" => Some(OrBase::Option),
                    _ => None,
                };
                let Some(base) = base else {
                    if !matches!(t, Ty::Error) {
                        self.err(
                            "LX0308",
                            format!(
                                "`or` 的左侧必须是 Result 或可选值 `T?`，实际是 {}",
                                t.render()
                            ),
                        );
                    }
                    return Ty::Error;
                };
                self.locals = saved_locals;
                self.accesses = saved_accesses;
                self.borrows = saved_borrows;
                self.pending_borrows = saved_pending_borrows;
                self.pending_captures = saved_pending_captures;
                self.point = saved_point;
                self.diags.truncate(saved_diags);
                self.local_syms.refs.truncate(saved_refs);
                // 把基底交给 lower 阶段直接展开成 match（codegen 不再反推）
                self.lowered.insert(
                    (e.span.start, e.span.end),
                    crate::lower::Lowered::OrBase(base),
                );
                // 先按自然类型检查展开后的 match（返回 `T`），再让外层 `expr`
                // 根据 `expected` 对整个 `or` 做一次单层提升——不能把 `expected`
                // 直接传给 match，否则每条臂会被各自抬成 `T?`，`or` 的结果变成
                // 嵌套且 lowering 会只包在兜底臂上。
                let m = desugar_or((**operand).clone(), block.clone(), base, e.span);
                self.expr(&m, None)
            }
            ExprKind::Catch {
                operand,
                bind,
                block,
            } => {
                // `expr catch (e) { … }`（错误路径设计稿 §4）：panic 边界的值是
                // 「左侧正常产出的值」或「catch 块的值」，两者类型必须一致。
                let before = self.awaits_seen;
                let t = self.expr_nc(operand, None);
                if self.awaits_seen != before {
                    // §4.2 表：帧不进状态机（`longjmp` 出不了 C 栈），左侧一旦
                    // 挂起，左右就分属两个挂起点
                    self.err(
                        "LX0305",
                        "`catch` 的左侧不能跨 `.await`：把 `catch` 收进 `async` 块内部，让左右落在同一个挂起点内",
                    );
                }
                // 绑定与外层重名一律报错，不做静默遮蔽（§4.1 规则 3 的反面：
                // `catch (e)` 的 `e` 是块内新绑定，遮蔽外层只会让读者误会）
                self.scope_locals.push(self.locals.len());
                self.scopes.push(HashMap::new());
                if let Some(name) = bind {
                    if self.lookup_local(name).is_some() {
                        self.err(
                            "LX0312",
                            format!("`catch ({name})` 与外层已有的 `{name}` 重名，换一个绑定名"),
                        );
                    }
                    self.declare_local(name, Ty::Str, false, false, self.cur_span);
                }
                // 左侧发散（`{ return 1 }`）时没有「正常产出的值」可对齐，
                // 整体类型就取 catch 块的类型，不拿 `!` 去要求块尾
                let diverges = matches!(t, Ty::Never);
                let bt = self.block(block, if diverges { None } else { Some(&t) });
                self.scope_locals.pop();
                self.scopes.pop();
                if diverges {
                    bt
                } else {
                    if !self.compatible(&bt, &t) {
                        self.err(
                            "LX0306",
                            format!(
                                "`catch` 块的值类型 {} 与左侧表达式的 {} 不一致",
                                bt.render(),
                                t.render()
                            ),
                        );
                    }
                    t
                }
            }
            ExprKind::Raise(inner) => {
                // P1 占位：语义检查在 P2 实现（类型 !，效应 Raise(E)）。
                let _ = self.expr(inner, None);
                Ty::Never
            }
            ExprKind::Try(inner) => {
                self.try_count += 1;
                let t = self.expr(inner, None);
                match &t {
                    Ty::Named { name, args } if name == "Result" && args.len() == 2 => {
                        if let Ty::Named { name: rn, args: ra } = &self.ret_ty {
                            if rn != "Result" || ra.len() != 2 {
                                self.err(
                                    "LX0224",
                                    format!(
                                        "`?` 只能用于返回 Result 的函数，当前返回 {}",
                                        self.ret_ty.render()
                                    ),
                                );
                            } else if !self.compatible(&args[1], &ra[1]) {
                                self.err(
                                    "LX0211",
                                    format!(
                                        "`?` 的错误值类型 {} 与返回类型 {} 不一致",
                                        args[1].render(),
                                        ra[1].render()
                                    ),
                                );
                            }
                        } else {
                            self.err(
                                "LX0224",
                                format!(
                                    "`?` 只能用于返回 Result 的函数，当前返回 {}",
                                    self.ret_ty.render()
                                ),
                            );
                        }
                        args[0].clone()
                    }
                    Ty::Named { name, args } if name == "Option" && args.len() == 1 => {
                        match &self.ret_ty {
                            Ty::Named {
                                name: rn,
                                args: _ra,
                            } if rn == "Option" && _ra.len() == 1 => {}
                            other => self.err(
                                "LX0224",
                                format!(
                                    "`?` 只能用于返回可选值 `T?` 的函数，当前返回 {}",
                                    other.render()
                                ),
                            ),
                        }
                        args[0].clone()
                    }
                    Ty::Error => Ty::Error,
                    other => {
                        self.err(
                            "LX0224",
                            format!(
                                "`?` 只能用于 Result 或可选值 `T?`，实际是 {}",
                                other.render()
                            ),
                        );
                        Ty::Error
                    }
                }
            }
            ExprKind::Cast { expr, ty } => {
                let gens = self.cur_generics.clone();
                let to = self.lower_ty(ty, &gens, self.cur_span);
                let from = if let ExprKind::Path(p) = &expr.kind {
                    if self.is_null_path(p, expr.span) {
                        if !matches!(to, Ty::Ptr(_) | Ty::Error) {
                            self.err("LX0235", format!("不能从 `null` 转换到 {}", to.render()));
                        }
                        return to;
                    }
                    self.expr(expr, None)
                } else {
                    self.expr(expr, None)
                };
                if !self.castable(&from, &to) {
                    self.err(
                        "LX0235",
                        format!("不能从 {} 转换到 {}", from.render(), to.render()),
                    );
                }
                to
            }
            ExprKind::Tuple(items) => {
                let expected = Self::value_expected(expected);
                let want = match expected {
                    Some(Ty::Tuple(ts)) if ts.len() == items.len() => Some(ts.clone()),
                    _ => None,
                };
                let mut tys = Vec::new();
                for (i, it) in items.iter().enumerate() {
                    let w = want.as_ref().map(|ts| ts[i].clone());
                    tys.push(self.expr(it, w.as_ref()));
                }
                Ty::Tuple(tys)
            }
            ExprKind::Array(items) => {
                let expected = Self::value_expected(expected);
                let want = match expected {
                    Some(Ty::Array(e, n)) if *n == items.len() => Some((**e).clone()),
                    _ => None,
                };
                let mut elem: Option<Ty> = want;
                for it in items {
                    let t = self.expr(it, elem.as_ref());
                    // §16.2 E0401：匿名 Future 不得作为容器元素类型
                    if let Ty::Future(_) = t {
                        self.err(
                            "E0401",
                            "匿名 Future 不得作为容器元素类型（§16.2）：只能在表达式位置 `.await` 消费",
                        );
                    }
                    match &elem {
                        Some(e) => self.eq_or_report(&t, e, "数组元素类型不一致"),
                        None => elem = Some(t),
                    }
                }
                Ty::Array(Box::new(elem.unwrap_or(Ty::Error)), items.len())
            }
            ExprKind::ArrayRepeat { elem, count } => {
                // 标注给了元素类型就传下去：`let b: [u8; 4] = [7; 4]` 的 `7` 应是 u8，
                // 否则初值推断成 i32，和标注不符报 LX0211
                let expected = Self::value_expected(expected);
                let want = match expected {
                    Some(Ty::Array(e, _)) => Some((**e).clone()),
                    _ => None,
                };
                let t = self.expr(elem, want.as_ref());
                let _ = self.expr(count, None);
                // 重复次数必须是编译期整数：C 的区间指示符只吃常量
                let ctx = self.mod_path.clone();
                let n = match self.const_inits.eval(count, &ctx) {
                    Ok(n) if n > 0 => n as usize,
                    Ok(_) => {
                        self.err_at("LX0229", "数组重复次数必须是正整数", count.span);
                        0
                    }
                    Err(msg) => {
                        self.err_at(
                            "LX0229",
                            format!("数组重复次数必须是编译期整数：{msg}"),
                            count.span,
                        );
                        0
                    }
                };
                Ty::Array(Box::new(t), n)
            }
            ExprKind::JsonObject(fields) => {
                for (_, v) in fields {
                    let _ = self.expr(v, None);
                }
                self.err_at(
                    "LX0337",
                    "JSON 对象字面量 `{ ... }` 需要 `Json` 期望类型：请写 `let j: Json = { ... }`，或放在返回/形参/字段为 `Json` 的位置",
                    e.span,
                );
                Ty::Error
            }
            ExprKind::Loop(b) => {
                let saved_loop = std::mem::replace(&mut self.in_loop, true);
                self.break_stack.push(BreakTarget {
                    is_value: true,
                    ty: expected.cloned(),
                });
                // 循环体的尾表达式不作为 loop 的取值，值只来自 `break 值`
                let _ = self.block_nested(b, None);
                let t = self.break_stack.pop().unwrap().ty;
                self.in_loop = saved_loop;
                t.unwrap_or(Ty::Never)
            }
            ExprKind::Block(b) => self.block_nested(b, expected),
            ExprKind::If {
                cond,
                then_block,
                else_,
            } => {
                let c = self.expr(cond, Some(&Ty::Bool));
                self.expect(&c, &Ty::Bool, "`if` 条件必须是 bool");
                // 分支各自独立记账，汇合点再合并：发散的分支（`return` 等）到不了
                // 后面的语句，它移走的值不该在汇合点算「已移出」
                let snap = self.snapshot_moved();
                let t = self.block_nested(then_block, expected);
                let then_noft = self.last_block_no_ft;
                let then_exits = self.last_block_exits_fn;
                let then_state = self.snapshot_moved();
                self.restore_moved(&snap);
                match else_ {
                    Some(e) => {
                        let f = self.expr(e, Some(&t));
                        self.eq_or_report(&f, &t, "`if` 两个分支类型不一致");
                        let else_noft = self.last_block_no_ft;
                        let else_exits = self.last_block_exits_fn;
                        let else_state = self.snapshot_moved();
                        let mut branches: Vec<Vec<Vec<Vec<String>>>> = Vec::new();
                        if !then_noft {
                            branches.push(then_state);
                        }
                        if !else_noft {
                            branches.push(else_state);
                        }
                        self.restore_moved(&snap);
                        self.merge_moved(&snap, &branches);
                        // 整个 `if` 的收尾属性：两边都不落回才不落回；
                        // 两边都退出函数才算「退出函数」（一边 return、一边 break 不算）
                        self.last_block_no_ft = then_noft && else_noft;
                        self.last_block_exits_fn = then_exits && else_exits;
                        t
                    }
                    None => {
                        if !self.compatible(&t, &Ty::Unit) && !matches!(t, Ty::Never) {
                            self.err(
                                "LX0236",
                                format!("`if` 产生 {} 但缺少 `else` 分支", t.render()),
                            );
                        }
                        // 没有 `else`：另一条路径就是快照本身
                        let mut branches: Vec<Vec<Vec<Vec<String>>>> = Vec::new();
                        if !then_noft {
                            branches.push(then_state);
                        }
                        self.restore_moved(&snap);
                        self.merge_moved(&snap, &branches);
                        // 缺 `else` 一定有一条落回路径
                        self.last_block_no_ft = false;
                        self.last_block_exits_fn = false;
                        Ty::Unit
                    }
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                let s = self.expr_nc(scrutinee, None);
                let mut result: Option<Ty> = expected.cloned();
                let snap = self.snapshot_moved();
                let mut branches: Vec<Vec<Vec<Vec<String>>>> = Vec::new();
                let mut all_noft = true;
                let mut all_exits = true;
                for arm in arms {
                    self.scope_locals.push(self.locals.len());
                    self.scopes.push(HashMap::new());
                    let borrowed = matches!(s, Ty::Ref { .. });
                    self.bind_pat(&arm.pat, &s, false, borrowed);
                    if let Some(g) = &arm.guard {
                        let gt = self.expr(g, Some(&Ty::Bool));
                        self.expect(&gt, &Ty::Bool, "模式守卫必须是 bool");
                    }
                    let saved = self.cur_span;
                    self.cur_span = arm_span(arm);
                    let bt = self.expr(&arm.body, result.as_ref());
                    let arm_noft = self.last_block_no_ft;
                    let arm_exits = self.last_block_exits_fn;
                    self.cur_span = saved;
                    match &result {
                        Some(r) => self.eq_or_report(&bt, r, "各分支类型不一致"),
                        None => result = Some(bt),
                    }
                    self.check_unclosed();
                    self.scope_locals.pop();
                    self.scopes.pop();
                    // 每条臂单独记账：不落回的臂（`return` 等）不进汇合
                    if !arm_noft {
                        branches.push(self.snapshot_moved());
                    }
                    all_noft = all_noft && arm_noft;
                    all_exits = all_exits && arm_exits;
                    self.restore_moved(&snap);
                }
                self.merge_moved(&snap, &branches);
                self.last_block_no_ft = all_noft;
                self.last_block_exits_fn = all_exits;
                self.check_match_exhaustive(&s, arms);
                result.unwrap_or(Ty::Unit)
            }
            ExprKind::Closure { params, ret, body } => {
                self.check_closure(params, ret.as_ref(), body, expected)
            }
            ExprKind::Spawn { body } => {
                // §16.6：spawn 只能写在 task_group 块内（E0410）——块是唯一的
                // 并发收束方式，不允许游离任务
                if self.task_group_depth == 0 {
                    self.err(
                        "E0410",
                        "`spawn` 只能出现在 `task_group` 块内（§16.6：块是唯一的并发收束方式）",
                    );
                }
                // body 恒为 0 参闭包（parser 产出）。复用闭包检查拿类型与捕获集合；
                // 捕获值必须 share（E0502）——任务可能被 work stealing 搬移。
                let ExprKind::Closure {
                    params,
                    ret,
                    body: cb,
                } = &body.kind
                else {
                    self.err("LX0290", "`spawn` 的对象必须是表达式");
                    return Ty::Error;
                };
                self.task_body_depth += 1;
                self.task_kind_stack.push(0);
                let task_ty = self.check_closure(params, ret.as_ref(), cb, None);
                self.task_kind_stack.pop();
                self.task_body_depth -= 1;
                let ret_ty = match &task_ty {
                    Ty::Fn { ret, .. } => (**ret).clone(),
                    _ => Ty::Error,
                };
                let caps = self.pending_captures.clone();
                for (idx, mutate) in &caps {
                    let cty = self.locals[*idx].ty.clone();
                    let name = self.local_name(*idx);
                    if *mutate {
                        self.err_at(
                            "E0502",
                            format!(
                                "spawn 捕获了可变绑定 `{}`：任务可能被 work stealing 搬移，可变捕获 v0 不支持，请先复制成独立副本",
                                name.unwrap_or_else(|| "?".into())
                            ),
                            self.cur_span,
                        );
                        continue;
                    }
                    if !cty.is_error() && !self.is_share(&cty) {
                        self.require_share_pool(&cty, name, self.cur_span);
                    }
                }
                // §17.3：任务值（结果）也要能跨线程传递——结果类型不 share 报
                // E0504（与 E0502 分开报：E0502 改捕获，E0504 改结果类型）
                if !ret_ty.is_error() && !self.is_share(&ret_ty) {
                    self.push_share_diag(
                        "E0504",
                        &ret_ty,
                        format!(
                            "spawn 的结果类型 `{}` 不是 `share`，任务结果无法随句柄跨线程传递（§17.3）",
                            ret_ty.render()
                        ),
                        self.cur_span,
                    );
                }
                Ty::Named {
                    name: "TaskHandle".into(),
                    args: vec![ret_ty],
                }
            }
            ExprKind::SpawnBlocking { body } => {
                // §17.5：spawn_blocking 提交阻塞池。与 spawn 同一条捕获/结果
                // 检查（E0502/E0504），但不要求在 task_group 块内——游离句柄
                // 的释放路径是 ensure_wait（同步语义兜底），也不适用 E0411。
                // drop 内出现报 E0210（drop 禁止 spawn，§2.3 第 1 条）。
                if self.in_drop_body > 0 {
                    self.err(
                        "E0210",
                        "`drop` 内不得 spawn_blocking（§2.3 第 1 条：drop 禁止 spawn）",
                    );
                }
                let ExprKind::Closure {
                    params,
                    ret,
                    body: cb,
                } = &body.kind
                else {
                    self.err("LX0290", "`spawn_blocking` 的对象必须是表达式");
                    return Ty::Error;
                };
                self.task_body_depth += 1;
                self.task_kind_stack.push(2);
                let task_ty = self.check_closure(params, ret.as_ref(), cb, None);
                self.task_kind_stack.pop();
                self.task_body_depth -= 1;
                let ret_ty = match &task_ty {
                    Ty::Fn { ret, .. } => (**ret).clone(),
                    _ => Ty::Error,
                };
                let caps = self.pending_captures.clone();
                for (idx, mutate) in &caps {
                    let cty = self.locals[*idx].ty.clone();
                    let name = self.local_name(*idx);
                    if *mutate {
                        self.err_at(
                            "E0502",
                            format!(
                                "spawn_blocking 捕获了可变绑定 `{}`：任务跑在阻塞池线程上，可变捕获 v0 不支持，请先复制成独立副本",
                                name.unwrap_or_else(|| "?".into())
                            ),
                            self.cur_span,
                        );
                        continue;
                    }
                    if !cty.is_error() && !self.is_share(&cty) {
                        self.require_share_pool(&cty, name, self.cur_span);
                    }
                }
                // §17.5：闭包必须 share；结果类型同理（E0504）
                if !ret_ty.is_error() && !self.is_share(&ret_ty) {
                    self.push_share_diag(
                        "E0504",
                        &ret_ty,
                        format!(
                            "spawn_blocking 的结果类型 `{}` 不是 `share`，任务结果无法随句柄跨线程传递（§17.5）",
                            ret_ty.render()
                        ),
                        self.cur_span,
                    );
                }
                Ty::Named {
                    name: "TaskHandle".into(),
                    args: vec![ret_ty],
                }
            }
            ExprKind::TaskGroup { body } => {
                // §16.6：task_group 块——并发度由块内 spawn 次数决定，块退出
                // 时等待全部未完成子任务完成（结构化并发）
                self.task_group_depth += 1;
                // §16.3：语句位置的组体展平进外层状态机，其顶层语句与函数体
                // 顶层同级（不增 nest_depth）；组嵌在控制流块里时 nest_depth
                // 已经 > 0，组内 await 照旧按嵌套位置拦。
                let flat = std::mem::take(&mut self.group_stmt_root);
                let t = if flat {
                    self.block(body, expected)
                } else {
                    self.block_nested(body, expected)
                };
                self.task_group_depth -= 1;
                t
            }
            ExprKind::SpawnThread { body } => {
                // §17.4：body 恒为 0 参闭包（parser 产出）。复用闭包检查拿类型
                // 与捕获集合；捕获值必须 share（E0503，OS 线程无法本地化）。
                let ExprKind::Closure {
                    params,
                    ret,
                    body: cb,
                } = &body.kind
                else {
                    self.err("LX0290", "`spawn_thread` 的块体必须是普通块");
                    return Ty::Error;
                };
                self.task_body_depth += 1;
                self.task_kind_stack.push(1);
                let task_ty = self.check_closure(params, ret.as_ref(), cb, None);
                self.task_kind_stack.pop();
                self.task_body_depth -= 1;
                let ret_ty = match &task_ty {
                    Ty::Fn { ret, .. } => (**ret).clone(),
                    _ => Ty::Error,
                };
                let caps = self.pending_captures.clone();
                for (idx, mutate) in &caps {
                    let cty = self.locals[*idx].ty.clone();
                    let name = self.local_name(*idx);
                    if *mutate {
                        self.err_at(
                            "E0503",
                            format!(
                                "spawn_thread 捕获了可变绑定 `{}`：跨线程可变捕获 v0 不支持，请先复制成独立副本",
                                name.unwrap_or_else(|| "?".into())
                            ),
                            self.cur_span,
                        );
                        continue;
                    }
                    if !cty.is_error() && !self.is_share(&cty) {
                        self.require_share_spawn(&cty, name, self.cur_span);
                    }
                }
                Ty::Named {
                    name: "JoinHandle".into(),
                    args: vec![ret_ty],
                }
            }
            ExprKind::Await { base } => {
                self.awaits_seen += 1;
                // 句柄上的 await：同步阻塞等待（决定 B 偏差），任意上下文合法
                // （M3/M4 已发布语义）。§16.3 E0404 只约束匿名 Future 的 await。
                let bt = self.expr(base, None);
                // 记录挂起点（E0406/E0407 的后检查数据）：只在 async fn 顶层
                // 函数体内记（闭包帧的借用/point 空间独立，v0 不查）
                if self.in_async > 0 && self.frames.is_empty() {
                    self.await_points.push((self.point, self.cur_span));
                }
                match bt {
                    Ty::Named { name, args }
                        if (name == "JoinHandle" || name == "TaskHandle") && args.len() == 1 =>
                    {
                        // M10（§16.3）：`TaskHandle` 在语句位置（let 初始化 /
                        // 表达式语句树根）且不在嵌套块内的 `.await` 是挂起点：
                        // 真挂起、让出 worker，完成方唤醒。其它位置（`println(h.await)`、
                        // `task_group` 块内、嵌套控制流里）仍是 M3/M4 的同步
                        // 阻塞等待（v0 边界，手册 §17.16）。
                        if name == "TaskHandle"
                            && self.await_stmt_site
                            && self.nest_depth == 0
                            && (self.in_async > 0 || self.task_body_depth > 0)
                        {
                            if let Some(caller) = self.cur_async_fn.clone() {
                                self.suspend_edges
                                    .entry(caller)
                                    .or_default()
                                    .push(HANDLE_AWAIT_ORIGIN.to_string());
                            }
                        }
                        args[0].clone()
                    }
                    // §16.3：Future 的 await 只在 async 上下文合法——async fn
                    // 体，或 executor 任务闭包（§17.1 的任务即异步执行单元）
                    Ty::Future(inner) => {
                        if self.in_async == 0 && self.task_body_depth == 0 {
                            self.err(
                                "E0404",
                                "`.await` 只能在 async 上下文（`async fn` 体或 `spawn` / `spawn_blocking` / `spawn_thread` 的任务体）内用于匿名 Future（§16.3）；句柄的同步等待不受此限",
                            );
                            Ty::Error
                        } else {
                            // M7：记录 await 站点（E0408/E0409 后检查数据）与
                            // 调用边（传染分析）。内层 callee 只认 `Path` 形态
                            // 的直接调用（yield_now 内建 / async fn 名）；fn 值
                            // 调用拿不到名字，保守按非挂起处理（§17.17.5 边界）。
                            let callee = match &base.kind {
                                ExprKind::Call { callee, .. } => match &callee.kind {
                                    ExprKind::Path(p) if p.len() == 1 => Some(p[0].clone()),
                                    ExprKind::Path(p) if p.len() == 2 => {
                                        Some(METHOD_AWAIT_ORIGIN.to_string())
                                    }
                                    ExprKind::Field { .. } => Some(METHOD_AWAIT_ORIGIN.to_string()),
                                    _ => None,
                                },
                                _ => None,
                            };
                            if let Some(callee) = callee {
                                if let Some(caller) = self.cur_async_fn.clone() {
                                    self.suspend_edges
                                        .entry(caller)
                                        .or_default()
                                        .push(callee.clone());
                                }
                                self.await_sites.push(AwaitSite {
                                    callee: Some(callee),
                                    stmt_site: self.await_stmt_site,
                                    nested: self.nest_depth > 0,
                                    task_kind: self.task_kind_stack.last().copied(),
                                    span: self.cur_span,
                                });
                            }
                            (*inner).clone()
                        }
                    }
                    Ty::Error => Ty::Error,
                    other => {
                        self.err(
                            "LX0286",
                            format!(
                                "`await` 只能用于 spawn_thread / spawn 的句柄或 async fn 的 Future，实际是 `{}`",
                                other.render()
                            ),
                        );
                        Ty::Error
                    }
                }
            }
            ExprKind::StructLit { path, fields, rest } => self.struct_lit(
                path,
                fields,
                rest.as_deref(),
                Self::value_expected(expected),
            ),
            ExprKind::Range { lo, hi, inclusive } => {
                let _ = inclusive;
                let want = match expected {
                    Some(Ty::Named { name, args }) if name == "Range" && args.len() == 1 => {
                        Some(args[0].clone())
                    }
                    _ => None,
                };
                let mut lt = match lo {
                    Some(l) => self.expr(l, want.as_ref()),
                    None => want.clone().unwrap_or(Ty::Int(IntTy::I32)),
                };
                let ht = match hi {
                    Some(h) => self.expr(h, Some(&lt)),
                    None => lt.clone(),
                };
                // 无后缀整数字面量跟随另一端：`0..v.len()` 里的 `0` 应该是 `usize`
                if lt != ht {
                    if let (Some(l), true) = (lo, is_int_literal(lo.as_deref())) {
                        if matches!(ht, Ty::Int(_)) {
                            self.expr(l, None);
                            lt = ht.clone();
                        }
                    }
                }
                self.eq_or_report(&ht, &lt, "range 两端类型不一致");
                Ty::Named {
                    name: "Range".into(),
                    args: vec![lt],
                }
            }
            ExprKind::Group(inner) => self.expr(inner, expected),
            // DSL 字面量由 `dsl::expand` 在 sema 之前替换掉；走到这里说明展开
            // 阶段没有运行或已报错（诊断由展开阶段给出），按错误类型兜底。
            ExprKind::Dsl { .. } => Ty::Error,
        }
    }

    /// 阶段 3/12/16：校验 C 回调实参——只接受当前可见的顶层 lx fn / extern fn 的裸函数名，
    /// 拒绝闭包字面量、闭包/函数值变量/泛型目标，并要求签名完全一致；
    /// `blocking fn` 与 `async fn` 均可作 C 回调：C 调用方是同步阻塞上下文，适配器同步驱动
    /// async Future 至完成（非挂起直接执行同步体，真挂起用 NULL waker poll 循环）。
    fn check_ffi_callback_arg(&mut self, a: &Expr, want: &Ty) {
        let Ty::Fn {
            params: wparams,
            ret: wret,
            ..
        } = want
        else {
            return;
        };
        // 阶段 4/12：闭包字面量/闭包变量/方法值等符合 `fn(...)` 类型的表达式直接交给
        // 常规实参类型检查（`self.expr(a, Some(p))`）比对签名；顶层 lx fn 额外检查
        // 泛型推断 / async 这类 C 侧无法直接驱动的目标（blocking fn 可直接同步调用）。
        let ExprKind::Path(path) = &a.kind else {
            return;
        };
        if path.len() != 1 || self.lookup_local(&path[0]).is_some() {
            return;
        }
        let name = &path[0];
        let Some(info) = self.fn_of(name).cloned() else {
            // 未知名字由随后 expr 的 LX0206 报告
            return;
        };
        let (params_for_check, ret_for_check) = if info.generics.is_empty() {
            (info.params.clone(), info.ret.clone())
        } else {
            // 阶段 5：泛型顶层函数作 C 回调——用期望的 C 回调签名反推类型实参，
            // 校验约束后再比对实例化后的签名。
            let mut inferred: HashMap<String, Ty> = HashMap::new();
            for (p, w) in info.params.iter().zip(wparams.iter()) {
                unify(p, w, &mut inferred);
            }
            unify(&info.ret, wret, &mut inferred);
            let mut type_args: Vec<Ty> = Vec::new();
            let mut ok = true;
            for g in &info.generics {
                match inferred.get(g) {
                    Some(t) => {
                        if !t.is_error() {
                            if let Some((_, bounds)) = info.bounds.iter().find(|(b, _)| b == g) {
                                for b in bounds {
                                    if !self.satisfies(t, b) {
                                        self.err(
                                            "LX0249",
                                            format!(
                                                "类型 {} 不满足约束 `{}: {}`（泛型回调 `{name}`）",
                                                t.render(),
                                                g,
                                                b
                                            ),
                                        );
                                    }
                                }
                            }
                        }
                        type_args.push(t.clone());
                    }
                    None => {
                        self.err(
                            "LX0323",
                            format!(
                                "无法从 C 回调形参 `{}` 推断泛型函数 `{name}` 的类型参数 `{g}`，请显式包一层非泛型 fn",
                                want.render()
                            ),
                        );
                        ok = false;
                        type_args.push(Ty::Error);
                    }
                }
            }
            if !ok {
                return;
            }
            let ps: Vec<Ty> = info
                .params
                .iter()
                .map(|p| substitute(&info.generics, &type_args, p))
                .collect();
            let r = substitute(&info.generics, &type_args, &info.ret);
            (ps, r)
        };
        let sig_ok = params_for_check.len() == wparams.len()
            && params_for_check
                .iter()
                .zip(wparams.iter())
                .all(|(x, y)| x.render() == y.render())
            && ret_for_check.render() == wret.render();
        if !sig_ok {
            self.err(
                "LX0321",
                format!(
                    "函数 `{name}` 的签名与回调形参 `{}` 不匹配（回调实参必须声明完全一致的形参和返回类型）",
                    want.render()
                ),
            );
        }
    }

    fn consume_self(&mut self, ty: &Ty) {
        if !self.class(ty).is_copy() {
            if let Some(idx) = self.lookup_local("self") {
                self.access(idx, Vec::new(), AccessKind::Move);
            }
        }
    }

    /// 判断一个单段路径是否解析为 FFI 的 `null` 字面量：只当它没有被局部量/
    /// 常量/全局量/函数名遮蔽时成立。
    fn is_null_path(&self, p: &Path, _span: Span) -> bool {
        if p.len() != 1 || p[0] != "null" {
            return false;
        }
        self.lookup_local("null").is_none()
            && self.const_of("null").is_none()
            && self.global_of("null").is_none()
            && !self.fns.contains_key("null")
            && !self.extern_syms.values().any(|v| v.5.ends_with("::null"))
    }

    fn path_value(&mut self, p: &Path) -> Ty {
        if p.len() == 1 {
            let name = &p[0];
            if let Some(idx) = self.lookup_local(name) {
                return self.read_local(idx, false);
            }
            if let Some(t) = self.const_of(name) {
                return t.clone();
            }
            if let Some((t, _)) = self.global_of(name) {
                return t.clone();
            }
            // 内建
            match name.as_str() {
                "print" | "println" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Param("T".into())],
                        ret: Box::new(Ty::Unit),
                    };
                }
                "panic" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str],
                        ret: Box::new(Ty::Never),
                    };
                }
                // §17.x 一次性文件读写 / stdin：失败用 `Result::Err(<消息>)` 回给调用方
                "read_file" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Str, Ty::Str],
                        }),
                    };
                }
                "write_file" | "append_file" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str, Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "read_line" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Named {
                            name: "Option".into(),
                            args: vec![Ty::Str],
                        }),
                    };
                }
                "read_file_or_panic" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str],
                        ret: Box::new(Ty::Str),
                    };
                }
                // 子进程管理（OS 进程，与 spawn/spawn_thread 的任务/线程区分）：
                // spawn_process(cmd, args, capture)；句柄类型 ProcHandle
                // （编译期内建名义类型，用户不可命名），方法 wait/output/kill/close
                // 子进程便利入口：失败直接 panic（消息就是 Err 的文本）
                "spawn_process_or_panic" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Str,
                            Ty::Named {
                                name: "Vec".into(),
                                args: vec![Ty::Str],
                            },
                            Ty::Bool,
                        ],
                        ret: Box::new(Ty::Named {
                            name: "ProcHandle".into(),
                            args: vec![],
                        }),
                    };
                }
                // 句柄消费：wait → 退出码、output → stdout、kill → ()
                "proc_wait" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Named {
                            name: "ProcHandle".into(),
                            args: vec![],
                        }],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I32), Ty::Str],
                        }),
                    };
                }
                "proc_output" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Named {
                            name: "ProcHandle".into(),
                            args: vec![],
                        }],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "proc_kill" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Named {
                            name: "ProcHandle".into(),
                            args: vec![],
                        }],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                // argv 构造：vec_of("a", "b", …) → Vec<str>（参数个数任意，
                // 实参类型由调用点分支逐参校验为 str）
                "vec_of" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Param("T".into())],
                        ret: Box::new(Ty::Named {
                            name: "Vec".into(),
                            args: vec![Ty::Str],
                        }),
                    };
                }
                "spawn_process" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Str,
                            Ty::Named {
                                name: "Vec".into(),
                                args: vec![Ty::Str],
                            },
                            Ty::Bool,
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "ProcHandle".into(),
                                    args: vec![],
                                },
                                Ty::Str,
                            ],
                        }),
                    };
                }
                // L2 异步 TCP 内建（core::net::AsyncTcpStream 包装）：返回
                // Future<Result<_, str>>，由运行时 fd waiter poller 驱动。
                "net_async_connect" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str, Ty::Int(IntTy::I32)],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }))),
                    };
                }
                "net_async_tls_connect" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Str, Ty::Bool],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }))),
                    };
                }
                "net_async_tls_connect_with" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Str, Ty::Bool, Ty::Str, Ty::Str],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }))),
                    };
                }
                "net_async_tls_accept_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }))),
                    };
                }
                "net_async_send_all" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }))),
                    };
                }
                "net_async_recv" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_accept" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }))),
                    };
                }
                // 异步 Unix domain socket 内建（core::net::AsyncUnixStream/Listener 包装）
                "net_async_unix_connect" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }))),
                    };
                }
                "net_async_unix_accept" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }))),
                    };
                }
                // 异步 Unix domain datagram 内建（core::net::AsyncUnixDatagram 包装）
                "net_async_unix_dgram_send" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }))),
                    };
                }
                "net_async_unix_dgram_send_to" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                            Ty::Str,
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }))),
                    };
                }
                "net_async_unix_dgram_recv" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_unix_dgram_recv_from" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Str,
                                ]),
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_unix_recv_cred" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Int(IntTy::I32),
                                    Ty::Int(IntTy::I64),
                                    Ty::Int(IntTy::I64),
                                ]),
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_unix_dgram_recv_cred" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I32),
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Str,
                                    Ty::Int(IntTy::I32),
                                    Ty::Int(IntTy::I64),
                                    Ty::Int(IntTy::I64),
                                ]),
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_unix_send_with_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }))),
                    };
                }
                "net_async_unix_recv_with_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Int(IntTy::I64),
                                ]),
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_unix_dgram_send_with_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }))),
                    };
                }
                "net_async_unix_dgram_send_to_with_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                            Ty::Int(IntTy::I64),
                            Ty::Str,
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }))),
                    };
                }
                "net_async_unix_dgram_recv_with_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I32),
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Str,
                                    Ty::Int(IntTy::I64),
                                ]),
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                // L2 异步 UDP 内建（core::net::AsyncUdpSocket 包装）
                "net_async_udp_bind" | "net_async_udp_connect" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str, Ty::Int(IntTy::I32)],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }))),
                    };
                }
                "net_async_udp_send" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }))),
                    };
                }
                "net_async_udp_send_to" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                            Ty::Str,
                            Ty::Int(IntTy::I32),
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }))),
                    };
                }
                "net_async_udp_recv" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_udp_recv_from" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Str,
                                    Ty::Int(IntTy::I32),
                                ]),
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_recv_until" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Str,
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_recv_exact" | "net_async_recv_all" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_recv_body" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_h2_request" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Str,
                            Ty::Int(IntTy::I32),
                            Ty::Bool,
                            Ty::Str,
                            Ty::Str,
                            Ty::Str,
                            Ty::Str,
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                "net_async_h2_request_unix" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Str,
                            Ty::Str,
                            Ty::Int(IntTy::I32),
                            Ty::Bool,
                            Ty::Str,
                            Ty::Str,
                            Ty::Str,
                            Ty::Str,
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                        ],
                        ret: Box::new(Ty::Future(Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }))),
                    };
                }
                // 同步 TCP 底层原语（core::net::TcpStream 包装）：句柄是 fd 整数，
                // 关闭/超时/收发都返回 Result<_, str>；HTTP 协议层在 core/http.lx。
                "net_connect_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str, Ty::Int(IntTy::I32)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "net_listen_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str, Ty::Int(IntTy::I32)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "net_accept_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                // 文件句柄底层内建（core::file::File 包装）
                "file_open_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str, Ty::Int(IntTy::I32)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "file_read_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "file_write_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "file_close_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                // 路径元数据/目录枚举底层原语（core::file::is_dir/is_file/list_dir 包装）
                "file_kind" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "file_list_dir_names" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Str],
                                },
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "file_mkdir" | "file_remove_file" | "file_remove_dir" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "file_rename" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str, Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "file_metadata" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::I64)],
                                },
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "file_seek_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "file_flush_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                // 同步 Unix domain socket 底层原语（core::net::UnixStream/Listener 包装）
                "net_unix_connect_fd" | "net_unix_listen_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "net_unix_accept_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                // 同步 Unix domain datagram 内建（core::net::UnixDatagram 包装）
                "net_unix_dgram_bind_fd" | "net_unix_dgram_connect_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str, Ty::Int(IntTy::I32)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "net_unix_dgram_unbound_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I32)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "net_unix_dgram_send_fd" | "net_unix_dgram_send_to_fd" => {
                    let mut params = vec![
                        Ty::Int(IntTy::I64),
                        Ty::Ref {
                            mutable: false,
                            inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                        },
                    ];
                    if name == "net_unix_dgram_send_to_fd" {
                        params.push(Ty::Str);
                    }
                    return Ty::Fn {
                        is_mut: false,
                        params,
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_unix_dgram_recv_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "net_unix_dgram_recv_from_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Str,
                                ]),
                                Ty::Str,
                            ],
                        }),
                    };
                }
                // Unix socket 凭据内建（core::net UnixStream/UnixDatagram/Async* 包装）
                "net_unix_peer_credentials" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Int(IntTy::I32),
                                    Ty::Int(IntTy::I64),
                                    Ty::Int(IntTy::I64),
                                ]),
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "net_unix_set_passcred_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I32)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_unix_recv_cred_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Int(IntTy::I32),
                                    Ty::Int(IntTy::I64),
                                    Ty::Int(IntTy::I64),
                                ]),
                                Ty::Str,
                            ],
                        }),
                    };
                }
                // Unix socket SCM_RIGHTS 传递文件描述符内建（core::net 同步方法）
                "net_unix_send_with_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_unix_recv_with_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Int(IntTy::I64),
                                ]),
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "net_unix_dgram_send_with_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_unix_dgram_send_to_with_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                            Ty::Int(IntTy::I64),
                            Ty::Str,
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_unix_dgram_recv_with_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I32),
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Str,
                                    Ty::Int(IntTy::I64),
                                ]),
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "net_unix_dgram_recv_cred_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I32),
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Str,
                                    Ty::Int(IntTy::I32),
                                    Ty::Int(IntTy::I64),
                                    Ty::Int(IntTy::I64),
                                ]),
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "net_local_port_fd" | "net_peer_port_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I32), Ty::Str],
                        }),
                    };
                }
                // §6.3：关闭 HTTP/2 连接池（0 参数，返回本次关闭的连接数）
                "net_h2_close_all" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Int(IntTy::I32)),
                    };
                }
                // §6.3：HTTP/1.1 连接池（kind 0=同步 TcpStream / 1=异步 AsyncTcpStream）；
                // 句柄为池条目指针，untrack 把 fd/tls 交给调用方收养、只释放条目结构
                "net_http_pool_take" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Str,
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Int(IntTy::I64)),
                    };
                }
                "net_http_pool_put" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Str,
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Int(IntTy::I64)),
                    };
                }
                "net_http_pool_fd" | "net_http_pool_tls" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Int(IntTy::I64)),
                    };
                }
                "net_http_pool_untrack" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Unit),
                    };
                }
                "net_http_pool_close_all" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Int(IntTy::I32)),
                    };
                }
                "net_send_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_recv_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }),
                    };
                }
                // 同步 UDP 底层原语（core::net::UdpSocket 包装）
                "net_udp_option_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Str,
                            Ty::Str,
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_udp_bind_fd" | "net_udp_connect_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str, Ty::Int(IntTy::I32)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "net_udp_send_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_udp_send_to_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                            Ty::Str,
                            Ty::Int(IntTy::I32),
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_udp_recv_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "net_udp_recv_from_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Tuple(vec![
                                    Ty::Named {
                                        name: "Vec".into(),
                                        args: vec![Ty::Int(IntTy::U8)],
                                    },
                                    Ty::Str,
                                    Ty::Int(IntTy::I32),
                                ]),
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "net_shutdown_fd" | "net_close_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_set_timeout_fd" | "net_set_nodelay_fd" | "net_set_keepalive_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_tls_start_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "net_tls_start_fd_with" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Str, Ty::Str, Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "net_tls_ctx_new" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str, Ty::Str, Ty::Int(IntTy::I64), Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "net_tls_ctx_add_alpn" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_tls_peer_subject" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Str, Ty::Str],
                        }),
                    };
                }
                "net_tls_alpn_selected" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Str),
                    };
                }
                "net_tls_ctx_close" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_tls_accept_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                            Ty::Int(IntTy::I64),
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Int(IntTy::I64), Ty::Str],
                        }),
                    };
                }
                "net_tls_send_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Int(IntTy::I64),
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Slice(Box::new(Ty::Int(IntTy::U8)))),
                            },
                        ],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "net_tls_recv_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![
                                Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Int(IntTy::U8)],
                                },
                                Ty::Str,
                            ],
                        }),
                    };
                }
                "net_tls_shutdown_fd" | "net_tls_close_fd" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Named {
                            name: "Result".into(),
                            args: vec![Ty::Unit, Ty::Str],
                        }),
                    };
                }
                "assert" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Bool],
                        ret: Box::new(Ty::Unit),
                    };
                }
                // 内部原语：core `Vec<str>::join` 的单分配实现入口；不进参考手册。
                "_lx_join_parts" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![
                            Ty::Ref {
                                mutable: false,
                                inner: Box::new(Ty::Named {
                                    name: "Vec".into(),
                                    args: vec![Ty::Str],
                                }),
                            },
                            Ty::Str,
                        ],
                        ret: Box::new(Ty::Str),
                    };
                }
                "assert_eq" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Param("T".into()), Ty::Param("T".into())],
                        ret: Box::new(Ty::Unit),
                    };
                }
                // 系统接口：环境变量。缺键返回 `Option::None`，空值是合法值
                // （`Some("")`）——宁可让调用方显式 `unwrap_or`，也不给默认值，
                // 与 `Map::get` / `Vec::remove` 的「缺了就 None」口径一致。
                "env" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str],
                        ret: Box::new(Ty::Named {
                            name: "Option".into(),
                            args: vec![Ty::Str],
                        }),
                    };
                }
                // 写入侧：成功返回 true（名字为空、含 `=`，或平台拒绝时 false）
                "set_env" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Str, Ty::Str],
                        ret: Box::new(Ty::Bool),
                    };
                }
                // 标准库广度：伪随机数。状态是线程私有的（不进 GC、不抢全局锁），
                // `rand_range` 半开 `[lo, hi)` 与 `0..n` 一致，`seed` 让序列可复现。
                "random" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Int(IntTy::I64)),
                    };
                }
                "rand_range" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64), Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Int(IntTy::I64)),
                    };
                }
                "seed" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Unit),
                    };
                }
                // 标准库广度：命令行参数。`args()` 只给用户参数（不含程序名），
                // 空参启动时是空 `Vec`；测试驱动下恒为空表。
                "args" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Named {
                            name: "Vec".into(),
                            args: vec![Ty::Str],
                        }),
                    };
                }
                // 标准库广度：墙钟。`unix_sec`/`unix_ms` 是 UTC epoch（受系统调时
                // 影响），`utc_iso` 把 epoch 秒排成 `YYYY-MM-DDTHH:MM:SSZ`；
                // `monotonic_ms` 是单调时钟读数，只给算间隔用，别拿墙钟算超时。
                "unix_sec" | "unix_ms" | "monotonic_ms" | "monotonic_ns" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Int(IntTy::I64)),
                    };
                }
                "utc_iso" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I64)],
                        ret: Box::new(Ty::Str),
                    };
                }
                // FFI 稿 P11：读取本线程 errno（不做隐式捕获，失败后显式调）
                "last_error" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Int(IntTy::I32)),
                    };
                }
                // §9.3：清理报告的读取接口（读当前函数的报告）；
                // `cleanup_spill` 是写入侧（§9.4 堆收集），并入后无返回值
                "cleanup_total" | "cleanup_failures" | "cleanup_overflow" | "cleanup_spilled" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Int(IntTy::I32)),
                    };
                }
                // §17.7：协作式取消检查点——任务体内读当前任务的取消标志，
                // task_group 块体内读组级标志，其它位置恒为 false
                "check_cancelled" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Bool),
                    };
                }
                // f32/RawBuf 设计 P8=B：分配计数观测——需 LX_ALLOC_STATS=1 开启，
                // 未开启返回 -1。
                "alloc_count" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Int(IntTy::I64)),
                    };
                }
                // §17.20：计时器观测（调试用）——当前已注册、尚未触发或取消的计时器数。
                "pending_timers" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Int(IntTy::I64)),
                    };
                }
                // §17.5：池归属观测（调试用）——当前线程是否阻塞池 worker。
                "on_blocking_pool" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Bool),
                    };
                }
                "cleanup_spill" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Unit),
                    };
                }
                "cleanup_detail" | "cleanup_spilled_detail" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Int(IntTy::I32)],
                        ret: Box::new(Ty::Str),
                    };
                }
                "cleanup_panic" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![],
                        ret: Box::new(Ty::Str),
                    };
                }
                // §10.4：从保护边界句柄（任务 / 线程）上读回该边界的报告。
                // 参数是 `&T`：只读，不夺走句柄（否则调用一次就 move 了）
                "cleanup_task_total" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Ref {
                            mutable: false,
                            inner: Box::new(Ty::Param("T".into())),
                        }],
                        ret: Box::new(Ty::Int(IntTy::I32)),
                    };
                }
                "cleanup_task_cancelled" | "cleanup_task_panic" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Ref {
                            mutable: false,
                            inner: Box::new(Ty::Param("T".into())),
                        }],
                        ret: Box::new(Ty::Bool),
                    };
                }
                "to_string" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Param("T".into())],
                        ret: Box::new(Ty::Str),
                    };
                }
                // benchmark 地基：黑盒屏障，恒等返回实参（类型即实参类型）
                "black_box" => {
                    return Ty::Fn {
                        is_mut: false,
                        params: vec![Ty::Param("T".into())],
                        ret: Box::new(Ty::Param("T".into())),
                    };
                }
                _ => {}
            }
            if let Some(f) = self.fn_of(name) {
                return Ty::Fn {
                    is_mut: false,
                    params: f.params.clone(),
                    ret: Box::new(f.ret.clone()),
                };
            }
            self.err("LX0206", format!("未定义的名字 `{name}`"));
            return Ty::Error;
        }
        // 绝对/相对路径直接指向函数、常量或全局变量：`@a::b::f`、`self::f`、`super::g`
        if let Some(key) = self.resolve_path(p) {
            let span = self.cur_span;
            if !self.require_visible(&key, span, "项") {
                return Ty::Error;
            }
            if let Some(f) = self.fns.get(&key) {
                return Ty::Fn {
                    is_mut: false,
                    params: f.params.clone(),
                    ret: Box::new(f.ret.clone()),
                };
            }
            if let Some(t) = self.consts.get(&key) {
                return t.clone();
            }
            if let Some((t, _)) = self.globals.get(&key) {
                return t.clone();
            }
        }
        // Enum::Variant（枚举前缀也可以是模块路径：`@m::C::Blue`）
        let b = &p[p.len() - 1];
        let enum_key = self
            .path_keys(&p[..p.len() - 1])
            .into_iter()
            .find(|k| self.enums.contains_key(k))
            // 短名兜底：`Ordering::Less` 里的 `Ordering` 在 core 模块里
            .or_else(|| self.enum_key_of(&p[p.len() - 2]));
        if let Some(k) = &enum_key {
            let span = self.cur_span;
            if !self.require_visible(k, span, "类型") {
                return Ty::Error;
            }
        }
        let a = match &enum_key {
            Some(k) => k.clone(),
            None => p[p.len() - 2].clone(),
        };
        if let Some(info) = self.enums.get(&a).cloned() {
            if let Some((_, vf)) = info.variants.iter().find(|(n, _)| n == b) {
                match vf {
                    VarFields::Unit => {
                        return Ty::Named {
                            name: a.clone(),
                            args: Vec::new(),
                        };
                    }
                    VarFields::Tuple(ts) => {
                        // 变体构造器：当作函数
                        return Ty::Fn {
                            is_mut: false,
                            params: ts
                                .iter()
                                .map(|t| substitute(&info.generics, &[], t))
                                .collect(),
                            ret: Box::new(Ty::Named {
                                name: a.clone(),
                                args: Vec::new(),
                            }),
                        };
                    }
                    VarFields::Struct(_) => {
                        self.err("LX0234", "结构体变体必须用 `Enum::Variant { .. }` 构造");
                        return Ty::Error;
                    }
                }
            }
            self.err("LX0209", format!("`{a}` 没有变体 `{b}`"));
            return Ty::Error;
        }
        // 退化为按最后一段查函数/常量
        self.path_value(&vec![b.clone()])
    }

    /// 整数字面量必须装进目标宽度：超范围在语义检查阶段就报 `LX0304`，
    /// 不让它潜到 C 的越界初始化（改前 `let m: u32 = 4294967296` 会打成 0，
    /// `let b: u8 = 300` 会打成 300，宽度就是假的）。
    fn check_int_range(&mut self, raw: &str, kind: IntTy, negated: bool) {
        // 无符号类型上的 `-` 已经由 `unary` 报 LX0221，这里不重复报
        if negated && !kind.is_signed() {
            return;
        }
        let Some(mag) = parse_int_literal(raw) else {
            return;
        };
        let v = if negated { -mag } else { mag };
        let (lo, hi) = kind.range();
        if v < lo || v > hi {
            let shown = raw.replace('_', "");
            let sign = if negated { "-" } else { "" };
            self.err(
                "LX0304",
                format!(
                    "整数字面量 `{sign}{shown}` 超出 `{}` 的取值范围（{lo} ~ {hi}）",
                    kind.name()
                ),
            );
        }
    }

    fn unary(&mut self, op: UnOp, e: &Expr, expected: Option<&Ty>) -> Ty {
        match op {
            UnOp::Neg => {
                // 字面量取负要把符号带进范围检查：`i8` 的 `-128` 合法、`-129` 不合法
                let saved = self.neg_lit;
                self.neg_lit = matches!(e.kind, ExprKind::Int { .. });
                let t = self.expr(e, expected);
                self.neg_lit = saved;
                if !(self.is_signed_int(&t) || self.is_float(&t)) {
                    self.err(
                        "LX0221",
                        format!("`-` 只能作用于有符号整数或浮点数，实际是 {}", t.render()),
                    );
                    return Ty::Error;
                }
                t
            }
            UnOp::Not => {
                let t = self.expr(e, Some(&Ty::Bool));
                if !self.compatible(&t, &Ty::Bool) && !self.is_int(&t) {
                    self.err(
                        "LX0221",
                        format!("`!` 只能作用于 bool 或整数，实际是 {}", t.render()),
                    );
                    return Ty::Error;
                }
                t
            }
            UnOp::Ref | UnOp::RefMut => {
                let want_mut = matches!(op, UnOp::RefMut);
                let want_inner = expected.and_then(|t| match t {
                    Ty::Ref { mutable, inner } if *mutable == want_mut => Some((**inner).clone()),
                    _ => None,
                });
                self.borrow_expect(e, want_mut, want_inner.as_ref())
            }
            UnOp::Deref => {
                let t = self.expr_nc(e, None);
                match t {
                    Ty::Ref { inner, .. } => (*inner).clone(),
                    Ty::Ptr(_) => {
                        self.err(
                            "LX0326",
                            format!(
                                "`{}` 是不透明句柄，不能解引用（P8：FFI 指针只做持有/传递）",
                                t.render()
                            ),
                        );
                        Ty::Error
                    }
                    Ty::Error => Ty::Error,
                    other => {
                        self.err(
                            "LX0228",
                            format!("`*` 只能作用于引用，实际是 {}", other.render()),
                        );
                        Ty::Error
                    }
                }
            }
        }
    }

    /// 左结合二元链的迭代求值：把 `((a op b) op c) ...` 的左脊拆成顺序步骤，
    /// 逐级求值并转发结果类型，避免 2000+ 项手写链在 `expr -> binary ->
    /// num_pair` 递归中打爆 1MB CLI 工作线程栈。每步仍按原顺序求值左右操作数
    /// （含字面量跟随、比较只读、逻辑短路前的类型检查与移动/借用访问事件）。
    fn binary(&mut self, root: &Expr) -> Ty {
        struct Step<'a> {
            op: BinOp,
            span: Span,
            lhs_span: Span,
            rhs: &'a Expr,
        }
        let mut steps: Vec<Step> = Vec::new();
        let mut cur = root;
        while let ExprKind::Binary { op, lhs, rhs } = &cur.kind {
            steps.push(Step {
                op: *op,
                span: cur.span,
                lhs_span: lhs.span,
                rhs,
            });
            cur = lhs;
        }
        steps.reverse();
        let base = cur;
        let saved_span = self.cur_span;
        let mut acc: Option<Ty> = None;
        for (i, st) in steps.iter().enumerate() {
            let first = i == 0;
            self.cur_span = st.span;
            let op = st.op;
            use BinOp::*;
            let result: Ty = match op {
                And | Or => {
                    let l = if first {
                        self.expr(base, Some(&Ty::Bool))
                    } else {
                        acc.take().unwrap()
                    };
                    let r = self.expr(st.rhs, Some(&Ty::Bool));
                    self.cur_span = st.span;
                    self.expect(&l, &Ty::Bool, "逻辑运算的操作数必须是 bool");
                    self.expect(&r, &Ty::Bool, "逻辑运算的操作数必须是 bool");
                    Ty::Bool
                }
                Eq | Ne => {
                    let l_is_null = first
                        && matches!(&base.kind, ExprKind::Path(p) if self.is_null_path(p, base.span));
                    let r_is_null = matches!(
                        &st.rhs.kind,
                        ExprKind::Path(p) if self.is_null_path(p, st.rhs.span)
                    );
                    if l_is_null || r_is_null {
                        if l_is_null && r_is_null {
                            self.err(
                                "LX0329",
                                "`null == null` 无法推断指针类型，请写 `Ptr<T>` 变量比较",
                            );
                            Ty::Bool
                        } else {
                            let t = if l_is_null {
                                self.read_arg_expect(st.rhs, None)
                            } else if first {
                                self.read_arg_expect(base, None)
                            } else {
                                acc.take().unwrap()
                            };
                            self.cur_span = st.span;
                            if !matches!(t, Ty::Ptr(_) | Ty::Error) {
                                self.err(
                                    "LX0221",
                                    format!("`null` 只能与 `Ptr<T>` 比较，这里得到 {}", t.render()),
                                );
                            }
                            Ty::Bool
                        }
                    } else {
                        let (l, r) = if first && is_int_literal(Some(base)) {
                            let r = self.read_arg_expect(st.rhs, None);
                            let l = self.read_arg_expect(base, Some(&r));
                            (l, r)
                        } else {
                            let l = if first {
                                self.read_arg_expect(base, None)
                            } else {
                                acc.take().unwrap()
                            };
                            let r = self.read_arg_expect(st.rhs, Some(&l));
                            (l, r)
                        };
                        self.cur_span = st.span;
                        if matches!(l, Ty::Ptr(_)) || matches!(r, Ty::Ptr(_)) {
                            if !self.compatible(&l, &r) {
                                self.err(
                                    "LX0221",
                                    format!(
                                        "比较两边的类型不一致：{} 与 {}",
                                        l.render(),
                                        r.render()
                                    ),
                                );
                            }
                            Ty::Bool
                        } else {
                            let t =
                                self.promote_or_report(&l, &r, st.rhs.span, "比较两边的类型不一致");
                            if !self.comparable(&t) && !self.in_derived_eq_body {
                                self.cur_span = st.lhs_span;
                                self.err(
                                    "LX0244",
                                    format!("{} 没有实现 Eq，不能直接用 `==` 比较", t.render()),
                                );
                            }
                            Ty::Bool
                        }
                    }
                }
                Lt | Le | Gt | Ge => {
                    let (l, r) = if first && is_int_literal(Some(base)) {
                        let r = self.read_arg_expect(st.rhs, None);
                        let l = self.read_arg_expect(base, Some(&r));
                        (l, r)
                    } else {
                        let l = if first {
                            self.read_arg_expect(base, None)
                        } else {
                            acc.take().unwrap()
                        };
                        let r = self.read_arg_expect(st.rhs, Some(&l));
                        (l, r)
                    };
                    self.cur_span = st.span;
                    let t = self.promote_or_report(&l, &r, st.rhs.span, "比较两边的类型不一致");
                    if !(self.is_numeric(&t)
                        || matches!(t, Ty::Char | Ty::Str)
                        || self.satisfies(&t, "Ord"))
                    {
                        self.err(
                            "LX0221",
                            format!(
                                "{} 不能做大小比较{}",
                                t.render(),
                                if matches!(t, Ty::Param(_)) {
                                    "（泛型参数需要写 `T: Ord` 界限）"
                                } else {
                                    ""
                                }
                            ),
                        );
                    }
                    Ty::Bool
                }
                BitAnd | BitOr | BitXor | Shl | Shr => {
                    let l = if first {
                        self.expr(base, None)
                    } else {
                        acc.take().unwrap()
                    };
                    let r = self.expr(st.rhs, None);
                    self.cur_span = st.span;
                    if !self.is_int(&l) || !self.is_int(&r) {
                        self.err("LX0221", "位运算只能作用于整数");
                        Ty::Error
                    } else {
                        l
                    }
                }
                Add | Sub | Mul | Div | Rem => {
                    let (l, r) = if first && is_int_literal(Some(base)) {
                        let r = self.expr(st.rhs, None);
                        let l = self.expr(base, Some(&r));
                        (l, r)
                    } else {
                        let l = if first {
                            self.expr(base, None)
                        } else {
                            acc.take().unwrap()
                        };
                        let r = self.expr(st.rhs, Some(&l));
                        (l, r)
                    };
                    self.cur_span = st.span;
                    if matches!(l, Ty::Ptr(_)) || matches!(r, Ty::Ptr(_)) {
                        self.err(
                            "LX0327",
                            "`Ptr<T>` 是不透明句柄，不能做指针算术（P8：v1 只支持持有/传递，不解引用也不偏移）",
                        );
                        Ty::Error
                    } else if op == Add && matches!(l, Ty::Str) && matches!(r, Ty::Str) {
                        Ty::Str
                    } else if !self.is_numeric(&l) && !self.is_numeric(&r) {
                        self.err("LX0221", format!("算术运算符不能作用于 {}", l.render()));
                        Ty::Error
                    } else {
                        self.promote_or_report(&l, &r, st.rhs.span, "算术运算两边的类型不一致")
                    }
                }
            };
            acc = Some(result);
        }
        self.cur_span = saved_span;
        acc.unwrap_or(Ty::Error)
    }

    fn call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        labels: &[Option<String>],
        expected: Option<&Ty>,
    ) -> Ty {
        // 归一表按调用点 span 索引；此处的 cur_span 就是这次 `Call` 表达式的区间
        // （`expr` 在进入 `expr_inner` 前已设好，callee 求值会改写它，先存下来）。
        let call_span = self.cur_span;
        // `RawBuf<f32>::zeroed(4)` 这类泛型路径构造器
        if let ExprKind::GenericPath {
            path,
            args: ty_args,
        } = &callee.kind
        {
            return self.rawbuf_generic_call(path, ty_args, args, call_span);
        }
        // 内建 `Vec::new()`：类型从上下文期望类型取
        if let ExprKind::Path(p) = &callee.kind {
            if p.len() == 2 && p[0] == "RawBuf" && !self.user_type_named("RawBuf") {
                for a in args {
                    let _ = self.expr(a, None);
                }
                self.err(
                    "LX0392",
                    format!(
                        "`RawBuf::{}` 需要泛型实参（如 `RawBuf<f32>::{}`）",
                        p[1], p[1]
                    ),
                );
                return Ty::Error;
            }
            // 内建 `Box::new(x)`：拥有式堆盒；`Box<dyn Trait>` 由外层 coercion 复用盒指针
            if p.len() == 2 && p[0] == "Box" && p[1] == "new" && !self.user_type_named("Box") {
                if args.len() != 1 {
                    self.err("LX0210", "`Box::new` 需要 1 个参数");
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    return Ty::Error;
                }
                let arg_expected = match Self::value_expected(expected) {
                    Some(Ty::Named { name, args: ts }) if name == "Box" && ts.len() == 1 => {
                        Some(&ts[0])
                    }
                    _ => None,
                };
                let got = self.expr(&args[0], arg_expected);
                if got.is_error() {
                    return Ty::Error;
                }
                if matches!(&got, Ty::Dyn { .. })
                    || matches!(&got, Ty::Named { name, .. } if name == "Box")
                {
                    self.err(
                        "LX0211",
                        "`Box::new` 的参数必须是具体类型（不能重复装箱 trait object 或嵌套 `Box`）",
                    );
                    return Ty::Error;
                }
                if matches!(
                    &got,
                    Ty::Ref { .. } | Ty::Slice(_) | Ty::Array(..) | Ty::Fn { .. }
                ) {
                    self.err(
                        "LX0211",
                        "`Box::new` 暂不支持装箱引用、切片、数组或函数类型",
                    );
                    return Ty::Error;
                }
                return Ty::Named {
                    name: "Box".into(),
                    args: vec![got],
                };
            }
            if p.len() == 2 && p[0] == "Vec" && p[1] == "new" {
                if !args.is_empty() {
                    self.err("LX0210", "`Vec::new` 不接受参数");
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                }
                return match Self::value_expected(expected) {
                    Some(Ty::Named { name, args: ts }) if name == "Vec" && ts.len() == 1 => {
                        Ty::Named {
                            name: "Vec".into(),
                            args: ts.clone(),
                        }
                    }
                    _ => {
                        self.err(
                            "LX0252",
                            "无法推断 `Vec::new()` 的元素类型，请标注变量类型（如 `let v: Vec<i32> = Vec::new()`）",
                        );
                        Ty::Error
                    }
                };
            }
            // 内建 `str::from_chars(cs)`：`chars()` 的逆运算，码点序列编码回 UTF-8 串
            if p.len() == 2 && p[0] == "str" && p[1] == "from_chars" {
                if args.len() != 1 {
                    self.err("LX0210", "`str::from_chars` 需要 1 个参数");
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    return Ty::Str;
                }
                // `chars()` 产出的元素按 C 口径是 `u32`（码点），与 `char` 位模式相同：
                // 两种都收，免得调用点先 collect 再过一道转换。
                let want = Ty::Named {
                    name: "Vec".into(),
                    args: vec![Ty::Char],
                };
                let got = self.expr(&args[0], Some(&want));
                let ok = matches!(&got, Ty::Named { name, args } if name == "Vec" && args.len() == 1 && (args[0] == Ty::Char || args[0] == Ty::Int(IntTy::U32)));
                if !ok {
                    self.eq_or_report(
                        &got,
                        &want,
                        "`str::from_chars` 需要一个 `Vec<char>`（或 `chars()` 产出的 `Vec<u32>`）",
                    );
                }
                return Ty::Str;
            }
            // 内建 `str::from_utf8(bytes)`：严格 UTF-8 校验，非法字节落 None。
            if p.len() == 2 && p[0] == "str" && p[1] == "from_utf8" {
                if args.len() != 1 {
                    self.err("LX0210", "`str::from_utf8` 需要 1 个参数");
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    return Ty::Named {
                        name: "Option".into(),
                        args: vec![Ty::Str],
                    };
                }
                let want = Ty::Named {
                    name: "Vec".into(),
                    args: vec![Ty::Int(IntTy::U8)],
                };
                let got = self.expr(&args[0], Some(&want));
                if !matches!(&got, Ty::Named { name, args } if name == "Vec" && args.len() == 1 && args[0] == Ty::Int(IntTy::U8))
                {
                    self.eq_or_report(&got, &want, "`str::from_utf8` 需要一个 `Vec<u8>`");
                }
                return Ty::Named {
                    name: "Option".into(),
                    args: vec![Ty::Str],
                };
            }
            if p.len() == 2 && p[0] == "Map" && p[1] == "new" {
                if !args.is_empty() {
                    self.err("LX0210", "`Map::new` 不接受参数");
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                }
                return match Self::value_expected(expected) {
                    Some(Ty::Named { name, args: ts }) if name == "Map" && ts.len() == 2 => {
                        Ty::Named {
                            name: "Map".into(),
                            args: ts.clone(),
                        }
                    }
                    _ => {
                        self.err(
                            "LX0252",
                            "无法推断 `Map::new()` 的键值类型，请标注变量类型（如 `let m: Map<i32, str> = Map::new()`）",
                        );
                        Ty::Error
                    }
                };
            }
            if p.len() == 2 && p[0] == "Set" && p[1] == "new" {
                if !args.is_empty() {
                    self.err("LX0210", "`Set::new` 不接受参数");
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                }
                return match Self::value_expected(expected) {
                    Some(Ty::Named { name, args: ts }) if name == "Set" && ts.len() == 1 => {
                        Ty::Named {
                            name: "Set".into(),
                            args: ts.clone(),
                        }
                    }
                    _ => {
                        self.err(
                            "LX0252",
                            "无法推断 `Set::new()` 的元素类型，请标注变量类型（如 `let s: Set<i32> = Set::new()`）",
                        );
                        Ty::Error
                    }
                };
            }
        }
        // 泛型 enum 的变体构造：从实参推断类型实参
        if let ExprKind::Path(p) = &callee.kind {
            // 关联函数调用 `Type::func(...)`：类型路径按当前模块 / use 绑定解析成
            // 规范键（模块内 `P::f`、导入 `P::f`、`@mod::P::f`），再查方法表。
            if p.len() >= 2 {
                let prefix = &p[..p.len() - 1];
                let mname = &p[p.len() - 1];
                let mut keys: Vec<String> = Vec::new();
                if prefix.len() == 1 {
                    keys.push(prefix[0].clone());
                    for k in self.keys_for(&prefix[0]) {
                        if !keys.contains(&k) {
                            keys.push(k);
                        }
                    }
                } else {
                    keys.extend(self.path_keys(prefix));
                }
                for k in keys {
                    if let Some(m) = self.methods.get(&(k, mname.clone())).cloned() {
                        if m.self_kind.is_none() {
                            return self.assoc_call(
                                &prefix.join("::"),
                                mname,
                                &m,
                                args,
                                labels,
                                callee,
                            );
                        }
                    }
                }
            }
            if p.len() == 2 {
                if let Some(m) = self.methods.get(&(p[0].clone(), p[1].clone())).cloned() {
                    if m.self_kind.is_none() {
                        return self.assoc_call(&p[0], &p[1], &m, args, labels, callee);
                    }
                }
                if let Some(info) = self.enums.get(&p[0]).cloned() {
                    if !info.generics.is_empty() {
                        if let Some((_, vf)) =
                            info.variants.iter().find(|(n, _)| *n == p[1]).cloned()
                        {
                            if let VarFields::Tuple(ts) = vf {
                                let mut inferred = HashMap::new();
                                // 先用外层期望类型补齐当前变体载荷推断不到的类型参数，
                                // 例如 `Result::Err("bad")` 的 `T` 只能来自返回类型。
                                if let Some(Ty::Named { name, args: want }) = expected {
                                    if name == &p[0] && want.len() == info.generics.len() {
                                        for (g, t) in info.generics.iter().zip(want.iter()) {
                                            inferred.insert(g.clone(), t.clone());
                                        }
                                    }
                                }
                                // 期望类型已知的类型参数直接替换进载荷提示，
                                // 这样 `Option::Some(Option::None)` 的内层也能推断出实参。
                                let mut hints: Vec<Ty> =
                                    info.generics.iter().map(|g| Ty::Param(g.clone())).collect();
                                if let Some(Ty::Named { name, args: want }) = expected {
                                    if name == &p[0] && want.len() == info.generics.len() {
                                        hints = want.clone();
                                    }
                                }
                                let mut actual = Vec::new();
                                for (a, t) in args.iter().zip(ts.iter()) {
                                    let hint = substitute(&info.generics, &hints, t);
                                    let at = self.expr(a, Some(&hint));
                                    unify(t, &at, &mut inferred);
                                    actual.push((at, t.clone()));
                                }
                                let mut type_args = Vec::new();
                                for gn in &info.generics {
                                    match inferred.get(gn) {
                                        Some(t) => type_args.push(t.clone()),
                                        None => {
                                            self.err(
                                                "LX0252",
                                                format!(
                                                    "无法从变体载荷推断 `{}` 的泛型实参 `{gn}`",
                                                    p[0]
                                                ),
                                            );
                                            type_args.push(Ty::Error);
                                        }
                                    }
                                }
                                for (at, t) in &actual {
                                    let want = substitute(&info.generics, &type_args, t);
                                    self.eq_or_report(at, &want, "变体载荷类型不匹配");
                                }
                                return Ty::Named {
                                    name: p[0].clone(),
                                    args: type_args,
                                };
                            }
                        }
                    }
                }
            }
        }
        // 方法调用：base.name(args)
        if let ExprKind::Field { base, name } = &callee.kind {
            return self.method_call(base, name, args, labels);
        }
        let callee_name = match &callee.kind {
            ExprKind::Path(p) if p.len() == 1 => Some(p[0].clone()),
            _ => None,
        };
        let callee_fn = self.callee_fn_info(callee);
        let callee_display: String = match &callee.kind {
            ExprKind::Path(p) => p.join("::"),
            _ => String::new(),
        };
        if callee_name.as_deref() == Some("len") {
            self.err("LX0260", "不支持 `len(x)` 语法，请改用 `x.len()`");
            for a in args {
                let _ = self.expr_nc(a, None);
            }
            return Ty::Error;
        }
        // FFI 阶段 6：闭包回调保活句柄。
        // `ffi_cb_keep(closure) -> FfiCallback<fn(...): ...>` 把闭包放进运行时保活池并
        // 持有 GC 永久根；句柄可传给 extern fn 的回调形参（C 保存函数指针后仍可调用），
        // 用完后必须用 `ffi_cb_release(handle)` 显式释放。
        if callee_name.as_deref() == Some("ffi_cb_keep") {
            if args.len() != 1 {
                self.err(
                    "LX0210",
                    format!("`ffi_cb_keep` 需要 1 个回调实参，实际给了 {}", args.len()),
                );
                for a in args {
                    let _ = self.expr_nc(a, None);
                }
                return Ty::Error;
            }
            // 顶层泛型/async 函数不能直接保活（无期望签名可推断 / C 无法驱动）；
            // blocking fn 可保活为 C 回调（C 调用方本来就是同步阻塞上下文）。
            if let ExprKind::Path(p) = &args[0].kind
                && p.len() == 1
                && self.lookup_local(&p[0]).is_none()
            {
                if let Some(info) = self.fn_of(&p[0]).cloned() {
                    if !info.generics.is_empty() {
                        self.err(
                            "LX0323",
                            format!(
                                "泛型函数 `{}` 不能直接传给 `ffi_cb_keep`（没有期望签名可供推断），请包一层非泛型 fn 或传入闭包",
                                p[0]
                            ),
                        );
                        return Ty::Error;
                    }
                }
            }
            let at = self.read_arg_expect(&args[0], None);
            if at.is_error() {
                return Ty::Error;
            }
            if !matches!(at, Ty::Fn { .. }) {
                self.err(
                    "LX0332",
                    format!(
                        "`ffi_cb_keep` 需要一个 `fn(...): ...` 回调（顶层函数或闭包），实际给了 {}",
                        at.render()
                    ),
                );
                return Ty::Error;
            }
            return Ty::Named {
                name: "FfiCallback".into(),
                args: vec![at],
            };
        }
        // FFI 阶段 7：取保活回调的 C `void *userdata` 令牌。
        // 令牌非空、同一句柄重复取返回同一地址、不同存活句柄互不相同；随句柄释放失效。
        // 只读句柄，不移动它（随后仍可传给 extern 回调形参或 ffi_cb_release）。
        if callee_name.as_deref() == Some("ffi_cb_userdata") {
            if args.len() != 1 {
                self.err(
                    "LX0210",
                    format!(
                        "`ffi_cb_userdata` 需要 1 个保活回调句柄实参，实际给了 {}",
                        args.len()
                    ),
                );
                for a in args {
                    let _ = self.expr_nc(a, None);
                }
                return Ty::Error;
            }
            let at = self.read_arg_expect(&args[0], None);
            if at.is_error() {
                return Ty::Error;
            }
            if !matches!(&at, Ty::Named { name, .. } if name == "FfiCallback") {
                self.err(
                    "LX0332",
                    format!(
                        "`ffi_cb_userdata` 需要一个 `ffi_cb_keep` 返回的保活回调句柄，实际给了 {}",
                        at.render()
                    ),
                );
                return Ty::Error;
            }
            return Ty::Ptr(Box::new(Ty::Unit));
        }
        if callee_name.as_deref() == Some("ffi_cb_release") {
            if args.len() != 1 {
                self.err(
                    "LX0210",
                    format!(
                        "`ffi_cb_release` 需要 1 个回调句柄实参，实际给了 {}",
                        args.len()
                    ),
                );
                for a in args {
                    let _ = self.expr_nc(a, None);
                }
                return Ty::Unit;
            }
            let at = self.expr(&args[0], None);
            if at.is_error() {
                return Ty::Unit;
            }
            if !matches!(&at, Ty::Named { name, .. } if name == "FfiCallback") {
                self.err(
                    "LX0332",
                    format!(
                        "`ffi_cb_release` 需要一个 `ffi_cb_keep` 返回的保活回调句柄，实际给了 {}",
                        at.render()
                    ),
                );
            }
            return Ty::Unit;
        }
        // M7（§16.3）：`yield_now` 是唯一的内建挂起源——调用产出 `Future<()>`
        // （函数体不执行），`.await` 它让出当前任务（waker 立即重提交）。
        // 不是 fn 值，不能当变量引用。
        if callee_name.as_deref() == Some("yield_now") {
            if !args.is_empty() {
                self.err("LX0210", "`yield_now` 不需要参数");
                for a in args {
                    let _ = self.expr_nc(a, None);
                }
            }
            return Ty::Future(Box::new(Ty::Unit));
        }
        // M8（§16.7）：计时器系挂起源。`sleep(ms)` 产出 `Future<()>`，
        // `deadline_in(ms)` 产出单调时钟的绝对毫秒时刻（v1 用 i64 承载，
        // 不建立 Duration/Deadline 名义类型）。
        if callee_name.as_deref() == Some("sleep") {
            if args.len() != 1 {
                self.err("LX0210", "`sleep` 需要 1 个时长实参（毫秒）");
            }
            for a in args {
                let _ = self.expr_nc(a, None);
            }
            return Ty::Future(Box::new(Ty::Unit));
        }
        if callee_name.as_deref() == Some("deadline_in") {
            if args.len() != 1 {
                self.err("LX0210", "`deadline_in` 需要 1 个时长实参（毫秒）");
            }
            for a in args {
                let _ = self.expr_nc(a, None);
            }
            return Ty::Int(IntTy::I64);
        }
        // M8（§16.7）：超时与竞速组合子。两者都收 Future、返回 Future，因此
        // 结果可继续 `.await`，也可再套一层。
        //   with_timeout(deadline: i64, f: Future<T>) -> Future<Result<T, Timeout>>
        //   race(a: Future<T>, b: Future<T>)            -> Future<T>
        if matches!(callee_name.as_deref(), Some("with_timeout") | Some("race")) {
            let is_timeout = callee_name.as_deref() == Some("with_timeout");
            if args.len() != 2 {
                self.err(
                    "LX0210",
                    if is_timeout {
                        "`with_timeout` 需要 2 个实参：deadline（毫秒时刻）与 Future"
                    } else {
                        "`race` 需要 2 个 Future 实参"
                    },
                );
            }
            let mut tys = Vec::new();
            for a in args {
                tys.push(self.expr_nc(a, None));
            }
            let bad = |c: &mut Self, ty: &Ty, want_future: bool| -> Ty {
                if want_future {
                    c.err(
                        "LX0251",
                        "`with_timeout` 的第二个实参必须是 Future（如 `fetch(url)`）",
                    );
                } else {
                    c.err("LX0251", "`race` 的实参必须是 Future（如 `fetch(url)`）");
                }
                let _ = ty;
                Ty::Error
            };
            if is_timeout {
                if let Some(d) = tys.first().cloned() {
                    self.expect(&d, &Ty::Int(IntTy::I64), "`with_timeout` 的 deadline 实参");
                }
                let inner = match tys.get(1).cloned() {
                    Some(Ty::Future(out)) => *out,
                    Some(Ty::Error) | None => Ty::Error,
                    Some(other) => bad(self, &other, true),
                };
                return Ty::Future(Box::new(Ty::Named {
                    name: "Result".into(),
                    args: vec![
                        inner,
                        Ty::Named {
                            name: "Timeout".into(),
                            args: Vec::new(),
                        },
                    ],
                }));
            }
            let first = match tys.first().cloned() {
                Some(Ty::Future(out)) => *out,
                Some(Ty::Error) | None => Ty::Error,
                Some(other) => bad(self, &other, false),
            };
            let second = match tys.get(1).cloned() {
                Some(Ty::Future(out)) => *out,
                Some(Ty::Error) | None => Ty::Error,
                Some(other) => bad(self, &other, false),
            };
            if !matches!(first, Ty::Error) && !matches!(second, Ty::Error) {
                self.expect(&second, &first, "`race` 两个分支的 Future 输出类型必须一致");
            }
            let out = if matches!(first, Ty::Error) {
                second
            } else {
                first
            };
            return Ty::Future(Box::new(out));
        }
        // Enum::Variant(...) 或普通函数
        let callee_ty = match &callee.kind {
            ExprKind::Path(p) => {
                if p.len() == 1 {
                    if let Some(idx) = self.lookup_local(&p[0]) {
                        self.access(idx, Vec::new(), AccessKind::Read);
                    }
                }
                self.path_value(p)
            }
            _ => self.expr_nc(callee, None),
        };
        // §16.3 E0405：`await` 不是方法，`.await()` 语法非法（先于 callee
        // 求值判——await 臂已把 Future 解成结果类型，走不到 Fn 分支）
        if matches!(callee.kind, ExprKind::Await { .. }) {
            self.err("E0405", "`await` 不是方法，不能加调用括号：请写 `x.await`");
            for a in args {
                let _ = self.expr_nc(a, None);
            }
            return Ty::Error;
        }
        // FFI：判断本次调用是否命中 extern fn，以及各形参的借用/所有权契约
        let ffi_callee: Option<FfiInfo> = match &callee.kind {
            ExprKind::Path(p) if p.len() == 1 => {
                if self.lookup_local(&p[0]).is_none() {
                    self.fn_of(&p[0]).and_then(|f| f.ffi.clone())
                } else {
                    None
                }
            }
            ExprKind::Path(p) => self
                .resolve_path(p)
                .and_then(|k| self.fns.get(&k).and_then(|f| f.ffi.clone())),
            _ => None,
        };
        match callee_ty {
            Ty::Fn {
                is_mut,
                params,
                ret,
            } => {
                // §17.5：blocking fn 的调用点上下文检查——drop 内报 E0214，
                // async 上下文报 E0520（§16 接线后生效；任务体豁免，见
                // task_body_depth）
                if let Some(name) = callee_fn.as_ref().map(|_| callee_display.as_str())
                    && let Some(info) = callee_fn.as_ref()
                {
                    if info.is_blocking && self.in_drop_body > 0 {
                        self.err(
                            "E0214",
                            format!(
                                "`drop` 内不得调用 blocking fn `{name}`（§17.5/§5.5：清理段禁止阻塞）"
                            ),
                        );
                    }
                    // 任务体豁免（spawn / spawn_blocking / spawn_thread 体）：
                    // 任务体就是异步执行单元，里面直接调 blocking fn 是 §17.1
                    // 的既定语义；E0520 只拦「async fn 体里直接同步调用」。
                    if info.is_blocking && self.in_async > 0 && self.task_body_depth == 0 {
                        self.err(
                            "E0520",
                            format!(
                                "async 上下文不得直接调用 blocking fn `{name}`，请改用 `spawn_blocking`（§17.5）"
                            ),
                        );
                    }
                }
                if callee_name.as_deref() == Some("black_box") {
                    if args.len() != 1 {
                        self.err(
                            "LX0210",
                            format!("`black_box` 需要 1 个参数，实际给了 {}", args.len()),
                        );
                        for a in args {
                            let _ = self.expr(a, None);
                        }
                        return Ty::Error;
                    }
                    // 恒等返回：结果类型 = 实参类型（实参按值使用，允许链式套用）
                    return self.expr(&args[0], None);
                }
                if callee_name.as_deref() == Some("to_string") {
                    if args.len() != 1 {
                        self.err("LX0210", "`to_string` 需要 1 个参数");
                        for a in args {
                            let _ = self.expr(a, None);
                        }
                        return Ty::Str;
                    }
                    let at = self.read_arg(&args[0]);
                    if !at.is_error() && !self.satisfies(&at, "Display") {
                        self.err(
                            "LX0247",
                            format!("{} 没有实现 Display，不能插值", at.render()),
                        );
                    }
                    return Ty::Str;
                }
                let is_builtin = match callee_name.as_deref() {
                    Some("print") | Some("println") | Some("vec_of") => true,
                    None => true,
                    _ => false,
                };
                if callee_name.as_deref() == Some("assert_eq") {
                    // 两个实参、类型一致；失败时打印两边值（codegen 走 Display）
                    if args.len() != 2 {
                        self.err(
                            "LX0210",
                            format!("`assert_eq` 需要 2 个参数，实际给了 {}", args.len()),
                        );
                        for a in args {
                            let _ = self.expr(a, None);
                        }
                        return (*ret).clone();
                    }
                    let at = self.expr(&args[0], None);
                    let bt = self.expr(&args[1], Some(&at));
                    self.eq_or_report(&bt, &at, "`assert_eq` 两个实参类型不同");
                    return (*ret).clone();
                }
                // 内建 vec_of("a", "b", …)：任意个 str 实参 → Vec<str>（给
                // spawn_process 这类 argv 构造用；数组字面量不能按值转 Vec）
                if is_builtin && matches!(callee_name.as_deref(), Some("vec_of")) {
                    for a in args {
                        let at = self.read_arg(a);
                        if !at.is_error() && at != Ty::Str {
                            self.err(
                                "LX0211",
                                format!("参数类型不匹配：期望 str，实际 {}", at.render()),
                            );
                        }
                    }
                    return Ty::Named {
                        name: "Vec".into(),
                        args: vec![Ty::Str],
                    };
                }
                if is_builtin && params.len() == 1 && params[0] == Ty::Param("T".into()) {
                    // 内建 print/println：参数个数任意；只读实参，不移动
                    for a in args {
                        let at = self.read_arg(a);
                        // §16.3 E0403：Future 走到这里没被 eq_or_report 拦住
                        if let Ty::Future(inner) = &at {
                            self.err(
                                "E0403",
                                format!(
                                    "此处得到 `Future<Output = {}>`，是否缺少 `.await`？（§16.3：不做隐式自动 await）",
                                    inner.render()
                                ),
                            );
                            continue;
                        }
                        if matches!(callee_name.as_deref(), Some("print") | Some("println"))
                            && !at.is_error()
                            && !self.satisfies(&at, "Display")
                        {
                            let fname = callee_name.as_deref().unwrap_or("print");
                            self.err(
                                "LX0247",
                                format!("{} 没有实现 Display，不能 `{fname}`", at.render()),
                            );
                        }
                    }
                    return (*ret).clone();
                }
                let is_variadic = ffi_callee.as_ref().is_some_and(|fi| fi.is_variadic);
                // 命名实参 + 默认值归一（设计稿 §3、P1=B）：标签排回声明顺序、补齐缺省。
                // 归一后的实参直接走下面的按位置绑定循环，codegen 不必知道命名参数。
                let mut owned_args: Vec<Expr> = args.to_vec();
                let mut pre: Vec<Option<Ty>> = Vec::new();
                let has_label = labels.iter().any(|l| l.is_some());
                let target_info = callee_fn.clone();
                if is_variadic && has_label {
                    self.err(
                        "LX0344",
                        "C 变参函数不支持命名实参：位置实参之后的部分无法按名匹配",
                    );
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    return (*ret).clone();
                }
                if !is_variadic
                    && let Some(info) = target_info.as_ref()
                    && info.param_names.len() == params.len()
                {
                    let shown = if callee_display.is_empty() {
                        "<anonymous>"
                    } else {
                        callee_display.as_str()
                    };
                    let target = format!("函数 `{shown}`");
                    match self.normalize_call(
                        CallMeta {
                            names: &info.param_names,
                            labels: &info.param_labels,
                            defaults: &info.param_defaults,
                            types: &params,
                        },
                        args,
                        labels,
                        callee,
                        call_span,
                        &target,
                    ) {
                        NormOutcome::NotApplicable => {}
                        NormOutcome::Failed => {
                            for a in args {
                                let _ = self.expr(a, None);
                            }
                            return (*ret).clone();
                        }
                        NormOutcome::Done {
                            args: normalized,
                            pre: pre_types,
                            lowered,
                        } => {
                            self.lowered
                                .insert((call_span.start, call_span.end), lowered);
                            owned_args = normalized;
                            pre = pre_types;
                        }
                    }
                } else if has_label {
                    // §4 / P5=B：标签不进函数类型，经函数值调用时无从校验
                    let what = if target_info.is_some() || matches!(callee.kind, ExprKind::Path(_))
                    {
                        "函数值"
                    } else {
                        "非函数名的被调用者"
                    };
                    self.err(
                        "LX0345",
                        format!(
                            "经{what}调用不支持命名实参：标签与默认值只存在于声明上，不在函数类型里；请改用位置实参（默认值不会注入）"
                        ),
                    );
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    return (*ret).clone();
                }
                let args: &[Expr] = &owned_args;
                let arity_ok = if is_variadic {
                    args.len() >= params.len()
                } else {
                    args.len() == params.len()
                };
                if !arity_ok {
                    let msg = if is_variadic {
                        format!("需要至少 {} 个参数，实际给了 {}", params.len(), args.len())
                    } else {
                        format!("需要 {} 个参数，实际给了 {}", params.len(), args.len())
                    };
                    self.err("LX0210", msg);
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    return (*ret).clone();
                }
                let mut actual = Vec::new();
                for (i, (a, p)) in args.iter().zip(params.iter()).enumerate() {
                    self.point += 1;
                    self.fn_end = self.fn_end.max(self.point);
                    // 注入的默认值已在声明处查过类型（`check_param_defaults`），
                    // 这里不再逐参比对，避免把 `T?` 的 None 和字面量宽度重复判一遍。
                    if let Some(t) = pre.get(i).and_then(|t| t.clone()) {
                        actual.push(t);
                        continue;
                    }
                    // 阶段 3：回调实参必须是裸函数名（顶层 lx fn / extern fn），
                    // 闭包与函数值变量拒绝；签名需与回调形参的 fn(...) 完全一致。
                    if ffi_callee
                        .as_ref()
                        .is_some_and(|fi| matches!(fi.kinds.get(i), Some(FfiKind::Callback)))
                    {
                        self.check_ffi_callback_arg(a, p);
                    }
                    // FFI 契约（P10）：borrow 形参只读实参，不把 lx 侧值标成已移动；
                    // owned 形参走常规实参检查——`Ptr<T>` 是 Move 类，传完即失效（LX0201）。
                    let borrowed = ffi_callee.as_ref().is_some_and(|fi| {
                        matches!(
                            fi.kinds.get(i),
                            Some(FfiKind::BorrowStr)
                                | Some(FfiKind::BorrowPtr)
                                | Some(FfiKind::BorrowVec)
                                | Some(FfiKind::BorrowSlice)
                                | Some(FfiKind::BorrowRawBuf)
                        )
                    });
                    let is_cb_param = ffi_callee
                        .as_ref()
                        .is_some_and(|fi| matches!(fi.kinds.get(i), Some(FfiKind::Callback)));
                    // 回调实参（包括阶段 6 的保活回调句柄）只读不移动：C 在本次调用期间
                    // 只借用函数指针，句柄本身仍由 lx 侧持有，调用后用 ffi_cb_release 释放。
                    let at = if borrowed || is_cb_param {
                        self.read_arg_expect(a, Some(p))
                    } else {
                        self.expr(a, Some(p))
                    };
                    if is_cb_param
                        && let Ty::Named { name, args } = &at
                        && name == "FfiCallback"
                        && args.len() == 1
                    {
                        let inner = &args[0];
                        if inner.render() != p.render() {
                            self.err(
                                "LX0321",
                                format!(
                                    "保活回调句柄签名 `{}` 与回调形参 `{}` 不匹配",
                                    inner.render(),
                                    p.render()
                                ),
                            );
                        }
                    } else {
                        self.unit_arg_error(&at, p, Some(a));
                        self.eq_or_report(&at, p, "参数类型不匹配");
                    }
                    actual.push(at);
                }
                if is_variadic {
                    for a in &args[params.len()..] {
                        let at = self.expr(a, None);
                        // FFI 阶段 14：额外实参除标量外，还支持 Ptr<T>（直传 void*）与
                        // str/&str（临时 NUL 终止 const char* 拷贝，调用期间有效）。
                        // FFI 阶段 18：额外实参再放开纯标量 struct（字段白名单同
                        // 阶段 15：标量/Ptr<T>/标量定长数组），C 侧按同布局 struct 用
                        // va_arg(ap, S) 读取。
                        let ok = matches!(
                            at,
                            Ty::Int(_)
                                | Ty::Bool
                                | Ty::Char
                                | Ty::Float(_)
                                | Ty::Ptr(_)
                                | Ty::Error
                        ) || is_str_view(&at)
                            || matches!(
                                &at,
                                Ty::Named { name, args }
                                    if args.is_empty() && self.ffi_scalar_struct_ok(name)
                            )
                            // FFI 阶段 19：函数指针作额外实参（签名白名单同回调形参）。
                            || matches!(
                                &at,
                                Ty::Fn { params: cparams, ret: cret, .. }
                                    if cparams.iter().all(|cp| matches!(
                                        cp,
                                        Ty::Int(_) | Ty::Bool | Ty::Char | Ty::Float(_) | Ty::Ptr(_)
                                    ) || is_str_view(cp)
                                        || matches!(cp, Ty::Named { name, args } if args.is_empty() && self.ffi_scalar_struct_ok(name)))
                                        && (matches!(
                                            cret.as_ref(),
                                            Ty::Unit | Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) | Ty::Ptr(_)
                                        ) || matches!(cret.as_ref(), Ty::Tuple(v) if v.is_empty())
                                            || matches!(cret.as_ref(), Ty::Named { name, args } if args.is_empty() && self.ffi_scalar_struct_ok(name)))
                            );
                        if !ok {
                            if self.ty_contains_rawbuf(&at) {
                                self.err(
                                    "LX0393",
                                    "`RawBuf<T>` 不能作为 C 变参的额外实参：C 变参无法表达 data+len 借用对；请声明为具名形参并标 `#[ffi(borrow = [...])]`"
                                        .to_string(),
                                );
                            } else {
                                self.err(
                                    "LX0331",
                                    format!(
                                        "C 变参 `...` 额外实参只支持标量（整数/bool/char/f32/f64）、`Ptr<T>`、`str`/`&str`、纯标量 struct 与回调函数指针，这里得到 {}",
                                        at.render()
                                    ),
                                );
                            }
                        }
                    }
                }
                // §16.2：调用 async fn 只构造匿名 Future，不执行函数体。
                // 直接递归报 E0402（状态机会包含自身，大小无限）。
                if let Some(info) = callee_fn.as_ref()
                    && info.is_async
                {
                    let name = callee_display.as_str();
                    if self.cur_async_fn.as_deref() == Some(name) {
                        self.err(
                            "E0402",
                            format!(
                                "`async fn {name}` 不允许直接递归（§16.2）：状态机大小无限，请显式装箱（`Box<dyn Future>`）"
                            ),
                        );
                    }
                    return Ty::Future(Box::new(*ret));
                }
                // 泛型函数作值后的调用：`let f = ident; f(6)`——从实参反推类型实参，
                // 更新局部变量类型并回填 `let` 标注，后面的 codegen 才能单态化。
                if let Some(ret) = self.specialize_fn_value_call(callee, &actual) {
                    return ret;
                }
                // 泛型函数：从实参推断类型实参，检查 trait 约束
                if let Some(info) = callee_fn.as_ref() {
                    if !info.generics.is_empty() {
                        return self.check_generic_call(info, &params, &actual, callee, args);
                    }
                }
                if is_mut {
                    // 调用可变闭包：句柄必须是可变位置
                    match self.root_local(callee) {
                        Some(idx) => {
                            self.check_mutable(idx);
                            if let Some(f) = self.frames.last_mut() {
                                if self.locals[idx].decl_depth <= f.base_depth {
                                    let span = self.cur_span;
                                    if let Some(e) = f.captures.iter_mut().find(|(i, _)| *i == idx)
                                    {
                                        e.1 = true;
                                    } else {
                                        f.captures.push((idx, true));
                                    }
                                    if self.locals[idx].captured_span.is_none() {
                                        self.locals[idx].captured_span = Some(span);
                                    }
                                }
                            }
                        }
                        None => self.err("LX0204", "调用 `fn mut` 需要一个可变的闭包变量"),
                    }
                }
                (*ret).clone()
            }
            Ty::Error => {
                for a in args {
                    let _ = self.expr(a, None);
                }
                Ty::Error
            }
            other => {
                self.err("LX0245", format!("{} 不是可调用的函数类型", other.render()));
                for a in args {
                    let _ = self.expr(a, None);
                }
                Ty::Error
            }
        }
    }

    /// 对 `let f = ident` 这种泛型函数值绑定，在 `f(args)` 调用点从实参反推
    /// 泛型实参，把局部类型改成具体 `fn(...)`，并登记 `let` 的类型标注。
    fn specialize_fn_value_call(&mut self, callee: &Expr, actual: &[Ty]) -> Option<Ty> {
        let ExprKind::Path(p) = &callee.kind else {
            return None;
        };
        if p.len() != 1 {
            return None;
        }
        let idx = self.lookup_local(&p[0])?;
        let (generics, let_span) = self.fn_value_generics.get(&idx)?.clone();
        let Ty::Fn {
            is_mut,
            params,
            ret,
        } = self.locals[idx].ty.clone()
        else {
            return None;
        };
        if !params.iter().any(|t| t.has_param()) && !ret.has_param() {
            return None;
        }
        let mut map: HashMap<String, Ty> = HashMap::new();
        for (p, a) in params.iter().zip(actual.iter()) {
            unify(p, a, &mut map);
        }
        let mut type_args = Vec::with_capacity(generics.len());
        for g in &generics {
            match map.get(g) {
                Some(t) => type_args.push(t.clone()),
                None => {
                    let span = self.cur_span;
                    self.fn_value_generics.remove(&idx);
                    self.err_at(
                        "LX0252",
                        format!(
                            "无法从调用实参推断泛型函数值的类型实参 `{g}`；请给变量写明确的 `fn(...)` 类型标注"
                        ),
                        span,
                    );
                    return Some(Ty::Error);
                }
            }
        }
        let new_params: Vec<Ty> = params
            .iter()
            .map(|t| substitute(&generics, &type_args, t))
            .collect();
        let new_ret = substitute(&generics, &type_args, &ret);
        let new_ty = Ty::Fn {
            is_mut,
            params: new_params,
            ret: Box::new(new_ret.clone()),
        };
        self.locals[idx].ty = new_ty.clone();
        self.fn_value_generics.remove(&idx);
        if let Some(ast_ty) = ty_to_ast(&new_ty) {
            self.inferred_let_types.insert(let_span.start, ast_ty);
        }
        Some(new_ret)
    }

    /// 泛型函数调用：推断类型实参、校验 trait 约束、替换返回类型。
    fn check_generic_call(
        &mut self,
        info: &FnInfo,
        params: &[Ty],
        actual: &[Ty],
        callee: &Expr,
        args_ast: &[Expr],
    ) -> Ty {
        let mut inferred: HashMap<String, Ty> = HashMap::new();
        for (p, a) in params.iter().zip(actual.iter()) {
            self.infer_dyn_generic(p, a, &info.generics, &mut inferred);
            unify(p, a, &mut inferred);
        }
        let type_args: Vec<Ty> = info
            .generics
            .iter()
            .map(|g| inferred.get(g).cloned().unwrap_or(Ty::Param(g.clone())))
            .collect();
        self.cur_span = callee.span;
        for (g, bounds) in &info.bounds {
            let Some(t) = inferred.get(g) else { continue };
            if t.is_error() {
                continue;
            }
            for b in bounds {
                if !self.satisfies(t, b) {
                    self.err(
                        "LX0249",
                        format!("类型 {} 不满足约束 `{}: {}`", t.render(), g, b),
                    );
                }
            }
        }
        for (i, (p, a)) in params.iter().zip(actual.iter()).enumerate() {
            let want = self.resolve_projections(substitute(&info.generics, &type_args, p));
            // 无后缀整数实参在泛型实参推断后才确定目标宽度（如 `use_dyn(&l, 4)`
            // 由 `&l` 推出 `T = i64`），允许它落到推断出的整数类型。
            let unsuffixed_int = matches!(
                args_ast.get(i).map(|e| &e.kind),
                Some(ExprKind::Int { suffix: None, .. })
            );
            if !self.compatible(a, &want) && !(unsuffixed_int && matches!(want, Ty::Int(_))) {
                self.err(
                    "LX0211",
                    format!(
                        "参数类型不匹配：期望 {}，实际 {}",
                        want.render(),
                        a.render()
                    ),
                );
            }
        }
        let out = substitute(&info.generics, &type_args, &info.ret);
        self.resolve_projections(out)
    }

    /// 从 `&dyn Trait<T>` 形参与具体实参反推泛型实参：查实参类型已实现的
    /// `Trait<Args>` 实例，把模板里的泛型参数绑定到对应实参。
    fn infer_dyn_generic(
        &self,
        p: &Ty,
        a: &Ty,
        generics: &[String],
        out: &mut HashMap<String, Ty>,
    ) {
        let (p, a) = match (p, a) {
            (Ty::Ref { inner: pi, .. }, Ty::Ref { inner: ai, .. }) => (&**pi, &**ai),
            _ => (p, a),
        };
        let Ty::Dyn { trait_name, .. } = p else {
            return;
        };
        if let Some(members) = self.dyn_members_of(trait_name) {
            for m in members {
                self.infer_dyn_generic_one(&m, a, generics, out);
            }
            return;
        }
        self.infer_dyn_generic_one(trait_name, a, generics, out);
    }

    fn infer_dyn_generic_one(
        &self,
        trait_name: &str,
        a: &Ty,
        generics: &[String],
        out: &mut HashMap<String, Ty>,
    ) {
        let base = self
            .trait_base_of
            .get(trait_name)
            .cloned()
            .unwrap_or_else(|| trait_name.to_string());
        let tmpl_args = self
            .trait_inst_args
            .get(trait_name)
            .cloned()
            .unwrap_or_default();
        if tmpl_args.is_empty() {
            return;
        }
        let actual_args: Option<Vec<Ty>> = match a {
            Ty::Named { name, .. } => self.trait_impl_refs.get(name).and_then(|refs| {
                refs.iter()
                    .find(|(ib, ia)| ib == &base && ia.len() == tmpl_args.len())
                    .map(|(_, ia)| ia.clone())
            }),
            Ty::Dyn {
                trait_name: atr,
                trait_args: aargs,
                parts,
                ..
            } => {
                // 交集源里找同名成员
                if let Some(ms) = self.dyn_members_of(atr) {
                    if let Some((_, margs)) = parts.iter().find(|(k, _)| {
                        let kb = self
                            .trait_base_of
                            .get(k)
                            .map(|s| s.as_str())
                            .unwrap_or(k.as_str());
                        kb == base
                    }) {
                        return self
                            .unify_dyn_generic_args(trait_name, &tmpl_args, margs, generics, out);
                    }
                    if !ms.is_empty() {
                        return;
                    }
                }
                let abase = self
                    .trait_base_of
                    .get(atr)
                    .cloned()
                    .unwrap_or_else(|| atr.split('<').next().unwrap_or(atr).to_string());
                if abase == base && aargs.len() == tmpl_args.len() {
                    Some(aargs.clone())
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(iargs) = actual_args {
            self.unify_dyn_generic_args(trait_name, &tmpl_args, &iargs, generics, out);
        }
    }

    fn unify_dyn_generic_args(
        &self,
        _trait_name: &str,
        tmpl_args: &[Ty],
        iargs: &[Ty],
        generics: &[String],
        out: &mut HashMap<String, Ty>,
    ) {
        for (ta, ia) in tmpl_args.iter().zip(iargs.iter()) {
            if let Ty::Param(n) = ta {
                if generics.contains(n) {
                    out.entry(n.clone()).or_insert_with(|| ia.clone());
                }
            } else {
                unify(ta, ia, out);
            }
        }
    }

    /// 方法调用的统一入口：先跑一遍分派，再看这次调用里有没有「闭包实参改
    /// 接收者」的情况。
    ///
    /// 实参位置的闭包（`v.iter_mut().for_each((x) => { v.push(7) })`）不是
    /// `let` 绑定的值，它的捕获不会进借用登记——等于允许在迭代器/槽位地址
    /// 还活着的时候改容器，`push` 一扩容就是悬垂写。这里按「改过的捕获变量
    /// 算调用期间的一次独占借用」补上检查：只挡写（读不会让地址失效）。
    fn method_call(
        &mut self,
        base: &Expr,
        name: &str,
        args: &[Expr],
        labels: &[Option<String>],
    ) -> Ty {
        self.pending_captures.clear();
        let ty = self.method_call_impl(base, name, args, labels);
        let caps = std::mem::take(&mut self.pending_captures);
        if let Some(root) = self.recv_root_local(base) {
            if caps.iter().any(|(c, mutated)| *c == root && *mutated) {
                self.err(
                    "LX0217",
                    format!(
                        "`{name}` 的闭包不能在调用期间改写接收者本身：它正被借出\u{FF08}迭代器或槽位地址还活着\u{FF0C}扩容/重排会让那个地址失效\u{FF09}"
                    ),
                );
            }
        }
        ty
    }

    fn method_call_impl(
        &mut self,
        base: &Expr,
        name: &str,
        args: &[Expr],
        labels: &[Option<String>],
    ) -> Ty {
        let call_span = self.cur_span;
        // §3.3：禁止手动析构。编译器在作用域退出时自动释放，手动调 `drop()`
        // 会让同一个值被释放两次（§8.5 `E0212`）。
        // `drop` 体内的字段析构由 `walk_drop_block` 单独报，这里跳过避免重复。
        if name == "drop" && self.in_drop_body == 0 {
            self.err(
                "E0212",
                "不得手动调用 `drop()`（§3.3）：作用域退出时会自动释放，手动调用会重复释放；\
                 需要提前释放请改用 `close()`"
                    .to_string(),
            );
        }
        // §6.7：`close()`（含 `defer conn.close()`）视为已完成协议级收尾
        let close_slot = if name == "close" {
            self.place_path(base)
        } else {
            None
        };
        let target = close_slot.filter(|(i, _)| self.locals[*i].must_close);
        if let Some((local, _)) = target {
            self.locals[local].closed_span = Some(self.cur_span);
            if self.in_defer > 0 {
                self.locals[local].deferred_span = Some(self.cur_span);
            }
        }
        let recv = self.expr_nc(base, None);
        let deref = strip_ref(&recv);
        if let Ty::Dyn {
            trait_name,
            bindings,
            ..
        } = &deref
        {
            let tr = trait_name.clone();
            let bs = bindings.clone();
            return self
                .dyn_method_call(&tr, &bs, &recv, name, args, labels, call_span, base, &deref);
        }
        // §16.6 / §17.3：TaskHandle 上唯一的方法是显式 `cancel()`（协作式取消）
        if let Ty::Named { name: tyname, .. } = &deref
            && tyname == "TaskHandle"
        {
            if name != "cancel" {
                self.err(
                    "LX0287",
                    format!(
                        "`TaskHandle` 只支持 `cancel()` 方法，实际是 `{name}`（取结果用 `await`）"
                    ),
                );
                return Ty::Error;
            }
            if !args.is_empty() {
                self.err("LX0210", "`cancel` 不需要参数");
            }
            return Ty::Unit;
        }
        // 子进程：spawn_process(cmd, args, capture) → Result<ProcHandle, str>；
        // spawn_process_or_panic 便利入口（直接给句柄）；wait/output/kill 是
        // 自由内建（按值收句柄——句柄不 Copy，用完即消费）
        if let Ty::Named { name: tyname, .. } = &deref
            && tyname == "ProcHandle"
        {
            self.err(
                "LX0287",
                "`ProcHandle` 没有方法；取值用 `proc_wait` / `proc_output`，结束用 `proc_kill`",
            );
            return Ty::Error;
        }
        if let Ty::Named {
            name: tyname,
            args: tyargs,
        } = &deref
        {
            if tyname == "Option" && tyargs.len() == 1 {
                let elem = tyargs[0].clone();
                match name {
                    "unwrap_or" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`unwrap_or` 需要 1 个参数");
                        }
                        self.consume_base(base);
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&elem));
                            self.eq_or_report(&at, &elem, "`unwrap_or` 的默认值类型不匹配");
                        }
                        return elem;
                    }
                    "unwrap_or_else" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`unwrap_or_else` 需要 1 个参数");
                        }
                        self.consume_base(base);
                        if let Some(a) = args.first() {
                            let want = Ty::Fn {
                                is_mut: false,
                                params: Vec::new(),
                                ret: Box::new(elem.clone()),
                            };
                            let at = self.expr(a, Some(&want));
                            if !self.compatible(&at, &want) {
                                self.err(
                                    "LX0211",
                                    format!(
                                        "`unwrap_or_else` 需要无参且返回 {} 的函数，实际是 {}",
                                        elem.render(),
                                        at.render()
                                    ),
                                );
                            }
                        }
                        return elem;
                    }
                    "expect" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`expect` 需要 1 个参数");
                        }
                        self.consume_base(base);
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&Ty::Str));
                            self.eq_or_report(&at, &Ty::Str, "`expect` 的消息必须是 str");
                        }
                        return elem;
                    }
                    "is_some" | "is_none" => {
                        if !args.is_empty() {
                            self.err("LX0210", format!("`{name}` 不接受参数"));
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        return Ty::Bool;
                    }
                    "ok_or" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`ok_or` 需要 1 个参数");
                        }
                        self.consume_base(base);
                        let err_ty = match args.first() {
                            Some(a) => self.expr(a, None),
                            None => Ty::Error,
                        };
                        if err_ty.is_error() {
                            return Ty::Error;
                        }
                        return Ty::Named {
                            name: "Result".into(),
                            args: vec![elem, err_ty],
                        };
                    }
                    "ok_or_else" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`ok_or_else` 需要 1 个参数");
                        }
                        self.consume_base(base);
                        let at = match args.first() {
                            Some(a) => self.expr(a, None),
                            None => Ty::Error,
                        };
                        let err_ty = match at {
                            Ty::Error => return Ty::Error,
                            Ty::Fn { params, ret, .. } if params.is_empty() => *ret,
                            other => {
                                self.err(
                                    "LX0211",
                                    format!(
                                        "`ok_or_else` 需要无参且返回错误类型的函数，实际是 {}",
                                        other.render()
                                    ),
                                );
                                return Ty::Error;
                            }
                        };
                        return Ty::Named {
                            name: "Result".into(),
                            args: vec![elem, err_ty],
                        };
                    }
                    "flatten" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`flatten` 不接受参数");
                        }
                        self.consume_base(base);
                        match &elem {
                            Ty::Named { name, args: iargs }
                                if name == "Option" && iargs.len() == 1 =>
                            {
                                return elem.clone();
                            }
                            _ => {
                                self.err("LX0211", "`Option::flatten` 只能用于 `(T?)?`");
                                return Ty::Error;
                            }
                        }
                    }
                    "unwrap" => {
                        self.err(
                            "LX0250",
                            "v0 不提供裸 `unwrap`：请用 `unwrap_or`/`unwrap_or_else` 兜底，或用 `expect(\"原因\")` 显式断言",
                        );
                        for a in args {
                            let _ = self.expr(a, None);
                        }
                        return elem;
                    }
                    _ => {}
                }
            }
            if tyname == "Result" && tyargs.len() == 2 {
                let elem = tyargs[0].clone();
                let err = tyargs[1].clone();
                match name {
                    "unwrap_or" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`unwrap_or` 需要 1 个参数");
                        }
                        self.consume_base(base);
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&elem));
                            self.eq_or_report(&at, &elem, "`unwrap_or` 的默认值类型不匹配");
                        }
                        return elem;
                    }
                    "unwrap_or_else" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`unwrap_or_else` 需要 1 个参数");
                        }
                        self.consume_base(base);
                        if let Some(a) = args.first() {
                            let want = Ty::Fn {
                                is_mut: false,
                                params: Vec::new(),
                                ret: Box::new(elem.clone()),
                            };
                            let at = self.expr(a, Some(&want));
                            if !self.compatible(&at, &want) {
                                self.err(
                                    "LX0211",
                                    format!(
                                        "`unwrap_or_else` 需要无参且返回 {} 的函数，实际是 {}",
                                        elem.render(),
                                        at.render()
                                    ),
                                );
                            }
                        }
                        return elem;
                    }
                    "expect" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`expect` 需要 1 个参数");
                        }
                        self.consume_base(base);
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&Ty::Str));
                            self.eq_or_report(&at, &Ty::Str, "`expect` 的消息必须是 str");
                        }
                        return elem;
                    }
                    "is_ok" | "is_err" => {
                        if !args.is_empty() {
                            self.err("LX0210", format!("`{name}` 不接受参数"));
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        return Ty::Bool;
                    }
                    "ok" | "err" => {
                        if !args.is_empty() {
                            self.err("LX0210", format!("`{name}` 不接受参数"));
                        }
                        self.consume_base(base);
                        let inner = if name == "ok" { elem } else { err };
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![inner],
                        };
                    }
                    "flatten" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`flatten` 不接受参数");
                        }
                        self.consume_base(base);
                        match &elem {
                            Ty::Named { name, args: iargs }
                                if name == "Result" && iargs.len() == 2 && iargs[1] == err =>
                            {
                                return Ty::Named {
                                    name: "Result".into(),
                                    args: vec![iargs[0].clone(), err.clone()],
                                };
                            }
                            _ => {
                                self.err(
                                    "LX0211",
                                    "`Result::flatten` 只能用于 `Result<Result<T, E>, E>`（两层错误类型须一致）",
                                );
                                return Ty::Error;
                            }
                        }
                    }
                    "unwrap" | "unwrap_err" => {
                        self.err(
                            "LX0250",
                            "v0 不提供裸 `unwrap`/`unwrap_err`：请用 `unwrap_or`/`unwrap_or_else` 兜底，或用 `expect` 显式断言并给出原因",
                        );
                        for a in args {
                            let _ = self.expr(a, None);
                        }
                        return elem;
                    }
                    _ => {}
                }
            }
        }
        // 内建类型上的用户 impl 优先于内建方法：`impl str { fn chars(&self) ... }`
        // 覆盖内置实现，这是标准库从「编译器内建」迁到「lx 实现」的开关。
        if let Some(key) = builtin_impl_key(&deref)
            && self.methods.contains_key(&(key.clone(), name.to_string()))
        {
            return self.user_method(&key, name, args, labels, call_span, base, &deref);
        }
        // Map/Set 键设计 v1 §4.2：标量与 `str` 的内建 `hash` 方法。
        // 形状 `fn hash(&self, seed: u64): u64`：用户写 `impl Hash` 时把 seed
        // 往下传给字段的 `hash`。内建实现与运行时的 `lx_hash_<K>` 用同一套混合，
        // 保证「同一份值算出的哈希一致」。
        if matches!(
            deref,
            Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Str
        ) && name == "hash"
        {
            if args.len() != 1 {
                self.err("LX0210", "`hash` 需要 1 个 seed 参数");
                for a in args {
                    let _ = self.expr_nc(a, None);
                }
            }
            if let Some((local, path)) = self.place_path(base) {
                self.access(local, path, AccessKind::Read);
            }
            if let Some(a) = args.first() {
                let want = Ty::Int(IntTy::U64);
                let at = self.expr(a, Some(&want));
                self.eq_or_report(&at, &want, "`hash` 的 seed 必须是 `u64`");
            }
            return Ty::Int(IntTy::U64);
        }
        // `char` 的 Unicode 判定与简单大小写映射：表在 codegen 里（`lx_case_*`），
        // 这里只登记签名。`is_*` 用「有反方向映射」近似 Rust 的字母大小写属性。
        if matches!(deref, Ty::Char) {
            match name {
                "to_uppercase" | "to_lowercase" => {
                    if !args.is_empty() {
                        self.err("LX0210", format!("`{name}` 不接受参数"));
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    return Ty::Char;
                }
                "is_uppercase" | "is_lowercase" | "is_whitespace" => {
                    if !args.is_empty() {
                        self.err("LX0210", format!("`{name}` 不接受参数"));
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    return Ty::Bool;
                }
                _ => {}
            }
        }
        if matches!(deref, Ty::Str) {
            match name {
                "len" | "is_empty" => {
                    if !args.is_empty() {
                        self.err("LX0210", format!("`{name}` 不接受参数"));
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    return if name == "len" {
                        Ty::Int(IntTy::Usize)
                    } else {
                        Ty::Bool
                    };
                }
                // B7：无参、返回 str 的方法（trim 系列 / ASCII 大小写）
                "trim" | "trim_start" | "trim_end" | "to_upper" | "to_lower" => {
                    if !args.is_empty() {
                        self.err("LX0210", format!("`{name}` 不接受参数"));
                        for a in args {
                            let _ = self.expr_nc(a, None);
                        }
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    return Ty::Str;
                }
                // B7：接受一个 str 参数、返回 bool 的谓词
                "starts_with" | "ends_with" | "contains" => {
                    if args.len() != 1 {
                        self.err("LX0210", format!("`{name}` 需要 1 个参数"));
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    if let Some(a) = args.first() {
                        let at = self.expr(a, Some(&Ty::Str));
                        self.eq_or_report(&at, &Ty::Str, &format!("`{name}` 的参数必须是 str"));
                    }
                    return Ty::Bool;
                }
                // B7：查找/计数，位置可为 -1 故返回 i64，计数返回 usize
                "index_of" => {
                    if args.len() != 1 {
                        self.err("LX0210", "`index_of` 需要 1 个参数");
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    if let Some(a) = args.first() {
                        let at = self.expr(a, Some(&Ty::Str));
                        self.eq_or_report(&at, &Ty::Str, "`index_of` 的参数必须是 str");
                    }
                    return Ty::Int(IntTy::I64);
                }
                "count" => {
                    if args.len() != 1 {
                        self.err("LX0210", "`count` 需要 1 个参数");
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    if let Some(a) = args.first() {
                        let at = self.expr(a, Some(&Ty::Str));
                        self.eq_or_report(&at, &Ty::Str, "`count` 的参数必须是 str");
                    }
                    return Ty::Int(IntTy::Usize);
                }
                // B7：replace 收两个 str，repeat 收一个整数
                "replace" => {
                    if args.len() != 2 {
                        self.err("LX0210", "`replace` 需要 2 个参数");
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    for a in args {
                        let at = self.expr(a, Some(&Ty::Str));
                        self.eq_or_report(&at, &Ty::Str, "`replace` 的参数必须是 str");
                    }
                    return Ty::Str;
                }
                "repeat" => {
                    if args.len() != 1 {
                        self.err("LX0210", "`repeat` 需要 1 个参数");
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    if let Some(a) = args.first() {
                        let at = self.expr(a, None);
                        if !at.is_error() && !matches!(at, Ty::Int(_)) {
                            self.err(
                                "LX0211",
                                format!("`repeat` 的次数必须是整数，实际是 {}", at.render()),
                            );
                        }
                    }
                    return Ty::Str;
                }
                // S2：字符串解析。整串必须都是数字（不 trim、不忽略尾随字符），失败返回 None。
                "to_i32" | "to_i64" | "to_f64" => {
                    if !args.is_empty() {
                        self.err("LX0210", format!("`{name}` 不接受参数"));
                        for a in args {
                            let _ = self.expr_nc(a, None);
                        }
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    let inner = match name {
                        "to_i32" => Ty::Int(IntTy::I32),
                        "to_i64" => Ty::Int(IntTy::I64),
                        _ => Ty::Float(FloatTy::F64),
                    };
                    return Ty::Named {
                        name: "Option".into(),
                        args: vec![inner],
                    };
                }
                // str 常用补齐：无符号整数 / f32 / bool / hex 解析
                "to_u8" | "to_u16" | "to_u32" | "to_u64" | "to_f32" | "to_bool" | "to_hex" => {
                    if !args.is_empty() {
                        self.err("LX0210", format!("`{name}` 不接受参数"));
                        for a in args {
                            let _ = self.expr_nc(a, None);
                        }
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    let inner = match name {
                        "to_u8" => Ty::Int(IntTy::U8),
                        "to_u16" => Ty::Int(IntTy::U16),
                        "to_u32" => Ty::Int(IntTy::U32),
                        "to_u64" => Ty::Int(IntTy::U64),
                        "to_f32" => Ty::Float(FloatTy::F32),
                        "to_bool" => Ty::Bool,
                        _ => Ty::Int(IntTy::I64),
                    };
                    return Ty::Named {
                        name: "Option".into(),
                        args: vec![inner],
                    };
                }
                // S2：按 UTF-8 解码成码点。`char` 只有 1 字节，装不下非 ASCII，所以给 `Vec<u32>`。
                "chars" => {
                    if !args.is_empty() {
                        self.err("LX0210", "`chars` 不接受参数");
                        for a in args {
                            let _ = self.expr_nc(a, None);
                        }
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    return Ty::Named {
                        name: "Iter".into(),
                        args: vec![Ty::Char],
                    };
                }
                // S2：按行切分（`\n` 分隔，行尾 `\r` 去掉；末行换行不产生空行）
                "lines" => {
                    if !args.is_empty() {
                        self.err("LX0210", "`lines` 不接受参数");
                        for a in args {
                            let _ = self.expr_nc(a, None);
                        }
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    return Ty::Named {
                        name: "Iter".into(),
                        args: vec![Ty::Str],
                    };
                }
                // S2：按子串切分；空分隔符整串原样返回（避免无限循环）
                "split" => {
                    if args.len() != 1 {
                        self.err("LX0210", "`split` 需要 1 个分隔符参数");
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    if let Some(a) = args.first() {
                        let at = self.expr(a, Some(&Ty::Str));
                        self.eq_or_report(&at, &Ty::Str, "`split` 的分隔符必须是 str");
                    }
                    return Ty::Named {
                        name: "Iter".into(),
                        args: vec![Ty::Str],
                    };
                }
                _ => {}
            }
        }
        // 标准库（S1）：标量数值方法。全部“同类型进出”，不做隐式提升：
        // `x.abs()` / `x.min(y)` / `x.max(y)` / `x.clamp(lo, hi)`；整数另有 `pow(e: u32)`。
        if let Ty::Int(it) = &deref {
            let it = *it;
            match name {
                "abs" => {
                    if !args.is_empty() {
                        self.err("LX0210", "`abs` 不接受参数");
                    }
                    if !it.is_signed() {
                        self.err(
                            "LX0251",
                            format!("`{}` 不可能为负，没有 `abs`；直接用它自己即可", it.name()),
                        );
                        return Ty::Error;
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    return deref.clone();
                }
                "min" | "max" => {
                    if args.len() != 1 {
                        self.err("LX0210", format!("`{name}` 需要 1 个参数"));
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    if let Some(a) = args.first() {
                        let at = self.expr(a, Some(&deref));
                        self.eq_or_report(&at, &deref, &format!("`{name}` 的另一侧类型不匹配"));
                    }
                    return deref.clone();
                }
                "clamp" => {
                    if args.len() != 2 {
                        self.err("LX0210", "`clamp` 需要 2 个参数");
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    for a in args {
                        let at = self.expr(a, Some(&deref));
                        self.eq_or_report(&at, &deref, "`clamp` 的边界类型不匹配");
                    }
                    return deref.clone();
                }
                "pow" => {
                    if args.len() != 1 {
                        self.err("LX0210", "`pow` 需要 1 个指数参数");
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    if let Some(a) = args.first() {
                        let want = Ty::Int(IntTy::U32);
                        let at = self.expr(a, Some(&want));
                        self.eq_or_report(&at, &want, "`pow` 的指数必须是 `u32`");
                    }
                    return deref.clone();
                }
                _ => {}
            }
        }
        // 浮点方法：abs/min/max/clamp 走纯 C 运算；sqrt/pow/powf/floor/ceil 走 libm（链接期 -lm）。
        if let Ty::Float(_) = &deref {
            match name {
                "abs" | "floor" | "ceil" => {
                    if !args.is_empty() {
                        self.err("LX0210", format!("`{name}` 不接受参数"));
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    return deref.clone();
                }
                "sqrt" => {
                    if !args.is_empty() {
                        self.err("LX0210", "`sqrt` 不接受参数");
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    return deref.clone();
                }
                "pow" => {
                    if args.len() != 1 {
                        self.err("LX0210", "`pow` 需要 1 个指数参数");
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    if let Some(a) = args.first() {
                        let want = Ty::Int(IntTy::U32);
                        let at = self.expr(a, Some(&want));
                        self.eq_or_report(&at, &want, "`pow` 的指数必须是 `u32`");
                    }
                    return deref.clone();
                }
                "powf" => {
                    if args.len() != 1 {
                        self.err("LX0210", "`powf` 需要 1 个指数参数");
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    if let Some(a) = args.first() {
                        let at = self.expr(a, Some(&deref));
                        self.eq_or_report(
                            &at,
                            &deref,
                            &format!("`powf` 的指数必须是 `{}`", deref.render()),
                        );
                    }
                    return deref.clone();
                }
                "min" | "max" => {
                    if args.len() != 1 {
                        self.err("LX0210", format!("`{name}` 需要 1 个参数"));
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    if let Some(a) = args.first() {
                        let at = self.expr(a, Some(&deref));
                        self.eq_or_report(&at, &deref, &format!("`{name}` 的另一侧类型不匹配"));
                    }
                    return deref.clone();
                }
                "clamp" => {
                    if args.len() != 2 {
                        self.err("LX0210", "`clamp` 需要 2 个参数");
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    for a in args {
                        let at = self.expr(a, Some(&deref));
                        self.eq_or_report(&at, &deref, "`clamp` 的边界类型不匹配");
                    }
                    return deref.clone();
                }
                _ => {}
            }
        }
        if let Ty::Slice(elem) = &deref {
            let e = (**elem).clone();
            match name {
                "len" | "is_empty" => {
                    if !args.is_empty() {
                        self.err("LX0210", format!("`{name}` 不接受参数"));
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    return if name == "len" {
                        Ty::Int(IntTy::Usize)
                    } else {
                        Ty::Bool
                    };
                }
                "fill" | "swap" => {
                    if name == "fill" && !self.class(&e).is_copy() {
                        self.err(
                            "LX0250",
                            format!(
                                "`fill` 要求元素类型可复制，实际是 {}",
                                self.class(&e).name()
                            ),
                        );
                    }
                    let want = if name == "fill" { 1 } else { 2 };
                    if args.len() != want {
                        self.err("LX0210", format!("`{name}` 需要 {want} 个参数"));
                    }
                    self.require_base_writable(base);
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Write);
                    }
                    for a in args.iter().take(want) {
                        let _ = self.expr(
                            a,
                            if name == "swap" {
                                Some(&Ty::Int(IntTy::Usize))
                            } else {
                                Some(&e)
                            },
                        );
                    }
                    return Ty::Unit;
                }
                // ---- B9.2c：切片上的组合子（检查与 Vec 共用，结果落回 Vec）----
                "for_each" | "any" | "all" | "filter" | "fold" | "map" | "reduce" | "take"
                | "skip" | "enumerate" | "zip" | "iter" | "iter_mut" => {
                    return self.seq_methods(name, args, &e, base);
                }
                _ => {
                    let _ = e;
                }
            }
        }
        if let Ty::Array(_, _) = &deref {
            match name {
                "len" | "is_empty" => {
                    if !args.is_empty() {
                        self.err("LX0210", format!("`{name}` 不接受参数"));
                    }
                    if let Some((local, path)) = self.place_path(base) {
                        self.access(local, path, AccessKind::Read);
                    }
                    return if name == "len" {
                        Ty::Int(IntTy::Usize)
                    } else {
                        Ty::Bool
                    };
                }
                _ => {}
            }
        }
        if let Ty::Param(p) = &deref {
            return self.bound_param_method_call(p, name, args, labels, base, call_span, &deref);
        }
        let Some(key) = type_key(&deref) else {
            self.err("LX0246", format!("{} 上不能调用方法", deref.render()));
            for a in args {
                let _ = self.expr(a, None);
            }
            return Ty::Error;
        };
        if let Ty::Named {
            name: tname,
            args: targs,
        } = &deref
        {
            if tname == "Vec" && targs.len() == 1 {
                let elem = targs[0].clone();
                match name {
                    "len" | "is_empty" => {
                        if !args.is_empty() {
                            self.err("LX0210", format!("`{name}` 不接受参数"));
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        return if name == "len" {
                            Ty::Int(IntTy::Usize)
                        } else {
                            Ty::Bool
                        };
                    }
                    "clear" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`clear` 不接受参数");
                        }
                        self.require_base_writable(base);
                        return Ty::Unit;
                    }
                    "push" => {
                        // 先记一次写访问，再开始可变借用；顺序点错开避免自己和自己冲突
                        self.point += 1;
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Write);
                        }
                        self.point += 1;
                        let _ = self.borrow(base, true);
                        if args.len() != 1 {
                            self.err("LX0210", "`push` 需要 1 个参数");
                            return Ty::Unit;
                        }
                        let at = self.expr(&args[0], Some(&elem));
                        self.unit_arg_error(&at, &elem, Some(&args[0]));
                        self.eq_or_report(&at, &elem, "`push` 参数类型不匹配");
                        return Ty::Unit;
                    }
                    "pop" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`pop` 不接受参数");
                        }
                        self.require_base_writable(base);
                        self.point += 1;
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Write);
                        }
                        self.point += 1;
                        let _ = self.borrow(base, true);
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![elem],
                        };
                    }
                    // ---- B9.2c：组合子与 `iter` 交给公共实现（Vec / 切片共用）----
                    "for_each" | "any" | "all" | "filter" | "fold" | "map" | "reduce" | "take"
                    | "skip" | "enumerate" | "zip" | "iter" | "iter_mut" => {
                        return self.seq_methods(name, args, &elem, base);
                    }
                    _ => {}
                }
            }
            if tname == "RawBuf" && targs.len() == 1 {
                let elem = targs[0].clone();
                return self.rawbuf_method(base, name, args, &elem);
            }
            if tname == "Iter" && targs.len() == 1 {
                let elem = targs[0].clone();
                // 每次消费迭代器都算对它的一次使用：借用存续区间靠这个点往后推，
                // 否则 `let it = v.iter()` 的共享借用会在下一次写 v 之前就"结束"了。
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                match name {
                    "next" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`next` 不接受参数");
                        }
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![elem],
                        };
                    }
                    "collect" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`collect` 不接受参数");
                        }
                        return Ty::Named {
                            name: "Vec".into(),
                            args: vec![elem],
                        };
                    }
                    "count" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`count` 不接受参数");
                        }
                        return Ty::Int(IntTy::Usize);
                    }
                    "map" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`map` 需要 1 个闭包参数");
                        }
                        // 与 Vec::map 同一套反推：结果元素类型取自闭包体
                        let out = args
                            .first()
                            .map(|a| self.closure_ret_of(a, &[elem.clone()], name))
                            .unwrap_or(Ty::Error);
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![out],
                        };
                    }
                    // 适配器：倒序遍历。句柄里没有反向游标、上游有多长事先也不知道，
                    // 所以 `rev` 一构造就把上游整条抽进内部缓冲，再倒着吐（同 Rust
                    // `iter().rev().collect()` 的结果，代价是构造期 O(n) 的时间与内存）。
                    "rev" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`rev` 不接受参数");
                        }
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![elem],
                        };
                    }
                    // 适配器：每个元素摊成一个子迭代器，再逐个掏空（同 Rust `flat_map`）。
                    // 结果元素类型取自闭包返回的 `Iter<U>` 的 `U`——闭包体反推，
                    // 所以 `(x) => other.iter()` 这种直接写就行，不用标返回类型。
                    "flat_map" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`flat_map` 需要 1 个闭包参数");
                        }
                        let ret = args
                            .first()
                            .map(|a| self.closure_ret_of(a, &[elem.clone()], name))
                            .unwrap_or(Ty::Error);
                        let out = match &ret {
                            Ty::Named { name: n2, args: a2 } if n2 == "Iter" && a2.len() == 1 => {
                                a2[0].clone()
                            }
                            Ty::Error => Ty::Error,
                            other => {
                                self.err(
                                    "LX0211",
                                    format!(
                                        "`flat_map` 的闭包必须返回 `Iter<U>`，实际是 `{}`",
                                        other.render()
                                    ),
                                );
                                Ty::Error
                            }
                        };
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![out],
                        };
                    }
                    "filter" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`filter` 需要 1 个闭包参数");
                        }
                        let want = Ty::Fn {
                            is_mut: false,
                            params: vec![elem.clone()],
                            ret: Box::new(Ty::Bool),
                        };
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&want));
                            if !self.fn_shape_ok(&at, &want) {
                                self.err("LX0211", "`filter` 需要一个 `fn(T): bool` 闭包");
                            }
                        }
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![elem],
                        };
                    }
                    "take" | "skip" => {
                        if args.len() != 1 {
                            self.err("LX0210", format!("`{name}` 需要 1 个数量参数"));
                        }
                        if let Some(a) = args.first() {
                            let t = self.expr(a, None);
                            if !t.is_error() && !self.is_int(&t) {
                                self.err("LX0229", format!("`{name}` 的数量必须是整数"));
                            }
                        }
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![elem],
                        };
                    }
                    "enumerate" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`enumerate` 不接受参数");
                        }
                        let pair = Ty::Tuple(vec![Ty::Int(IntTy::Usize), elem]);
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![pair],
                        };
                    }
                    "zip" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`zip` 需要 1 个参数");
                        }
                        let other = args
                            .first()
                            .map(|a| self.expr(a, None))
                            .unwrap_or(Ty::Error);
                        let o = match &other {
                            Ty::Named { name: n2, args: a2 } if n2 == "Iter" && a2.len() == 1 => {
                                a2[0].clone()
                            }
                            Ty::Error => Ty::Error,
                            _ => {
                                self.err(
                                    "LX0211",
                                    format!(
                                        "`zip` 需要一个 `Iter<U>`，实际是 `{}`",
                                        other.render()
                                    ),
                                );
                                Ty::Unit
                            }
                        };
                        let pair = Ty::Tuple(vec![elem, o]);
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![pair],
                        };
                    }
                    // 适配器：首尾相接两条链，元素类型必须一致（同 Rust `chain`）
                    "chain" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`chain` 需要 1 个迭代器参数");
                        }
                        let other = args
                            .first()
                            .map(|a| self.expr(a, None))
                            .unwrap_or(Ty::Error);
                        let o = match &other {
                            Ty::Named { name: n2, args: a2 } if n2 == "Iter" && a2.len() == 1 => {
                                a2[0].clone()
                            }
                            Ty::Error => Ty::Error,
                            _ => {
                                self.err(
                                    "LX0211",
                                    format!(
                                        "`chain` 需要一个 `Iter<U>`，实际是 `{}`",
                                        other.render()
                                    ),
                                );
                                // 报 Error 而不是 Unit：下面还有一条「两侧元素类型
                                // 不一致」，已经报过错就别再叠一条噪音。
                                Ty::Error
                            }
                        };
                        if !o.is_error() && o != elem {
                            self.err(
                                "LX0211",
                                format!(
                                    "`chain` 两侧元素类型不一致：`{}` 与 `{}`",
                                    elem.render(),
                                    o.render()
                                ),
                            );
                        }
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![elem],
                        };
                    }
                    // 适配器：每 `n` 个取一个（首个必取，之后丢 `n-1` 个）；`n < 1` 按 1
                    "step_by" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`step_by` 需要 1 个步长参数");
                        }
                        if let Some(a) = args.first() {
                            let t = self.expr(a, None);
                            if !t.is_error() && !self.is_int(&t) {
                                self.err("LX0229", "`step_by` 的步长必须是整数");
                            }
                        }
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![elem],
                        };
                    }
                    // 消费端：跳过前 `n` 个、返回第 `n` 个（0 基）；
                    // 空流 / 越界 / 负数一律 `None`（与 `Vec::get` 对负下标同口径）。
                    "nth" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`nth` 需要 1 个下标参数");
                        }
                        if let Some(a) = args.first() {
                            let t = self.expr(a, None);
                            if !t.is_error() && !self.is_int(&t) {
                                self.err("LX0229", "`nth` 的下标必须是整数");
                            }
                        }
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![elem],
                        };
                    }
                    // 消费端：跑完整条链，返回最后一个元素；空流得 `None`。
                    // 不拦无限流——当前语言造不出无限迭代器，写进已知限制。
                    "last" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`last` 不接受参数");
                        }
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![elem],
                        };
                    }
                    "fold" => {
                        if args.len() != 2 {
                            self.err("LX0210", "`fold` 需要 2 个参数（初值与闭包）");
                            return Ty::Error;
                        }
                        let acc = self.expr(&args[0], None);
                        let want = Ty::Fn {
                            is_mut: false,
                            params: vec![acc.clone(), elem.clone()],
                            ret: Box::new(acc.clone()),
                        };
                        let at = self.expr(&args[1], Some(&want));
                        if !self.fn_shape_ok(&at, &want) {
                            self.err(
                                "LX0211",
                                format!(
                                    "`fold` 需要一个 `fn({}, T): {}` 闭包",
                                    acc.render(),
                                    acc.render()
                                ),
                            );
                        }
                        return acc;
                    }
                    "for_each" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`for_each` 需要 1 个闭包参数");
                        }
                        let want = Ty::Fn {
                            is_mut: false,
                            params: vec![elem.clone()],
                            ret: Box::new(Ty::Unit),
                        };
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&want));
                            if !self.fn_shape_ok(&at, &want) {
                                self.err("LX0211", "`for_each` 需要一个 `fn(T)` 闭包");
                            }
                        }
                        return Ty::Unit;
                    }
                    "any" | "all" => {
                        if args.len() != 1 {
                            self.err("LX0210", format!("`{name}` 需要 1 个闭包参数"));
                        }
                        let want = Ty::Fn {
                            is_mut: false,
                            params: vec![elem.clone()],
                            ret: Box::new(Ty::Bool),
                        };
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&want));
                            if !self.fn_shape_ok(&at, &want) {
                                self.err("LX0211", format!("`{name}` 需要一个 `fn(T): bool` 闭包"));
                            }
                        }
                        return Ty::Bool;
                    }
                    // ---- Iter 消费与适配（对齐 Rust Iterator 同名语义）----
                    "find" | "position" | "take_while" | "skip_while" => {
                        if args.len() != 1 {
                            self.err("LX0210", format!("`{name}` 需要 1 个闭包参数"));
                        }
                        let want = Ty::Fn {
                            is_mut: false,
                            params: vec![elem.clone()],
                            ret: Box::new(Ty::Bool),
                        };
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&want));
                            if !self.fn_shape_ok(&at, &want) {
                                self.err("LX0211", format!("`{name}` 需要一个 `fn(T): bool` 闭包"));
                            }
                        }
                        return match name {
                            "position" => Ty::Named {
                                name: "Option".into(),
                                args: vec![Ty::Int(IntTy::Usize)],
                            },
                            "take_while" | "skip_while" => Ty::Named {
                                name: "Iter".into(),
                                args: vec![elem],
                            },
                            _ => Ty::Named {
                                name: "Option".into(),
                                args: vec![elem],
                            },
                        };
                    }
                    "find_map" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`find_map` 需要 1 个闭包参数");
                            return Ty::Error;
                        }
                        let ret = args
                            .first()
                            .map(|a| self.closure_ret_of(a, &[elem.clone()], name))
                            .unwrap_or(Ty::Error);
                        let u = match &ret {
                            Ty::Named { name: n2, args: a2 } if n2 == "Option" && a2.len() == 1 => {
                                a2[0].clone()
                            }
                            Ty::Error => Ty::Error,
                            other => {
                                self.err(
                                    "LX0211",
                                    format!(
                                        "`find_map` 的闭包必须返回 `U?`，实际是 `{}`",
                                        other.render()
                                    ),
                                );
                                Ty::Error
                            }
                        };
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![u],
                        };
                    }
                    "partition" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`partition` 需要 1 个闭包参数");
                        }
                        let want = Ty::Fn {
                            is_mut: false,
                            params: vec![elem.clone()],
                            ret: Box::new(Ty::Bool),
                        };
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&want));
                            if !self.fn_shape_ok(&at, &want) {
                                self.err("LX0211", "`partition` 需要一个 `fn(T): bool` 闭包");
                            }
                        }
                        let v = Ty::Named {
                            name: "Vec".into(),
                            args: vec![elem],
                        };
                        return Ty::Tuple(vec![v.clone(), v]);
                    }
                    "reduce" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`reduce` 需要 1 个闭包参数");
                        }
                        let want = Ty::Fn {
                            is_mut: false,
                            params: vec![elem.clone(), elem.clone()],
                            ret: Box::new(elem.clone()),
                        };
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&want));
                            if !self.fn_shape_ok(&at, &want) {
                                self.err("LX0211", "`reduce` 需要一个 `fn(T, T): T` 闭包");
                            }
                        }
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![elem],
                        };
                    }
                    "sum" | "product" => {
                        if !args.is_empty() {
                            self.err("LX0210", format!("`{name}` 不接受参数"));
                        }
                        if !self.is_numeric(&elem) {
                            self.err(
                                "LX0211",
                                format!(
                                    "`{name}` 只支持数值元素的迭代器，实际是 `{}`",
                                    elem.render()
                                ),
                            );
                        }
                        return elem;
                    }
                    "min" | "max" => {
                        if !args.is_empty() {
                            self.err("LX0210", format!("`{name}` 不接受参数"));
                        }
                        if !self.satisfies(&elem, "Ord") {
                            self.err(
                                "LX0211",
                                format!(
                                    "`{name}` 需要可比较的元素（`Ord`），实际是 `{}`",
                                    elem.render()
                                ),
                            );
                        }
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![elem],
                        };
                    }
                    "peekable" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`peekable` 不接受参数");
                        }
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![elem],
                        };
                    }
                    "peek" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`peek` 不接受参数");
                        }
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![elem],
                        };
                    }
                    "flatten" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`flatten` 不接受参数");
                        }
                        let u = match &elem {
                            Ty::Named { name: n2, args: a2 } if n2 == "Iter" && a2.len() == 1 => {
                                a2[0].clone()
                            }
                            _ => {
                                self.err(
                                    "LX0211",
                                    format!(
                                        "`flatten` 要求元素是 `Iter<U>`，实际是 `{}`",
                                        elem.render()
                                    ),
                                );
                                Ty::Error
                            }
                        };
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![u],
                        };
                    }
                    _ => {}
                }
            }
            if tname == "Map" && targs.len() == 2 {
                let key = targs[0].clone();
                let val = targs[1].clone();
                match name {
                    "len" | "is_empty" => {
                        if !args.is_empty() {
                            self.err("LX0210", format!("`{name}` 不接受参数"));
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        return if name == "len" {
                            Ty::Int(IntTy::Usize)
                        } else {
                            Ty::Bool
                        };
                    }
                    "clear" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`clear` 不接受参数");
                        }
                        self.require_base_writable(base);
                        return Ty::Unit;
                    }
                    "insert" => {
                        self.point += 1;
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Write);
                        }
                        self.point += 1;
                        let _ = self.borrow(base, true);
                        if args.len() != 2 {
                            self.err("LX0210", "`insert` 需要 2 个参数");
                            return Ty::Bool;
                        }
                        let kt = self.expr(&args[0], Some(&key));
                        self.eq_or_report(&kt, &key, "`insert` 的键类型不匹配");
                        let vt = self.expr(&args[1], Some(&val));
                        self.eq_or_report(&vt, &val, "`insert` 的值类型不匹配");
                        return Ty::Bool;
                    }
                    "get" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`get` 需要 1 个参数");
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        // 借出表内那份值：借用挂到结果上，期间改表（可能重排桶数组）要拦
                        self.borrow_escape(base, false);
                        if let Some(a) = args.first() {
                            let kt = self.expr(a, Some(&key));
                            self.eq_or_report(&kt, &key, "`get` 的键类型不匹配");
                        }
                        // 键存在时给出值的借用：`Option<&V>`。这是 v1 里 `Option`
                        // 第一次装引用（`Option<T>` 的 `T` 可以是 `&U`），
                        // 所以 `Map::get` 不必再退化成 `get_or(k, 默认值)`。
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![Ty::Ref {
                                mutable: false,
                                inner: Box::new(val),
                            }],
                        };
                    }
                    "get_mut" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`get_mut` 需要 1 个参数");
                        }
                        // 写入口：既要拿到可变借用，也要把借用挂到结果上
                        let _ = self.borrow_escape(base, true);
                        if let Some(a) = args.first() {
                            let kt = self.expr(a, Some(&key));
                            self.eq_or_report(&kt, &key, "`get_mut` 的键类型不匹配");
                        }
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![Ty::Ref {
                                mutable: true,
                                inner: Box::new(val),
                            }],
                        };
                    }
                    // 键值一起借出（Rust `HashMap::get_key_value`）：命中给
                    // `Option<(&K, &V)>`，两个引用都指向表内槽位，借用挂到结果上
                    "get_key_value" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`get_key_value` 需要 1 个参数");
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        self.borrow_escape(base, false);
                        if let Some(a) = args.first() {
                            let kt = self.expr(a, Some(&key));
                            self.eq_or_report(&kt, &key, "`get_key_value` 的键类型不匹配");
                        }
                        return Ty::Named {
                            name: "Option".into(),
                            args: vec![Ty::Tuple(vec![
                                Ty::Ref {
                                    mutable: false,
                                    inner: Box::new(key),
                                },
                                Ty::Ref {
                                    mutable: false,
                                    inner: Box::new(val),
                                },
                            ])],
                        };
                    }
                    // 条目入口（Rust `HashMap::entry`）：拿一个持有表可变借用的
                    // 句柄，后续用 `or_insert` / `or_insert_with` / `and_modify`
                    // 链式操作。纯 lx 写不出来——`&mut` 不能放进枚举/结构体字段
                    // （LX0303），所以句柄是内建类型 `MapEntry<K, V>`。
                    "entry" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`entry` 需要 1 个参数");
                        }
                        self.require_base_writable(base);
                        self.point += 1;
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Write);
                        }
                        self.point += 1;
                        let _ = self.borrow(base, true);
                        let roots = self.entry_guard_roots(base);
                        let before = self.accesses.len();
                        if let Some(a) = args.first() {
                            let kt = self.expr(a, Some(&key));
                            self.eq_or_report(&kt, &key, "`entry` 的键类型不匹配");
                        }
                        self.check_entry_arg_writes(&roots, before, "entry");
                        return Ty::Named {
                            name: "MapEntry".into(),
                            args: vec![key, val],
                        };
                    }
                    // 「查不到就插」：值槽地址直接给出来，`*r = …` 就地写表内。
                    // 可能会插入 → 先按写访问记账，再让借用挂到结果上；
                    // 结果活多久，期间的表结构改动就都被 LX0217 拦住。
                    "get_or_insert" => {
                        if args.len() != 2 {
                            self.err("LX0210", "`get_or_insert` 需要 2 个参数（键与默认值）");
                        }
                        self.require_base_writable(base);
                        self.point += 1;
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Write);
                        }
                        self.point += 1;
                        // 这里不用 `borrow_escape`：结果是槽位地址，绑成变量后
                        // 借用的右端由该变量最后一次使用决定（`*r` 解引用会登记
                        // 访问）。`&mut` 不能存进容器/作返回值（LX0303 已钉死），
                        // 所以“追最后一次使用”不会漏掉真的逃逸。
                        let _ = self.borrow(base, true);
                        if let Some(a) = args.first() {
                            let kt = self.expr(a, Some(&key));
                            self.eq_or_report(&kt, &key, "`get_or_insert` 的键类型不匹配");
                        }
                        if let Some(a) = args.get(1) {
                            let vt = self.expr(a, Some(&val));
                            self.eq_or_report(&vt, &val, "`get_or_insert` 的默认值类型不匹配");
                        }
                        return Ty::Ref {
                            mutable: true,
                            inner: Box::new(val),
                        };
                    }
                    // 默认值要用闭包算：命中就不该付出构造代价（缓存/累加器场景）。
                    "get_or_insert_with" => {
                        if args.len() != 2 {
                            self.err(
                                "LX0210",
                                "`get_or_insert_with` 需要 2 个参数（键与默认值闭包）",
                            );
                        }
                        self.require_base_writable(base);
                        self.point += 1;
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Write);
                        }
                        self.point += 1;
                        let _ = self.borrow(base, true);
                        if let Some(a) = args.first() {
                            let kt = self.expr(a, Some(&key));
                            self.eq_or_report(&kt, &key, "`get_or_insert_with` 的键类型不匹配");
                        }
                        let want = Ty::Fn {
                            is_mut: false,
                            params: vec![],
                            ret: Box::new(val.clone()),
                        };
                        if let Some(a) = args.get(1) {
                            let at = self.expr(a, Some(&want));
                            if !self.fn_shape_ok(&at, &want) {
                                self.err("LX0211", "`get_or_insert_with` 需要一个 `fn(): V` 闭包");
                            }
                        }
                        return Ty::Ref {
                            mutable: true,
                            inner: Box::new(val),
                        };
                    }
                    // 只在命中时改：不插入、不返回地址（没命中就没地址可返）。
                    "and_modify" => {
                        if args.len() != 2 {
                            self.err("LX0210", "`and_modify` 需要 2 个参数（键与闭包）");
                        }
                        self.require_base_writable(base);
                        self.point += 1;
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Write);
                        }
                        self.point += 1;
                        let _ = self.borrow(base, true);
                        if let Some(a) = args.first() {
                            let kt = self.expr(a, Some(&key));
                            self.eq_or_report(&kt, &key, "`and_modify` 的键类型不匹配");
                        }
                        let want = Ty::Fn {
                            is_mut: false,
                            params: vec![Ty::Ref {
                                mutable: true,
                                inner: Box::new(val.clone()),
                            }],
                            ret: Box::new(Ty::Unit),
                        };
                        if let Some(a) = args.get(1) {
                            // 闭包是语句里直接给出的实参（不是先绑成变量），
                            // 所以它的捕获不会进 `pending_captures` 的借用登记——
                            // 手动挡住「闭包里改这张表」：调用期间我们手里还攥着
                            // `&vals[i]`，插/删会重排桶数组，让那个地址悬空。
                            self.pending_captures.clear();
                            let at = self.expr(a, Some(&want));
                            let caps = std::mem::take(&mut self.pending_captures);
                            if let Some(root) = self.root_local(base) {
                                if let Some((_, mutated)) = caps.iter().find(|(c, _)| *c == root) {
                                    if *mutated {
                                        self.err(
                                            "LX0217",
                                            "`and_modify` 的闭包不能改这张表：调用它的时候槽位地址还活着，插/删会重排桶数组",
                                        );
                                    } else {
                                        self.err(
                                            "LX0216",
                                            "`and_modify` 的闭包不能引用这张表：调用它的时候它正被独占借用",
                                        );
                                    }
                                }
                            }
                            if !self.fn_shape_ok(&at, &want) {
                                self.err("LX0211", "`and_modify` 需要一个 `fn(&mut V)` 闭包");
                            }
                        }
                        return Ty::Bool;
                    }
                    "get_or" => {
                        if args.len() != 2 {
                            self.err("LX0210", "`get_or` 需要 2 个参数");
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        if let Some(a) = args.first() {
                            let kt = self.expr(a, Some(&key));
                            self.eq_or_report(&kt, &key, "`get_or` 的键类型不匹配");
                        }
                        let mut default = Ty::Error;
                        if let Some(a) = args.get(1) {
                            default = self.expr(a, Some(&val));
                            self.eq_or_report(&default, &val, "`get_or` 的默认值类型不匹配");
                        }
                        return if default.is_error() { val } else { default };
                    }
                    "contains_key" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`contains_key` 需要 1 个参数");
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        if let Some(a) = args.first() {
                            let kt = self.expr(a, Some(&key));
                            self.eq_or_report(&kt, &key, "`contains_key` 的键类型不匹配");
                        }
                        return Ty::Bool;
                    }
                    "remove" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`remove` 需要 1 个参数");
                        }
                        self.require_base_writable(base);
                        self.point += 1;
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Write);
                        }
                        self.point += 1;
                        let _ = self.borrow(base, true);
                        if let Some(a) = args.first() {
                            let kt = self.expr(a, Some(&key));
                            self.eq_or_report(&kt, &key, "`remove` 的键类型不匹配");
                        }
                        return Ty::Bool;
                    }
                    // 可变值迭代：`next()` 给 `&mut V`，`*v = …` 就地改表内槽位。
                    // 桶数组会被 insert/remove 重排，所以迭代器存活期间的结构改动
                    // 按 §5.2 落 LX0217（与 `Vec::iter_mut` 同一口径）。
                    "values_mut" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`values_mut` 不接受参数");
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        let _ = self.borrow(base, true);
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![Ty::Ref {
                                mutable: true,
                                inner: Box::new(val),
                            }],
                        };
                    }
                    // 键 + 可变值的成对迭代：`for p in m.iter_mut() { *p.1 = … }`
                    "iter_mut" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`iter_mut` 不接受参数");
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        let _ = self.borrow(base, true);
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![Ty::Tuple(vec![
                                key,
                                Ty::Ref {
                                    mutable: true,
                                    inner: Box::new(val),
                                },
                            ])],
                        };
                    }
                    // ---- B9.2c：Map 的迭代入口，返回 Iter 句柄（复用惰性链）----
                    "keys" | "values" | "pairs" => {
                        if !args.is_empty() {
                            self.err("LX0210", format!("`{name}` 不接受参数"));
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        // 迭代器直接扫桶数组，等价一次不可变借用：存活期间
                        // insert/remove/clear 会重排甚至释放桶数组，落 LX0217。
                        let _ = self.borrow(base, false);
                        let out = match name {
                            "keys" => key,
                            "values" => val,
                            _ => Ty::Tuple(vec![key, val]),
                        };
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![out],
                        };
                    }
                    "iter" => {
                        // Set 在代码生成里就是 Map(K, Bool)，`iter` 在两者上含义不同
                        // （元素 / 键），无法只靠接收者类型区分，所以 Map 上不给这个名字。
                        self.err(
                            "LX0220",
                            "`Map` 上请用 `keys()` / `values()` / `pairs()`（`iter()` 属于 `Set`）",
                        );
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        for a in args {
                            let _ = self.expr(a, None);
                        }
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![key],
                        };
                    }
                    _ => {}
                }
            }
            if tname == "MapEntry" && targs.len() == 2 {
                let key = targs[0].clone();
                let val = targs[1].clone();
                // 句柄持有表的可变借用；结果（`&mut V` 或新句柄）要把这份借用
                // 接着挂到绑定上，否则 `let r = e.or_insert(v)` 之后还能改表
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                    if let Some(ids) = self.carriers.get(&local).cloned() {
                        self.pending_borrows.extend(ids);
                    }
                }
                let roots = self.entry_guard_roots(base);
                match name {
                    "or_insert" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`or_insert` 需要 1 个参数");
                        }
                        let before = self.accesses.len();
                        if let Some(a) = args.first() {
                            let vt = self.expr(a, Some(&val));
                            self.eq_or_report(&vt, &val, "`or_insert` 的值类型不匹配");
                        }
                        self.check_entry_arg_writes(&roots, before, "or_insert");
                        return Ty::Ref {
                            mutable: true,
                            inner: Box::new(val),
                        };
                    }
                    "or_insert_with" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`or_insert_with` 需要 1 个参数（默认值闭包）");
                        }
                        let want = Ty::Fn {
                            is_mut: false,
                            params: vec![],
                            ret: Box::new(val.clone()),
                        };
                        self.pending_captures.clear();
                        let before = self.accesses.len();
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&want));
                            if !self.fn_shape_ok(&at, &want) {
                                self.err("LX0211", "`or_insert_with` 需要一个 `fn(): V` 闭包");
                            }
                        }
                        let caps = std::mem::take(&mut self.pending_captures);
                        self.check_entry_captures(&roots, &caps, "or_insert_with");
                        self.check_entry_arg_writes(&roots, before, "or_insert_with");
                        return Ty::Ref {
                            mutable: true,
                            inner: Box::new(val),
                        };
                    }
                    "and_modify" => {
                        if args.len() != 1 {
                            self.err("LX0210", "`and_modify` 需要 1 个参数（闭包）");
                        }
                        let want = Ty::Fn {
                            is_mut: false,
                            params: vec![Ty::Ref {
                                mutable: true,
                                inner: Box::new(val.clone()),
                            }],
                            ret: Box::new(Ty::Unit),
                        };
                        self.pending_captures.clear();
                        let before = self.accesses.len();
                        if let Some(a) = args.first() {
                            let at = self.expr(a, Some(&want));
                            if !self.fn_shape_ok(&at, &want) {
                                self.err("LX0211", "`and_modify` 需要一个 `fn(&mut V)` 闭包");
                            }
                        }
                        let caps = std::mem::take(&mut self.pending_captures);
                        self.check_entry_captures(&roots, &caps, "and_modify");
                        self.check_entry_arg_writes(&roots, before, "and_modify");
                        return Ty::Named {
                            name: "MapEntry".into(),
                            args: vec![key, val],
                        };
                    }
                    _ => {}
                }
            }
            if tname == "Set" && targs.len() == 1 {
                let elem = targs[0].clone();
                match name {
                    // ---- B9.2c：Set 的迭代入口（Set 即 Map(T, Bool)，吐键）----
                    "iter" | "keys" => {
                        if !args.is_empty() {
                            self.err("LX0210", format!("`{name}` 不接受参数"));
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        let _ = self.borrow(base, false);
                        return Ty::Named {
                            name: "Iter".into(),
                            args: vec![elem],
                        };
                    }
                    "len" | "is_empty" => {
                        if !args.is_empty() {
                            self.err("LX0210", format!("`{name}` 不接受参数"));
                        }
                        if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        return if name == "len" {
                            Ty::Int(IntTy::Usize)
                        } else {
                            Ty::Bool
                        };
                    }
                    "clear" => {
                        if !args.is_empty() {
                            self.err("LX0210", "`clear` 不接受参数");
                        }
                        self.require_base_writable(base);
                        return Ty::Unit;
                    }
                    "insert" | "contains" | "remove" => {
                        let mutating = name != "contains";
                        if args.len() != 1 {
                            self.err("LX0210", format!("`{name}` 需要 1 个参数"));
                            return Ty::Bool;
                        }
                        if mutating {
                            if let Some(idx) = self.root_local(base) {
                                self.require_writable(idx);
                            }
                            self.point += 1;
                            if let Some((local, path)) = self.place_path(base) {
                                self.access(local, path, AccessKind::Write);
                            }
                            self.point += 1;
                            let _ = self.borrow(base, true);
                        } else if let Some((local, path)) = self.place_path(base) {
                            self.access(local, path, AccessKind::Read);
                        }
                        let et = self.expr(&args[0], Some(&elem));
                        self.eq_or_report(&et, &elem, &format!("`{name}` 的元素类型不匹配"));
                        return Ty::Bool;
                    }
                    _ => {}
                }
            }
        }
        // Impl 键设计 v1 §5.1：先查具体实例指纹键（可能有专属 impl），
        // 未命中再回落裸名键（泛型声明 / open-args 的目标）。
        let fp = impl_key(&deref);
        let lookup = fp
            .as_ref()
            .filter(|fp| {
                self.methods
                    .contains_key(&((*fp).clone(), name.to_string()))
            })
            .cloned()
            .unwrap_or_else(|| key.clone());
        if !self
            .methods
            .contains_key(&(lookup.clone(), name.to_string()))
        {
            // 结构体字段存了函数值：`h.cb(3)` 是间接调用字段里的 `fn(...)`，
            // 不是方法调用。字段类型在 `deref` 上查，命中就按函数值调用口径检查。
            let field_fn = self
                .struct_field_ty_of(&deref, name)
                .filter(|t| matches!(t, Ty::Fn { .. }));
            if let Some(Ty::Fn {
                is_mut,
                params,
                ret,
            }) = field_fn
            {
                if labels.iter().any(|l| l.is_some()) {
                    self.err(
                        "LX0345",
                        "经函数值调用不支持命名实参：标签与默认值只存在于声明上，不在函数类型里；请改用位置实参（默认值不会注入）",
                    );
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    return (*ret).clone();
                }
                if args.len() != params.len() {
                    self.err(
                        "LX0210",
                        format!("需要 {} 个参数，实际给了 {}", params.len(), args.len()),
                    );
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    return (*ret).clone();
                }
                let mut actual = Vec::new();
                for (a, p) in args.iter().zip(params.iter()) {
                    self.point += 1;
                    self.fn_end = self.fn_end.max(self.point);
                    let at = self.expr(a, Some(p));
                    self.unit_arg_error(&at, p, Some(a));
                    self.eq_or_report(&at, p, "参数类型不匹配");
                    actual.push(at);
                }
                if is_mut {
                    match self.root_local(base) {
                        Some(idx) => self.check_mutable(idx),
                        None => self.err("LX0204", "调用 `fn mut` 需要一个可变的闭包变量"),
                    }
                }
                return (*ret).clone();
            }
            self.err(
                "LX0220",
                format!("类型 `{}` 上没有方法 `{name}`", deref.render()),
            );
            for a in args {
                let _ = self.expr(a, None);
            }
            return Ty::Error;
        }
        self.user_method(&lookup, name, args, labels, call_span, base, &deref)
    }

    /// 用户 `impl` 里声明的方法（含给内建类型写的 impl）。
    /// 调用方负责先确认 `methods` 表里有 `(key, name)`。
    /// `&dyn Trait` / `&mut dyn Trait` 上的方法调用：查 trait 及其父 trait 的方法签名，
    /// 复用 user_method 做参数归一/类型检查/借用登记。返回类型直接取签名（对象安全已禁 `Self`）。
    /// 内建 trait object 方法（`Display::to_string` / `Hash::hash` / `Eq::eq`）的
    /// 参数检查与返回类型；方法名不匹配返回 None。
    fn dyn_builtin_method_call(
        &mut self,
        owner: &str,
        name: &str,
        args: &[Expr],
        labels: &[Option<String>],
        call_span: Span,
        base: &Expr,
        deref: &Ty,
    ) -> Option<Ty> {
        let (ret, params, pnames): (Ty, Vec<Ty>, Vec<Option<String>>) = match (owner, name) {
            ("Display", "to_string") => (Ty::Str, Vec::new(), vec![]),
            ("Hash", "hash") => (
                Ty::Int(IntTy::U64),
                vec![Ty::Int(IntTy::U64)],
                vec![Some("seed".to_string())],
            ),
            ("Eq", "eq") => (
                Ty::Bool,
                vec![Ty::Ref {
                    mutable: false,
                    inner: Box::new(Ty::Dyn {
                        trait_name: "Eq".to_string(),
                        trait_args: Vec::new(),
                        bindings: Vec::new(),
                        parts: vec![("Eq".to_string(), Vec::new())],
                    }),
                }],
                vec![Some("other".to_string())],
            ),
            ("Ord", "cmp") => {
                let ord_ty = self
                    .enums
                    .keys()
                    .find(|k| k.as_str() == "Ordering" || k.ends_with("::Ordering"))
                    .cloned()
                    .unwrap_or_else(|| "Ordering".to_string());
                (
                    Ty::Named {
                        name: ord_ty,
                        args: Vec::new(),
                    },
                    vec![Ty::Ref {
                        mutable: false,
                        inner: Box::new(Ty::Dyn {
                            trait_name: "Ord".to_string(),
                            trait_args: Vec::new(),
                            bindings: Vec::new(),
                            parts: vec![("Ord".to_string(), Vec::new())],
                        }),
                    }],
                    vec![Some("other".to_string())],
                )
            }
            _ => return None,
        };
        let n = params.len();
        let m = MethodInfo {
            own_generics: Vec::new(),
            target_generics: Vec::new(),
            bounds: Vec::new(),
            target_bounds: Vec::new(),
            self_kind: Some(SelfKind::Ref),
            params,
            param_names: pnames,
            param_labels: vec![false; n],
            param_defaults: (0..n).map(|_| None).collect(),
            ret,
            span: call_span,
            is_blocking: false,
            is_async: false,
            from_core: false,
        };
        let key = format!("__dyn_builtin__{owner}");
        self.methods.insert((key.clone(), name.to_string()), m);
        let out = self.user_method(&key, name, args, labels, call_span, base, deref);
        self.methods.remove(&(key, name.to_string()));
        Some(out)
    }

    fn dyn_method_call(
        &mut self,
        tr: &str,
        bindings: &[(String, Ty)],
        recv: &Ty,
        name: &str,
        args: &[Expr],
        labels: &[Option<String>],
        call_span: Span,
        base: &Expr,
        deref: &Ty,
    ) -> Ty {
        let recv_mut = matches!(recv, Ty::Ref { mutable: true, inner, .. } if matches!(**inner, Ty::Dyn { .. }))
            || matches!(recv, Ty::Dyn { .. });
        let shown = self.dyn_display(tr);
        let is_builtin = matches!(tr, "Display" | "Eq" | "Hash" | "Ord");
        if is_builtin {
            if let Some(out) =
                self.dyn_builtin_method_call(tr, name, args, labels, call_span, base, deref)
            {
                return out;
            }
            let hint = match tr {
                "Display" => "`to_string()`",
                "Hash" => "`hash(seed)`",
                "Eq" => "`eq(other)`",
                "Ord" => "`cmp(other)`",
                _ => "",
            };
            self.err(
                "LX0246",
                format!("内建 trait `{tr}` 的 trait object 上没有方法 `{name}`（可用：{hint}）"),
            );
            for a in args {
                let _ = self.expr(a, None);
            }
            return Ty::Error;
        }
        let mut chain = vec![tr.to_string()];
        for a in self.dyn_ancestors_of(tr) {
            if !chain.contains(&a) {
                chain.push(a);
            }
        }
        let mut found: Vec<(String, FnSig)> = Vec::new();
        for t in &chain {
            if let Some(sig) = self
                .trait_method_sigs
                .get(t)
                .and_then(|m| m.get(name))
                .cloned()
            {
                if !found.iter().any(|(x, _)| x == t) {
                    found.push((t.clone(), sig));
                }
            }
        }
        if found.is_empty() {
            let builder = match name {
                "to_string" if self.trait_implies(tr, "Display") => Some("Display"),
                "hash" if self.trait_implies(tr, "Hash") => Some("Hash"),
                "eq" if self.trait_implies(tr, "Eq") => Some("Eq"),
                "cmp" if self.trait_implies(tr, "Ord") => Some("Ord"),
                _ => None,
            };
            if let Some(owner) = builder {
                if let Some(out) =
                    self.dyn_builtin_method_call(owner, name, args, labels, call_span, base, deref)
                {
                    return out;
                }
            }
            self.err(
                "LX0246",
                format!(
                    "`&dyn {shown}` 上不能调用方法 `{name}`：trait `{shown}` 及其父 trait 都未声明它"
                ),
            );
            for a in args {
                let _ = self.expr(a, None);
            }
            return Ty::Error;
        }
        if found.len() > 1 {
            let names: Vec<String> = found.iter().map(|(t, _)| t.clone()).collect();
            self.err(
                "LX0262",
                format!(
                    "`&dyn {shown}` 调用方法 `{name}` 有歧义：{} 都声明了它",
                    names.join("、")
                ),
            );
            for a in args {
                let _ = self.expr(a, None);
            }
            return Ty::Error;
        }
        let (decl_tr, sig) = found.remove(0);
        if !sig.generics.is_empty() {
            self.err(
                "LX0264",
                format!(
                    "trait `{decl_tr}` 的方法 `{name}` 不满足对象安全：泛型方法不能用于 trait object"
                ),
            );
            for a in args {
                let _ = self.expr(a, None);
            }
            return Ty::Error;
        }
        let self_kind = sig.params.iter().find_map(|p| p.self_kind);
        if !matches!(self_kind, Some(SelfKind::Ref) | Some(SelfKind::RefMut)) {
            self.err(
                "LX0264",
                format!("trait `{decl_tr}` 的方法 `{name}` 不满足对象安全：接收者必须是 `&self` 或 `&mut self`"),
            );
            for a in args {
                let _ = self.expr(a, None);
            }
            return Ty::Error;
        }
        if matches!(self_kind, Some(SelfKind::RefMut)) && !recv_mut {
            self.err(
                "LX0204",
                format!("`{decl_tr}::{name}` 需要 `&mut self`，只能通过 `&mut dyn {shown}` 调用（当前是不可变胖指针）"),
            );
        }
        let saved_self = self.cur_self_param.take();
        let saved_assoc = std::mem::take(&mut self.cur_assoc);
        // 绑定里的关联类型（含默认值与祖先 trait 的绑定）在签名 lowering 时可见
        for (n, t) in bindings {
            self.cur_assoc.insert(n.clone(), t.clone());
        }
        let call_generics = self.cur_generics.clone();
        let mut params = Vec::new();
        for p in &sig.params {
            if p.self_kind.is_some() {
                continue;
            }
            params.push(match &p.ty {
                Some(t) => self.lower_ty(t, &call_generics, sig.span),
                None => Ty::Error,
            });
        }
        let ret = sig
            .ret
            .as_ref()
            .map(|t| self.lower_ty(t, &call_generics, sig.span))
            .unwrap_or(Ty::Unit);
        self.cur_self_param = saved_self;
        self.cur_assoc = saved_assoc;
        let (param_names, param_labels, param_defaults) = param_meta(&sig.params);
        let m = MethodInfo {
            own_generics: Vec::new(),
            target_generics: Vec::new(),
            bounds: Vec::new(),
            target_bounds: Vec::new(),
            self_kind: if matches!(self_kind, Some(SelfKind::RefMut)) && !recv_mut {
                Some(SelfKind::Ref)
            } else {
                self_kind
            },
            params,
            param_names,
            param_labels,
            param_defaults,
            ret,
            span: sig.span,
            is_blocking: sig.is_blocking,
            is_async: sig.is_async,
            from_core: false,
        };
        let key = format!("__dyn__{tr}");
        self.methods.insert((key.clone(), name.to_string()), m);
        let out = self.user_method(&key, name, args, labels, call_span, base, deref);
        self.methods.remove(&(key, name.to_string()));
        out
    }

    fn user_method(
        &mut self,
        key: &str,
        name: &str,
        args: &[Expr],
        labels: &[Option<String>],
        call_span: Span,
        base: &Expr,
        deref: &Ty,
    ) -> Ty {
        let mut m = self.methods[&(key.to_string(), name.to_string())].clone();
        let out_ret = if m.is_async {
            Ty::Future(Box::new(m.ret.clone()))
        } else {
            m.ret.clone()
        };
        // §17.5：blocking 方法同码检查（E0214 / E0520 框架）
        if m.is_blocking && self.in_drop_body > 0 {
            self.err(
                "E0214",
                format!("`drop` 内不得调用 blocking fn `{name}`（§17.5/§5.5：清理段禁止阻塞）"),
            );
        }
        if m.is_blocking && self.in_async > 0 && self.task_body_depth == 0 {
            self.err(
                "E0520",
                format!(
                    "async 上下文不得直接调用 blocking fn `{name}`，请改用 `spawn_blocking`（§17.5）"
                ),
            );
        }
        if m.self_kind.is_none() {
            self.err(
                "LX0246",
                format!("`{key}::{name}` 是没有 `self` 的关联函数，请用 `{key}::{name}(...)` 调用"),
            );
            for a in args {
                let _ = self.expr(a, None);
            }
            return out_ret.clone();
        }
        if !m.target_generics.is_empty() {
            let margs = ty_args(&deref, &key);
            if !margs.is_empty() {
                m.params = m
                    .params
                    .iter()
                    .map(|p| substitute(&m.target_generics, &margs, p))
                    .collect();
                m.ret = substitute(&m.target_generics, &margs, &m.ret);
                // `impl<T: Ord> Vec<T>`：接收者的实参必须满足 impl 头上的约束
                self.check_target_bounds(&m, &margs);
            }
        }
        // 泛型 impl 替换后的返回类型（异步方法仅限非泛型 impl，这里不影响 async 口径）
        let out_ret = if m.is_async {
            Ty::Future(Box::new(m.ret.clone()))
        } else {
            m.ret.clone()
        };
        match m.self_kind {
            Some(SelfKind::RefMut) => {
                let _ = self.borrow(base, true);
            }
            Some(SelfKind::Ref) => {
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
            }
            Some(SelfKind::Static) => {}
            Some(SelfKind::Value) => {
                let ct = self.class(&deref);
                if !ct.is_copy() {
                    self.consume_base(base);
                }
            }
            None => {}
        }
        // 返回值里带引用（`get` / `get_mut` / `min` 这类借出口径）时，借用要
        // 挂到调用结果上：区间由结果持有者决定，期间写接收者会落借用冲突。
        // `&mut self` 方法已经在上面登记过独占借用，避免重复。
        if let Some(mutable) = ret_borrow_kind(&m.ret) {
            let already = mutable && matches!(m.self_kind, Some(SelfKind::RefMut));
            if !already {
                self.borrow_escape(base, mutable);
            }
        }
        // 命名实参 + 默认值归一（与自由函数同一套规则）
        let mut owned_args: Vec<Expr> = args.to_vec();
        let mut pre: Vec<Option<Ty>> = Vec::new();
        if m.param_names.len() == m.params.len() {
            let target = format!("方法 `{name}`");
            // 合成块里的调用点要写成 `base.name(...)`，接收者不能丢
            let callee = Expr::new(
                ExprKind::Field {
                    base: Box::new(base.clone()),
                    name: name.to_string(),
                },
                call_span,
            );
            match self.normalize_call(
                CallMeta {
                    names: &m.param_names,
                    labels: &m.param_labels,
                    defaults: &m.param_defaults,
                    types: &m.params,
                },
                args,
                labels,
                &callee,
                call_span,
                &target,
            ) {
                NormOutcome::NotApplicable => {}
                NormOutcome::Failed => {
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    return out_ret.clone();
                }
                NormOutcome::Done {
                    args: normalized,
                    pre: pre_types,
                    lowered,
                } => {
                    self.lowered
                        .insert((call_span.start, call_span.end), lowered);
                    owned_args = normalized;
                    pre = pre_types;
                }
            }
        }
        let args: &[Expr] = &owned_args;
        if args.len() != m.params.len() {
            self.err(
                "LX0210",
                format!(
                    "方法 `{name}` 需要 {} 个参数，实际给了 {}",
                    m.params.len(),
                    args.len()
                ),
            );
            for a in args {
                let _ = self.expr(a, None);
            }
            return out_ret.clone();
        }
        if m.own_generics.is_empty() {
            for (i, (a, p)) in args.iter().zip(m.params.iter()).enumerate() {
                if pre.get(i).is_some_and(|t| t.is_some()) {
                    continue;
                }
                let at = self.expr(a, Some(p));
                self.unit_arg_error(&at, p, Some(a));
                self.eq_or_report(&at, p, "参数类型不匹配");
            }
            return out_ret.clone();
        }
        // 方法自身的 `U`：从实参推断，检查 bound，再替换签名
        let mut actual = Vec::new();
        for (i, (a, p)) in args.iter().zip(m.params.iter()).enumerate() {
            if let Some(t) = pre.get(i).and_then(|t| t.clone()) {
                actual.push(t);
                continue;
            }
            self.point += 1;
            self.fn_end = self.fn_end.max(self.point);
            let at = self.expr(a, Some(p));
            actual.push(at);
        }
        let info = FnInfo {
            generics: m.own_generics.clone(),
            bounds: m.bounds.clone(),
            params: m.params.clone(),
            param_names: m.param_names.clone(),
            param_labels: m.param_labels.clone(),
            param_defaults: m.param_defaults.clone(),
            ret: m.ret.clone(),
            span: m.span,
            is_blocking: m.is_blocking,
            is_async: false,
            is_extern: false,
            ffi: None,
        };
        let r = self.check_generic_call(&info, &m.params, &actual, base, args);
        if m.is_async {
            Ty::Future(Box::new(r))
        } else {
            r
        }
    }

    /// `impl<T: Ord> Vec<T>` 的调用点约束校验：把接收者/目标的实参代进
    /// impl 头上声明的每个 `参数: trait`，不满足就报 LX0249。
    fn check_target_bounds(&mut self, m: &MethodInfo, margs: &[Ty]) {
        if m.target_bounds.is_empty() {
            return;
        }
        let mut bad: Vec<(Ty, String, String)> = Vec::new();
        for (g, bs) in &m.target_bounds {
            let Some(idx) = m.target_generics.iter().position(|x| x == g) else {
                continue;
            };
            let Some(arg) = margs.get(idx).cloned() else {
                continue;
            };
            if arg.is_error() {
                continue;
            }
            for b in bs {
                if !self.satisfies(&arg, b) {
                    bad.push((arg.clone(), g.clone(), b.clone()));
                }
            }
        }
        for (arg, g, b) in bad {
            self.err(
                "LX0249",
                format!("类型 {} 不满足约束 `{g}: {b}`", arg.render()),
            );
        }
    }

    /// `Type::func(args)`：没有 `self` 的关联函数
    fn assoc_call(
        &mut self,
        tyname: &str,
        name: &str,
        m: &MethodInfo,
        args: &[Expr],
        labels: &[Option<String>],
        callee: &Expr,
    ) -> Ty {
        let call_span = self.cur_span;
        let out_ret = if m.is_async {
            Ty::Future(Box::new(m.ret.clone()))
        } else {
            m.ret.clone()
        };
        // 命名实参 + 默认值归一（与自由函数、方法同一套规则）
        let mut owned_args: Vec<Expr> = args.to_vec();
        let mut pre: Vec<Option<Ty>> = Vec::new();
        if m.param_names.len() == m.params.len() {
            let target = format!("关联函数 `{tyname}::{name}`");
            match self.normalize_call(
                CallMeta {
                    names: &m.param_names,
                    labels: &m.param_labels,
                    defaults: &m.param_defaults,
                    types: &m.params,
                },
                args,
                labels,
                callee,
                call_span,
                &target,
            ) {
                NormOutcome::NotApplicable => {}
                NormOutcome::Failed => {
                    for a in args {
                        let _ = self.expr(a, None);
                    }
                    return out_ret.clone();
                }
                NormOutcome::Done {
                    args: normalized,
                    pre: pre_types,
                    lowered,
                } => {
                    self.lowered
                        .insert((call_span.start, call_span.end), lowered);
                    owned_args = normalized;
                    pre = pre_types;
                }
            }
        }
        let args: &[Expr] = &owned_args;
        if args.len() != m.params.len() {
            self.err(
                "LX0210",
                format!(
                    "关联函数 `{tyname}::{name}` 需要 {} 个参数，实际给了 {}",
                    m.params.len(),
                    args.len()
                ),
            );
            for a in args {
                let _ = self.expr(a, None);
            }
            return out_ret.clone();
        }
        let mut map: HashMap<String, Ty> = HashMap::new();
        let mut actual = Vec::new();
        if m.target_generics.is_empty() {
            for (i, (a, p)) in args.iter().zip(m.params.iter()).enumerate() {
                if let Some(t) = pre.get(i).and_then(|t| t.clone()) {
                    actual.push(t);
                    continue;
                }
                actual.push(self.expr(a, Some(p)));
            }
        } else {
            for (i, (a, p)) in args.iter().zip(m.params.iter()).enumerate() {
                if let Some(t) = pre.get(i).and_then(|t| t.clone()) {
                    unify(p, &t, &mut map);
                    actual.push(t);
                    continue;
                }
                // 还推断不出的目标类型参数先保留成 Param，供形参里的 fn(…) 提示使用
                let partial: Vec<Ty> = m
                    .target_generics
                    .iter()
                    .map(|g| map.get(g).cloned().unwrap_or_else(|| Ty::Param(g.clone())))
                    .collect();
                let at = if let ExprKind::Closure { params, ret, body } = &a.kind {
                    if let Ty::Fn {
                        params: dparams, ..
                    } = p
                    {
                        // 闭包字面量：按声明形参（`fn(usize): T`）只约束参数类型，
                        // 返回类型交给闭包体 / 标注推出；否则 `T` 会把期望类型钉成未知泛型
                        let given: Vec<Ty> = dparams
                            .iter()
                            .map(|t| substitute(&m.target_generics, &partial, t))
                            .collect();
                        self.check_closure_given_params(params, ret.as_ref(), body, &given)
                    } else {
                        self.expr(a, None)
                    }
                } else if ty_mentions(p, &m.target_generics) {
                    self.expr(a, None)
                } else {
                    // 形参不含目标类型参数（如 `n: usize`）：照常给期望类型，
                    // 让字面量实参（`Vec::filled(3, false)` 的 `3`）按形参取宽度
                    self.expr(a, Some(p))
                };
                unify(p, &at, &mut map);
                actual.push(at);
            }
            for g in &m.target_generics {
                if !map.contains_key(g) {
                    self.err(
                        "LX0250",
                        format!("无法从实参推断 `{tyname}` 的泛型实参 `{g}`"),
                    );
                    return Ty::Error;
                }
            }
        }
        let targs: Vec<Ty> = m
            .target_generics
            .iter()
            .map(|g| map.get(g).cloned().unwrap_or(Ty::Error))
            .collect();
        let params: Vec<Ty> = m
            .params
            .iter()
            .map(|p| substitute(&m.target_generics, &targs, p))
            .collect();
        let ret = substitute(&m.target_generics, &targs, &m.ret);
        self.check_target_bounds(m, &targs);
        if m.own_generics.is_empty() {
            for (a, p) in actual.iter().zip(params.iter()) {
                self.unit_arg_error(a, p, None);
                self.eq_or_report(a, p, "参数类型不匹配");
            }
            return if m.is_async {
                Ty::Future(Box::new(ret))
            } else {
                ret
            };
        }
        let info = FnInfo {
            generics: m.own_generics.clone(),
            bounds: m.bounds.clone(),
            params: params.clone(),
            param_names: m.param_names.clone(),
            param_labels: m.param_labels.clone(),
            param_defaults: m.param_defaults.clone(),
            ret: ret.clone(),
            span: m.span,
            is_blocking: m.is_blocking,
            is_async: false,
            is_extern: false,
            ffi: None,
        };
        let r = self.check_generic_call(&info, &params, &actual, callee, args);
        if m.is_async {
            Ty::Future(Box::new(r))
        } else {
            r
        }
    }

    fn struct_lit(
        &mut self,
        path: &Path,
        fields: &[FieldInit],
        rest: Option<&Expr>,
        expected: Option<&Ty>,
    ) -> Ty {
        // `@m::P { }` 整条路径就是结构体；只有整条路径不是结构体时，
        // 才把末段当枚举变体（`@m::C::Red { }`）。
        let (name, variant) = if let Ok(key) = self
            .path_keys(path)
            .into_iter()
            .find(|k| self.structs.contains_key(k))
            .ok_or(())
        {
            (key, None)
        } else if path.len() >= 2 {
            (
                path[path.len() - 2].clone(),
                Some(path[path.len() - 1].clone()),
            )
        } else {
            (path[0].clone(), None)
        };

        // 结构体变量
        if variant.is_none() {
            // 别名不能直接构造（v1 别名只用于类型位置）：给出专门文案，
            // 别让别名名落进「未知类型」误导人
            let alias_key = if path.len() == 1 {
                self.name_keys(&path[0])
                    .into_iter()
                    .find(|k| self.type_aliases.contains_key(k))
            } else {
                self.path_keys(path)
                    .into_iter()
                    .find(|k| self.type_aliases.contains_key(k))
            };
            if alias_key.is_some() {
                self.err(
                    "LX0381",
                    "类型别名不能直接构造结构体字面量：别名只用于类型位置，请写目标类型（`type Text<T> = Widget<T>` 的目标是 `Widget`）",
                );
                return Ty::Error;
            }
            let Some(key) = self.struct_key_of(&name) else {
                self.err("LX0207", format!("未知类型 `{name}`"));
                return Ty::Error;
            };
            let span = self.cur_span;
            if !self.require_visible(&key, span, "类型") {
                return Ty::Error;
            }
            let name = key;
            let Some(info) = self.structs.get(&name).cloned() else {
                self.err("LX0207", format!("未知类型 `{name}`"));
                return Ty::Error;
            };
            let mut used = vec![false; info.fields.len()];
            // 期望类型是 `Pair<f32>` 时先取出实参：字段初值按替换后的类型检查，
            // 否则 `3.0` 会先落成 f64 再与字段的 `T` 对不上。
            let expected_args: Option<Vec<Ty>> = match expected {
                Some(Ty::Named { name: en, args: ea })
                    if *en == name && ea.len() == info.generics.len() =>
                {
                    Some(ea.clone())
                }
                _ => None,
            };
            // 先把每个字段的初值类型求出来，再据此推断泛型实参
            let mut got: Vec<(usize, Ty)> = Vec::new();
            for f in fields {
                match info.fields.iter().position(|(n, _)| *n == f.name) {
                    Some(i) => {
                        used[i] = true;
                        let want = match &expected_args {
                            Some(ea) => substitute(&info.generics, ea, &info.fields[i].1),
                            None => info.fields[i].1.clone(),
                        };
                        let g = match &f.value {
                            Some(v) => self.expr(v, Some(&want)),
                            None => {
                                if let Some(idx) = self.lookup_local(&f.name) {
                                    self.read_local(idx, false)
                                } else {
                                    self.err("LX0206", format!("未定义的名字 `{}`", f.name));
                                    Ty::Error
                                }
                            }
                        };
                        got.push((i, g));
                    }
                    None => self.err("LX0213", format!("结构体 `{name}` 没有字段 `{}`", f.name)),
                }
            }
            let mut inferred = HashMap::new();
            // 期望类型是 `Pair<T>` 时先把泛型实参填进去，字段再校正
            if let Some(Ty::Named { name: en, args: ea }) = expected {
                if *en == name && ea.len() == info.generics.len() {
                    for (gn, a) in info.generics.iter().zip(ea.iter()) {
                        inferred.insert(gn.clone(), a.clone());
                    }
                }
            }
            for (i, g) in &got {
                unify(&info.fields[*i].1, g, &mut inferred);
            }
            // 函数式更新：`..base` 的其余字段从这里搬，所以 base 必须就是本结构体。
            // 泛型实参一并纳入推断（`Pair<i32> { ..p }` 的 T 由 p 定）。
            if let Some(r) = rest {
                let want = Ty::Named {
                    name: name.clone(),
                    args: Vec::new(),
                };
                let bt = self.expr(r, Some(&want));
                match &bt {
                    Ty::Named { name: bn, args: ba } if *bn == name => {
                        for (gn, a) in info.generics.iter().zip(ba.iter()) {
                            match inferred.get(gn).cloned() {
                                Some(prev) => self.eq_or_report(
                                    a,
                                    &prev,
                                    "`..` 基值的泛型实参与字段初值推断不一致",
                                ),
                                None => {
                                    inferred.insert(gn.clone(), a.clone());
                                }
                            }
                        }
                    }
                    Ty::Error => {}
                    _ => self.err(
                        "LX0222",
                        format!("`..` 的基值必须是 `{name}`，实际是 {}", bt.render()),
                    ),
                }
            }
            let mut args = Vec::new();
            for gname in &info.generics {
                match inferred.get(gname) {
                    Some(t) => args.push(t.clone()),
                    None => {
                        self.err(
                            "LX0252",
                            format!("无法从字段初值推断 `{name}` 的泛型实参 `{gname}`"),
                        );
                        args.push(Ty::Error);
                    }
                }
            }
            for (i, g) in &got {
                let want = substitute(&info.generics, &args, &info.fields[*i].1);
                self.eq_or_report(g, &want, "字段初值类型不匹配");
            }
            // P14=B：缺字段但有默认值时注入默认值表达式（泛型实参已解析，可做替换）。
            // 注入的默认值也走类型检查，与显式提供的字段同一口径。
            // 有注入时把完整字段列表存入 self.lowered，供 lower 阶段替换 AST。
            let mut injected_fields: Option<Vec<FieldInit>> = None;
            if rest.is_none() {
                let mut complete: Vec<FieldInit> = fields
                    .iter()
                    .map(|f| FieldInit {
                        name: f.name.clone(),
                        value: f.value.clone(),
                    })
                    .collect();
                for (i, (n, _)) in info.fields.iter().enumerate() {
                    if used[i] {
                        continue;
                    }
                    if let Some(d) = info.field_defaults.get(i).and_then(|d| d.clone()) {
                        let want = substitute(&info.generics, &args, &info.fields[i].1);
                        let g = self.expr(&d, Some(&want));
                        self.eq_or_report(&g, &want, "字段默认值类型不匹配");
                        got.push((i, g));
                        complete.push(FieldInit {
                            name: n.clone(),
                            value: Some(*d),
                        });
                    } else {
                        self.err("LX0212", format!("构造 `{name}` 缺少字段 `{n}`"));
                    }
                }
                if complete.len() > fields.len() {
                    injected_fields = Some(complete);
                }
            }
            if let Some(complete) = injected_fields {
                self.lowered.insert(
                    (self.cur_span.start, self.cur_span.end),
                    crate::lower::Lowered::Fields(complete),
                );
            }
            return Ty::Named { name, args };
        }

        // 结构体变体
        let vname = variant.unwrap_or_default();
        // 变体的函数式更新暂不支持：枚举类型不携带变体信息，静态上无法保证
        // `..base` 与目标同变体，静默拷错字段比不支持更糟。
        if rest.is_some() {
            self.err(
                "LX0226",
                "枚举变体的函数式更新暂不支持：枚举类型不带变体信息，编译器无法保证 `..基值` 与目标同变体；请写全字段",
            );
            return Ty::Error;
        }
        let Some(name) = self
            .keys_for(&name)
            .into_iter()
            .find(|k| self.enums.contains_key(k))
        else {
            self.err("LX0207", format!("未知类型 `{name}`"));
            return Ty::Error;
        };
        let span = self.cur_span;
        if !self.require_visible(&name, span, "类型") {
            return Ty::Error;
        }
        let Some(info) = self.enums.get(&name).cloned() else {
            self.err("LX0207", format!("未知类型 `{name}`"));
            return Ty::Error;
        };
        let Some((_, VarFields::Struct(fs))) = info.variants.iter().find(|(n, _)| *n == vname)
        else {
            self.err("LX0209", format!("`{name}` 没有结构体变体 `{vname}`"));
            return Ty::Error;
        };
        let fs = fs.clone();
        let mut used = vec![false; fs.len()];
        for f in fields {
            match fs.iter().position(|(n, _)| *n == f.name) {
                Some(i) => {
                    used[i] = true;
                    let want = substitute(&info.generics, &[], &fs[i].1);
                    match &f.value {
                        Some(v) => {
                            let got = self.expr(v, Some(&want));
                            self.eq_or_report(&got, &want, "字段初值类型不匹配");
                        }
                        None => {
                            if let Some(idx) = self.lookup_local(&f.name) {
                                let got = self.read_local(idx, false);
                                self.eq_or_report(&got, &want, "字段初值类型不匹配");
                            } else {
                                self.err("LX0206", format!("未定义的名字 `{}`", f.name));
                            }
                        }
                    }
                }
                None => self.err("LX0213", format!("变体 `{vname}` 没有字段 `{}`", f.name)),
            }
        }
        for (i, (n, _)) in fs.iter().enumerate() {
            if !used[i] {
                self.err("LX0212", format!("构造 `{vname}` 缺少字段 `{n}`"));
            }
        }
        Ty::Named {
            name,
            args: Vec::new(),
        }
    }

    fn check_closure(
        &mut self,
        params: &[Param],
        ret: Option<&Type>,
        body: &ClosureBody,
        expected: Option<&Ty>,
    ) -> Ty {
        let expected_fn = match expected {
            Some(Ty::Fn { params, ret, .. }) => Some((params.clone(), Some((**ret).clone()))),
            _ => None,
        };
        self.check_closure_inner(params, ret, body, expected_fn)
    }

    /// 组合子闭包的形状校验：只比对参数与返回类型。
    /// `is_mut` 取决于闭包是否可变捕获外层变量（`sum += x` 这类写法），
    /// 而这些组合子对两种形态都能调用，不能拿它当类型不匹配。
    /// 序列（`Vec<T>` / `&[T]` / `&mut [T]`）上的迭代方法：急切组合子 + `iter` 惰性入口。
    ///
    /// 三者的遍历语义与元素类型一致，且产出物一律是新的 `Vec`（切片只是借用，
    /// 没有独立存储可返回），因此共用一份检查。`name` 不在这批方法里时返回
    /// `Ty::Error` 且不报诊断，由调用方继续分派。
    fn seq_methods(&mut self, name: &str, args: &[Expr], elem: &Ty, base: &Expr) -> Ty {
        let elem = elem.clone();
        match name {
            // ---- B9 v1：急切组合子（仅 Vec；结果类型可确定，不做惰性迭代器）----
            "for_each" => {
                if args.len() != 1 {
                    self.err("LX0210", "`for_each` 需要 1 个闭包参数");
                }
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                let want = Ty::Fn {
                    is_mut: false,
                    params: vec![elem.clone()],
                    ret: Box::new(Ty::Unit),
                };
                if let Some(a) = args.first() {
                    let at = self.expr(a, Some(&want));
                    if !self.fn_shape_ok(&at, &want) {
                        self.err("LX0211", "`for_each` 需要一个 `fn(T)` 闭包");
                    }
                }
                return Ty::Unit;
            }
            "any" | "all" => {
                if args.len() != 1 {
                    self.err("LX0210", format!("`{name}` 需要 1 个闭包参数"));
                }
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                let want = Ty::Fn {
                    is_mut: false,
                    params: vec![elem.clone()],
                    ret: Box::new(Ty::Bool),
                };
                if let Some(a) = args.first() {
                    let at = self.expr(a, Some(&want));
                    if !self.fn_shape_ok(&at, &want) {
                        self.err("LX0211", format!("`{name}` 需要一个 `fn(T): bool` 闭包"));
                    }
                }
                return Ty::Bool;
            }
            "filter" => {
                if args.len() != 1 {
                    self.err("LX0210", "`filter` 需要 1 个闭包参数");
                }
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                let want = Ty::Fn {
                    is_mut: false,
                    params: vec![elem.clone()],
                    ret: Box::new(Ty::Bool),
                };
                if let Some(a) = args.first() {
                    let at = self.expr(a, Some(&want));
                    if !self.fn_shape_ok(&at, &want) {
                        self.err("LX0211", "`filter` 需要一个 `fn(T): bool` 闭包");
                    }
                }
                return Ty::Named {
                    name: "Vec".into(),
                    args: vec![elem.clone()],
                };
            }
            "fold" => {
                if args.len() != 2 {
                    self.err("LX0210", "`fold` 需要 2 个参数（初值与闭包）");
                    return Ty::Error;
                }
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                let acc = self.expr(&args[0], None);
                let want = Ty::Fn {
                    is_mut: false,
                    params: vec![acc.clone(), elem.clone()],
                    ret: Box::new(acc.clone()),
                };
                let at = self.expr(&args[1], Some(&want));
                if !self.fn_shape_ok(&at, &want) {
                    self.err(
                        "LX0211",
                        format!(
                            "`fold` 需要一个 `fn({}, T): {}` 闭包",
                            acc.render(),
                            acc.render()
                        ),
                    );
                }
                return acc;
            }
            // map 的结果元素类型来自闭包体的返回值，不是容器元素类型，
            // 所以要先按参数类型检查闭包、再把推断出的返回类型用作新元素类型
            "map" => {
                if args.len() != 1 {
                    self.err("LX0210", "`map` 需要 1 个闭包参数");
                }
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                let out = args
                    .first()
                    .map(|a| self.closure_ret_of(a, &[elem.clone()], name))
                    .unwrap_or(Ty::Error);
                return Ty::Named {
                    name: "Vec".into(),
                    args: vec![out],
                };
            }
            "reduce" => {
                if args.len() != 1 {
                    self.err("LX0210", "`reduce` 需要 1 个闭包参数");
                }
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                let given = vec![elem.clone(), elem.clone()];
                let out = args
                    .first()
                    .map(|a| self.closure_ret_of(a, &given, name))
                    .unwrap_or(Ty::Error);
                if !self.compatible(&out, &elem) && !out.is_error() {
                    self.err(
                        "LX0211",
                        format!(
                            "`reduce` 的闭包返回值 {} 与元素类型 {} 不符",
                            out.render(),
                            elem.render()
                        ),
                    );
                }
                return Ty::Named {
                    name: "Option".into(),
                    args: vec![elem.clone()],
                };
            }
            "take" | "skip" => {
                if args.len() != 1 {
                    self.err("LX0210", format!("`{name}` 需要 1 个数量参数"));
                }
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                if let Some(a) = args.first() {
                    let n = self.expr(a, None);
                    if !matches!(n, Ty::Int(_) | Ty::Error) {
                        self.err("LX0211", format!("`{name}` 的数量参数需要整数类型"));
                    }
                }
                return Ty::Named {
                    name: "Vec".into(),
                    args: vec![elem.clone()],
                };
            }
            "enumerate" => {
                if !args.is_empty() {
                    self.err("LX0210", "`enumerate` 不接受参数");
                }
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                let pair = Ty::Tuple(vec![Ty::Int(IntTy::Usize), elem.clone()]);
                return Ty::Named {
                    name: "Vec".into(),
                    args: vec![pair],
                };
            }
            "zip" => {
                if args.len() != 1 {
                    self.err("LX0210", "`zip` 需要 1 个 `Vec` 或切片参数");
                }
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                let other_raw = args
                    .first()
                    .map(|a| self.expr(a, None))
                    .unwrap_or(Ty::Error);
                // 参数可以是 `Vec<U>`，也可以是切片（含 `&[U]` 引用形态）：句柄字段同名
                let other = match &other_raw {
                    Ty::Ref { inner, .. } => (**inner).clone(),
                    t => t.clone(),
                };
                let o = match &other {
                    Ty::Named { name: n2, args: a2 } if n2 == "Vec" && a2.len() == 1 => {
                        a2[0].clone()
                    }
                    Ty::Slice(u) => u.as_ref().clone(),
                    Ty::Error => Ty::Error,
                    _ => {
                        self.err(
                            "LX0211",
                            format!(
                                "`zip` 需要一个 `Vec<U>` 或 `&[U]`，实际是 `{}`",
                                other_raw.render()
                            ),
                        );
                        Ty::Unit
                    }
                };
                let pair = Ty::Tuple(vec![elem, o]);
                return Ty::Named {
                    name: "Vec".into(),
                    args: vec![pair],
                };
            }
            "iter_mut" => {
                if !args.is_empty() {
                    self.err("LX0210", "`iter_mut` 不接受参数");
                }
                // 可写性由下面的 `borrow(base, true)` 统一校验（`let mut` / `&mut [T]`）
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                // 可变迭代器持有元素地址，等价一次独占借用：迭代器存活期间
                // 源的结构改动（push/clear/下标赋值）落 LX0217，读落 LX0216。
                let _ = self.borrow(base, true);
                return Ty::Named {
                    name: "Iter".into(),
                    args: vec![Ty::Ref {
                        mutable: true,
                        inner: Box::new(elem.clone()),
                    }],
                };
            }
            "iter" => {
                if !args.is_empty() {
                    self.err("LX0210", "`iter` 不接受参数");
                }
                if let Some((local, path)) = self.place_path(base) {
                    self.access(local, path, AccessKind::Read);
                }
                // 惰性迭代器按引用遍历源向量，等价于一次不可变借用：
                // 迭代器存活期间再写向量（push/clear/下标赋值）会落 LX0217。
                let _ = self.borrow(base, false);
                return Ty::Named {
                    name: "Iter".into(),
                    args: vec![elem.clone()],
                };
            }
            _ => Ty::Error,
        }
    }

    fn fn_shape_ok(&mut self, at: &Ty, want: &Ty) -> bool {
        let (params, ret) = match want {
            Ty::Fn { params, ret, .. } => (params, ret),
            _ => return self.compatible(at, want),
        };
        match at {
            Ty::Fn {
                params: p, ret: r, ..
            } => {
                if p.len() != params.len() {
                    return false;
                }
                p.iter()
                    .zip(params.iter())
                    .all(|(a, b)| self.compatible(a, b) || a.is_error())
                    && (self.compatible(r, ret) || r.is_error())
            }
            _ => false,
        }
    }

    /// 组合子专用：按给定的参数类型检查闭包，返回它推断出来的返回类型。
    /// 参数标注与容器元素类型不符时同样报 LX0211。
    fn closure_ret_of(&mut self, a: &Expr, given: &[Ty], who: &str) -> Ty {
        let t = match &a.kind {
            ExprKind::Closure { params, ret, body } => {
                self.check_closure_given_params(params, ret.as_ref(), body, given)
            }
            _ => self.expr(a, None),
        };
        match t {
            Ty::Fn { params, ret, .. } => {
                for (i, p) in params.iter().enumerate() {
                    if let Some(g) = given.get(i) {
                        if !self.compatible(p, g) && !p.is_error() {
                            self.err(
                                "LX0211",
                                format!(
                                    "`{who}` 的闭包第 {} 个参数类型 {} 与元素类型 {} 不符",
                                    i + 1,
                                    p.render(),
                                    g.render()
                                ),
                            );
                        }
                    }
                }
                *ret
            }
            Ty::Error => Ty::Error,
            other => {
                self.err(
                    "LX0211",
                    format!("`{who}` 需要一个闭包，实际是 `{}`", other.render()),
                );
                Ty::Error
            }
        }
    }

    /// 参数类型已经定下来、返回类型要等闭包体算出来才知道。
    /// `map` 这类组合子的结果元素类型就是这么反推出来的。
    fn check_closure_given_params(
        &mut self,
        params: &[Param],
        ret: Option<&Type>,
        body: &ClosureBody,
        given: &[Ty],
    ) -> Ty {
        self.check_closure_inner(params, ret, body, Some((given.to_vec(), None)))
    }

    /// `expected_fn` 的第二项是 `None` 表示"只约束参数、返回类型待推断"
    fn check_closure_inner(
        &mut self,
        params: &[Param],
        ret: Option<&Type>,
        body: &ClosureBody,
        expected_fn: Option<(Vec<Ty>, Option<Ty>)>,
    ) -> Ty {
        let mut param_tys = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let ann = p.ty.as_ref().map(|t| self.lower_ty(t, &[], self.cur_span));
            let ty = match (ann, expected_fn.as_ref()) {
                (Some(t), _) => t,
                (None, Some((ps, _))) if i < ps.len() => ps[i].clone(),
                _ => {
                    self.err(
                        "LX0214",
                        "无法推断闭包参数类型，请标注类型或在有 `fn(...)` 期望类型的位置使用",
                    );
                    Ty::Error
                }
            };
            param_tys.push(ty);
        }
        let declared_ret = match (
            ret.map(|t| self.lower_ty(t, &[], self.cur_span)),
            expected_fn.as_ref(),
        ) {
            (Some(t), _) => Some(t),
            (None, Some((_, Some(r)))) => Some(r.clone()),
            _ => None,
        };
        let infer_ret = declared_ret.is_none() && matches!(body, ClosureBody::Block(_));
        let ret_ty = if infer_ret {
            Ty::Error
        } else {
            declared_ret.clone().unwrap_or(Ty::Unit)
        };

        let base_depth = self.scopes.len();
        self.scope_locals.push(self.locals.len());
        self.scopes.push(HashMap::new());
        self.frames.push(Frame {
            base_depth,
            captures: Vec::new(),
        });
        for (i, p) in params.iter().enumerate() {
            let name = p.name.clone().unwrap_or_else(|| format!("_{i}"));
            self.declare_local(&name, param_tys[i].clone(), p.is_mut, false, p.span);
        }
        // 闭包体不参与外层 return；也不能借用外层循环的 break/continue
        let saved_ret = std::mem::replace(&mut self.ret_ty, ret_ty.clone());
        let saved_infer_ret = std::mem::replace(&mut self.infer_closure_ret, infer_ret);
        let saved_loop = std::mem::replace(&mut self.in_loop, false);
        let saved_breaks = std::mem::take(&mut self.break_stack);
        // M7：闭包体是自己的「函数体顶层」——nest_depth 从 0 重新计
        //（否则 spawn 任务体的挂起点会被误判为嵌套块）
        let saved_depth = std::mem::replace(&mut self.nest_depth, 0);
        let body_ty = match body {
            ClosureBody::Expr(e) => self.expr(e, Some(&ret_ty)),
            ClosureBody::Block(b) => self.block(b, Some(&ret_ty)),
        };
        self.nest_depth = saved_depth;
        self.break_stack = saved_breaks;
        self.in_loop = saved_loop;
        self.infer_closure_ret = saved_infer_ret;
        let inferred_ret = if infer_ret && !self.ret_ty.is_error() {
            Some(self.ret_ty.clone())
        } else {
            None
        };
        self.ret_ty = saved_ret;
        let frame = self.frames.pop();
        let mut is_mut = false;
        if let Some(f) = frame {
            // §5.2：闭包的捕获环境是堆对象，比被借用者的栈帧活得久——
            // 捕获 `&mut` 就相当于把它存了起来，之后 `*r = …` 会写进已退栈的位置
            //（`spawn` 的可变捕获已有 E0502，这里补闭包这条）。
            if !self.in_std() {
                for (idx, _) in &f.captures {
                    if matches!(
                        self.locals.get(*idx).map(|l| &l.ty),
                        Some(Ty::Ref { mutable: true, .. })
                    ) {
                        self.err(
                            "LX0303",
                            "闭包不能捕获 `&mut` 引用：捕获环境是堆对象，会比被借用者活得久；需要写回就用 `&mut` 形参或直接在下标上赋值",
                        );
                        break;
                    }
                }
            }
            is_mut = f.captures.iter().any(|(_, m)| *m);
            self.pending_captures = f.captures.clone();
        }
        self.check_unclosed();
        self.scope_locals.pop();
        self.scopes.pop();

        let final_ret = match declared_ret {
            Some(r) => {
                if !self.compatible(&body_ty, &r) && !body_ty.is_error() {
                    self.err(
                        "LX0211",
                        format!(
                            "闭包体类型 {} 与声明的返回类型 {} 不符",
                            body_ty.render(),
                            r.render()
                        ),
                    );
                }
                r
            }
            // 未声明返回类型时由闭包体推断；块体显式 `return` 优先按 return 表达式定返回类型
            None => match inferred_ret {
                Some(t) => {
                    if !matches!(body_ty, Ty::Never | Ty::Unit | Ty::Error)
                        && !self.compatible(&body_ty, &t)
                    {
                        self.err(
                            "LX0211",
                            format!(
                                "闭包块尾类型 {} 与 return 类型 {} 不符",
                                body_ty.render(),
                                t.render()
                            ),
                        );
                    }
                    t
                }
                None => match body_ty {
                    Ty::Never => Ty::Unit,
                    t => t,
                },
            },
        };
        Ty::Fn {
            is_mut,
            params: param_tys,
            ret: Box::new(final_ret),
        }
    }

    // ---- 小工具 --------------------------------------------------------

    /// 反查局部量编号对应的名字（E0503 的诊断消息用）
    fn local_name(&self, idx: usize) -> Option<String> {
        for scope in &self.scopes {
            for (name, i) in scope {
                if *i == idx {
                    return Some(name.clone());
                }
            }
        }
        None
    }

    /// 某个类型是否实现了指定 trait（内建 trait 按标量规则判定）。
    fn satisfies(&self, t: &Ty, tr: &str) -> bool {
        if let Some(members) = self.dyn_members_of(tr) {
            return members.iter().all(|m| self.satisfies(t, m));
        }
        match tr {
            "Display" => match t {
                Ty::Int(_) | Ty::Float(_) | Ty::Str | Ty::Char | Ty::Bool => true,
                // 元组逐元素可 Display 时整体可 Display，如 `(1, "hi")`
                Ty::Tuple(items) => items.iter().all(|i| self.satisfies(i, "Display")),
                Ty::Named { name, .. } => self.named_impls_trait(name, "Display"),
                Ty::Dyn { trait_name, .. } => self.trait_implies(trait_name, "Display"),
                Ty::Ref { inner, .. } if matches!(**inner, Ty::Dyn { .. }) => {
                    self.satisfies(inner, "Display")
                }
                Ty::Param(n) => self.param_has_bound(n, "Display"),
                Ty::Error => true,
                _ => false,
            },
            "Eq" => match t {
                Ty::Int(_) | Ty::Bool | Ty::Char | Ty::Str => true,
                Ty::Ref { inner, .. } => self.satisfies(inner, "Eq"),
                Ty::Array(e, _) => self.satisfies(e, "Eq"),
                Ty::Tuple(items) => items.iter().all(|i| self.satisfies(i, "Eq")),
                // 总序蕴含等价：`impl Ord for P {}` 时 `==` 走比较函数的三态结果
                Ty::Named { name, .. } => {
                    self.named_impls_trait(name, "Eq") || self.named_impls_trait(name, "Ord")
                }
                Ty::Dyn { trait_name, .. } => self.trait_implies(trait_name, "Eq"),
                Ty::Param(n) => self.param_has_bound(n, "Eq"),
                Ty::Error => true,
                _ => false,
            },
            // 哈希能力（Map/Set 键设计 v1 §3）。标量与 `str` 内建有 `hash` 方法；
            // 具名类型要 `impl Hash for T { fn hash(&self, seed: u64): u64 }`。
            "Hash" => match t {
                Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Str => true,
                Ty::Ref { inner, .. } => self.satisfies(inner, "Hash"),
                Ty::Named { name, .. } => self.named_impls_trait(name, "Hash"),
                Ty::Dyn { trait_name, .. } => self.trait_implies(trait_name, "Hash"),
                Ty::Error => true,
                _ => false,
            },
            // 大小比较能力。v1 只有标量与 `str`：代码生成直接落 C 的 `<`，
            // `str` 走 `lx_str_cmp`；结构体等自定义类型暂不能排序。
            // 只列代码生成真能比较的类型：数组/元组/引用落的是结构体或指针，
            // `a < b` 会直接漏到 C 编译器，所以这里一律不给（引用取内层也不行，
            // C 的指针比较比的是地址）。
            "Ord" => match t {
                Ty::Int(_) | Ty::Float(_) | Ty::Char | Ty::Bool | Ty::Str => true,
                Ty::Named { name, .. } => self.named_impls_trait(name, "Ord"),
                Ty::Dyn { trait_name, .. } => self.trait_implies(trait_name, "Ord"),
                Ty::Ref { inner, .. } if matches!(**inner, Ty::Dyn { .. }) => {
                    self.satisfies(inner, "Ord")
                }
                // 泛型参数必须自己声明 `: Ord` 才算——这里不能沿用 param_has_bound
                // 的「不在表里就当满足」，否则 `impl Vec<T> { a < b }` 会被静默放过
                Ty::Param(n) => self.bound_declared(n, "Ord"),
                Ty::Error => true,
                _ => false,
            },
            "IntoIterator" => match t {
                Ty::Array(..) | Ty::Slice(_) => true,
                Ty::Named { name, .. } if name == "Vec" || name == "Range" || name == "Iter" => {
                    true
                }
                Ty::Named { .. } => self.type_impls_trait(t, "IntoIterator"),
                Ty::Dyn { trait_name, .. } => self.trait_implies(trait_name, "IntoIterator"),
                Ty::Ref { inner, .. } if matches!(**inner, Ty::Dyn { .. }) => {
                    self.satisfies(inner, "IntoIterator")
                }
                Ty::Param(n) => self.param_has_bound(n, "IntoIterator"),
                Ty::Error => true,
                _ => false,
            },
            // 复制能力（SPEC §4.1 的四类复制）：Copy 与 Share 都算可复制
            //（整数/浮点/bool/char、`str`/切片/不可变借用、元素可复制的
            // 数组/元组/`copy struct|enum`）。泛型参数必须自己声明 `: Copy`
            // 才算——与 `Ord` 同口径，未声明的 `T` 按 Move 处理。
            "Copy" => match t {
                Ty::Param(n) => self.bound_declared(n, "Copy"),
                Ty::Error => true,
                other => self.class(other).is_copy(),
            },
            other => self.type_impls_trait(t, other),
        }
    }

    /// 能否用 `==` 比较：Eq 类型，或浮点（SPEC §12.6：`NaN != NaN`，但不进 Eq 约束）。
    fn comparable(&self, t: &Ty) -> bool {
        match t {
            Ty::Float(_) => true,
            Ty::Ref { inner, .. } => self.comparable(inner),
            Ty::Array(e, _) => self.comparable(e),
            Ty::Tuple(items) => items.iter().all(|i| self.comparable(i)),
            other => self.satisfies(other, "Eq"),
        }
    }

    /// 泛型参数 `param` 的约束里查找关联类型 `assoc`：返回 `(声明它的 trait, assoc 名)`。
    /// 多个约束都声明同名关联类型时返回 `Err(Some(...))` 作为歧义诊断。
    fn find_generic_assoc_strict(
        &self,
        param: &str,
        assoc: &str,
    ) -> Result<(String, String), Option<String>> {
        let bounds: Vec<String> = self
            .cur_bounds
            .iter()
            .find(|(g, _)| g == param)
            .map(|(_, b)| b.clone())
            .unwrap_or_default();
        let mut hits: Vec<String> = Vec::new();
        for b in &bounds {
            let mut chain = vec![b.clone()];
            if let Some(anc) = self.trait_ancestors.get(b) {
                for a in anc {
                    if !chain.contains(a) {
                        chain.push(a.clone());
                    }
                }
            }
            for tr in chain {
                if self
                    .trait_assocs
                    .get(&tr)
                    .is_some_and(|v| v.iter().any(|a| a == assoc))
                    && !hits.contains(&tr)
                {
                    hits.push(tr);
                }
            }
        }
        match hits.len() {
            0 => Err(None),
            1 => Ok((hits[0].clone(), assoc.to_string())),
            _ => Err(Some(format!(
                "泛型参数 `{param}` 的多个约束都声明了关联类型 `{assoc}`（{}），无法确定 `{param}::{assoc}` 指向哪一个",
                hits.join("、")
            ))),
        }
    }

    /// 同 `find_generic_assoc_strict`，只取唯一命中（供 `Self::Item` 的兜底路径）。
    fn find_generic_assoc(&self, param: &str, assoc: &str) -> Option<(String, String)> {
        self.find_generic_assoc_strict(param, assoc).ok()
    }

    /// 泛型参数 `T` 上的方法调用 `x.m(...)`：从 `T` 的 trait 约束里找方法签名。
    /// 多个约束都声明同名方法时报 `LX0262`；没有约束或约束里没有该方法报 `LX0246`。
    fn bound_param_method_call(
        &mut self,
        param: &str,
        name: &str,
        args: &[Expr],
        labels: &[Option<String>],
        base: &Expr,
        call_span: Span,
        deref: &Ty,
    ) -> Ty {
        let bounds: Vec<String> = self
            .cur_bounds
            .iter()
            .find(|(g, _)| g == param)
            .map(|(_, b)| b.clone())
            .unwrap_or_default();
        let mut found: Vec<(String, FnSig)> = Vec::new();
        for b in &bounds {
            let mut chain = vec![b.clone()];
            if let Some(anc) = self.trait_ancestors.get(b) {
                for a in anc {
                    if !chain.contains(a) {
                        chain.push(a.clone());
                    }
                }
            }
            for tr in chain {
                if let Some(sig) = self
                    .trait_method_sigs
                    .get(&tr)
                    .and_then(|m| m.get(name))
                    .cloned()
                {
                    if !found.iter().any(|(t, _)| t == &tr) {
                        found.push((tr, sig));
                    }
                }
            }
        }
        if found.is_empty() {
            let hint = if bounds.is_empty() {
                format!("`{param}` 没有任何 trait 约束")
            } else {
                format!("约束 `{param}: {}` 未声明它", bounds.join(" + "))
            };
            self.err("LX0246", format!("{param} 上不能调用方法 `{name}`：{hint}"));
            for a in args {
                let _ = self.expr(a, None);
            }
            return Ty::Error;
        }
        if found.len() > 1 {
            let names: Vec<String> = found.iter().map(|(t, _)| t.clone()).collect();
            self.err(
                "LX0262",
                format!(
                    "泛型参数 `{param}` 的多个约束都声明了方法 `{name}`（{}），无法确定调用哪一个",
                    names.join("、")
                ),
            );
            for a in args {
                let _ = self.expr(a, None);
            }
            return Ty::Error;
        }
        let (decl_tr, sig) = found.remove(0);
        if !sig.params.iter().any(|p| p.self_kind.is_some()) {
            self.err(
                "LX0246",
                format!("`{decl_tr}::{name}` 是没有 `self` 的关联函数，不能通过 `x.{name}()` 调用"),
            );
            for a in args {
                let _ = self.expr(a, None);
            }
            return sig
                .ret
                .as_ref()
                .map(|t| self.lower_ty(t, &self.cur_generics.clone(), call_span))
                .unwrap_or(Ty::Unit);
        }
        // 把 trait 方法签名按当前泛型参数降级成 MethodInfo：`Self` 记成 `param`，
        // `Self::Item` 变成 `Projection(param, 声明 trait, Item)`。
        let own_generics = generic_names(&sig.generics);
        let mut generics = self.cur_generics.clone();
        for g in &own_generics {
            if !generics.contains(g) {
                generics.push(g.clone());
            }
        }
        let saved_assoc = self.cur_assoc.clone();
        let saved_self = self.cur_self_param.replace(param.to_string());
        let mut amap: HashMap<String, Ty> = HashMap::new();
        let mut chain = vec![decl_tr.clone()];
        if let Some(anc) = self.trait_ancestors.get(&decl_tr) {
            for a in anc {
                if !chain.contains(a) {
                    chain.push(a.clone());
                }
            }
        }
        for tr in &chain {
            if let Some(names) = self.trait_assocs.get(tr) {
                for a in names {
                    amap.entry(a.clone()).or_insert_with(|| Ty::Projection {
                        param: Box::new(Ty::Param(param.to_string())),
                        trait_name: tr.clone(),
                        assoc: a.clone(),
                    });
                }
            }
        }
        self.cur_assoc = amap;
        let mut params = Vec::new();
        for p in &sig.params {
            if p.self_kind.is_some() {
                continue;
            }
            params.push(match &p.ty {
                Some(t) => self.lower_ty(t, &generics, sig.span),
                None => Ty::Error,
            });
        }
        let ret = sig
            .ret
            .as_ref()
            .map(|t| self.lower_ty(t, &generics, sig.span))
            .unwrap_or(Ty::Unit);
        self.cur_assoc = saved_assoc;
        self.cur_self_param = saved_self;
        let self_kind = sig.params.iter().find_map(|p| p.self_kind);
        let (param_names, param_labels, param_defaults) = param_meta(&sig.params);
        let bounds = self.resolve_bounds(&sig.generics, sig.span);
        let m = MethodInfo {
            own_generics,
            target_generics: Vec::new(),
            bounds,
            target_bounds: Vec::new(),
            self_kind,
            params,
            param_names,
            param_labels,
            param_defaults,
            ret,
            span: sig.span,
            is_blocking: sig.is_blocking,
            is_async: sig.is_async,
            from_core: false,
        };
        let key = format!("__bound__{param}__{decl_tr}__{name}");
        self.methods.insert((key.clone(), name.to_string()), m);
        let out = self.user_method(&key, name, args, labels, call_span, base, deref);
        self.methods.remove(&(key, name.to_string()));
        out
    }

    /// 把仍带具体类型参数的 `Projection`（调用点已经替换掉泛型参数后）按该类型的
    /// trait impl 关联类型绑定解析成实际类型；找不到时原样保留。
    fn resolve_projections(&self, ty: Ty) -> Ty {
        match ty {
            Ty::Projection {
                param,
                trait_name,
                assoc,
            } => {
                let param = self.resolve_projections(*param);
                // 内建容器/迭代器句柄的 `IntoIterator::Item` 就是元素类型
                if trait_name == "IntoIterator"
                    && assoc == "Item"
                    && let Some(elem) = builtin_intoiter_item(&param)
                {
                    return self.resolve_projections(elem);
                }
                if !matches!(param, Ty::Param(_))
                    && let Some(key) = impl_key(&param)
                {
                    let mut chain = vec![trait_name.clone()];
                    if let Some(anc) = self.trait_ancestors.get(&trait_name) {
                        chain.extend(anc.iter().cloned());
                    }
                    for tr in chain.clone() {
                        if let Some(map) = self.trait_impl_assocs.get(&(key.clone(), tr)) {
                            if let Some(t) = map.get(&assoc).cloned() {
                                return self.resolve_projections(t);
                            }
                        }
                    }
                    // 泛型 impl：键是裸类型名（`W` / `Vec`），绑定里是目标泛型参数，
                    // 按具体实参代入后再解析。
                    if let Ty::Named { name, args } = &param {
                        if !args.is_empty() {
                            for tr in &chain {
                                if let Some(map) =
                                    self.trait_impl_assocs.get(&(name.clone(), tr.clone()))
                                    && let Some(t) = map.get(&assoc).cloned()
                                    && let Some(gens) =
                                        self.trait_impl_target_gens.get(&(name.clone(), tr.clone()))
                                    && gens.len() == args.len()
                                {
                                    let subst = substitute(gens, args, &t);
                                    return self.resolve_projections(subst);
                                }
                            }
                            // 泛型 trait 的泛型 impl：`trait_impl_assocs` 键在模板实例键
                            //（`Maker<T>`）下；按目标实参替换模板实参后与查询键比对。
                            let want_tr = trait_name.as_str();
                            let base = want_tr.split('<').next().unwrap_or(want_tr).to_string();
                            let mut cand: Option<Ty> = None;
                            for ((tname, ttr), map) in &self.trait_impl_assocs {
                                if tname != name || cand.is_some() {
                                    continue;
                                }
                                let ttr_base = self
                                    .trait_base_of
                                    .get(ttr)
                                    .map(|s| s.as_str())
                                    .unwrap_or(ttr.as_str());
                                if ttr_base != base {
                                    continue;
                                }
                                let Some(t) = map.get(&assoc).cloned() else {
                                    continue;
                                };
                                let Some(gens) = self
                                    .trait_impl_target_gens
                                    .get(&(name.clone(), ttr.clone()))
                                else {
                                    continue;
                                };
                                if gens.len() != args.len() {
                                    continue;
                                }
                                let targs =
                                    self.trait_inst_args.get(ttr).cloned().unwrap_or_default();
                                let real_args: Vec<Ty> =
                                    targs.iter().map(|a| substitute(gens, args, a)).collect();
                                let key = self.trait_inst_key(&base, &real_args);
                                if key == want_tr {
                                    cand = Some(substitute(gens, args, &t));
                                }
                            }
                            if let Some(t) = cand {
                                return self.resolve_projections(t);
                            }
                        }
                    }
                }
                Ty::Projection {
                    param: Box::new(param),
                    trait_name,
                    assoc,
                }
            }
            Ty::Ref { mutable, inner } => Ty::Ref {
                mutable,
                inner: Box::new(self.resolve_projections(*inner)),
            },
            Ty::Ptr(inner) => Ty::Ptr(Box::new(self.resolve_projections(*inner))),
            Ty::Array(e, n) => Ty::Array(Box::new(self.resolve_projections(*e)), n),
            Ty::Slice(e) => Ty::Slice(Box::new(self.resolve_projections(*e))),
            Ty::Tuple(items) => Ty::Tuple(
                items
                    .into_iter()
                    .map(|t| self.resolve_projections(t))
                    .collect(),
            ),
            Ty::Fn {
                is_mut,
                params,
                ret,
            } => Ty::Fn {
                is_mut,
                params: params
                    .into_iter()
                    .map(|t| self.resolve_projections(t))
                    .collect(),
                ret: Box::new(self.resolve_projections(*ret)),
            },
            Ty::Named { name, args } => Ty::Named {
                name,
                args: args
                    .into_iter()
                    .map(|t| self.resolve_projections(t))
                    .collect(),
            },
            Ty::Future(inner) => Ty::Future(Box::new(self.resolve_projections(*inner))),
            other => other,
        }
    }

    /// 当前上下文是否显式声明了 `n: tr`（严格版：没在表里就是没有）。
    /// trait 继承传递：声明父约束即拥有祖先约束（`trait B: A` → `T: B` 蕴含 `T: A`）。
    fn trait_implies(&self, have: &str, want: &str) -> bool {
        if let Some(members) = self.dyn_members_of(want) {
            return members.iter().all(|m| self.trait_implies(have, m));
        }
        have == want || self.dyn_ancestors_of(have).iter().any(|x| x == want)
    }

    /// `have` 身份是否蕴含 `want` 身份（`want` 可以是多 trait 交集身份）。
    fn dyn_trait_satisfies(&self, have: &str, want: &str) -> bool {
        if let Some(members) = self.dyn_members_of(want) {
            return members.iter().all(|m| self.dyn_trait_satisfies(have, m));
        }
        have == want || self.dyn_ancestors_of(have).iter().any(|x| x == want)
    }

    fn bound_declared(&self, n: &str, tr: &str) -> bool {
        self.cur_bounds
            .iter()
            .find(|(g, _)| g == n)
            .is_some_and(|(_, bs)| bs.iter().any(|b| self.trait_implies(b, tr)))
    }

    /// 当前函数的泛型参数 n 是否声明了约束 tr（含父 trait 传递）。
    fn param_has_bound(&self, n: &str, tr: &str) -> bool {
        match self.cur_bounds.iter().find(|(g, _)| g == n) {
            Some((_, bs)) => bs.iter().any(|b| self.trait_implies(b, tr)),
            // 非泛型上下文（例如方法里的 T）不额外限制
            None => true,
        }
    }

    /// 具名类型是否实现了 tr（含 trait 继承传递）。
    fn named_impls_trait(&self, name: &str, tr: &str) -> bool {
        self.trait_impls
            .get(name)
            .is_some_and(|v| v.iter().any(|x| self.trait_implies(x, tr)))
    }

    /// 任意类型是否实现 trait（用户 trait 含泛型实参模板与 trait 继承）。
    fn type_impls_trait(&self, t: &Ty, tr: &str) -> bool {
        if let Some(members) = self.dyn_members_of(tr) {
            return members.iter().all(|m| self.type_impls_trait(t, m));
        }
        match t {
            Ty::Named { name, args } => {
                if self.named_impls_trait(name, tr) {
                    return true;
                }
                let target_gens: Vec<String> = self
                    .structs
                    .get(name)
                    .map(|i| i.generics.clone())
                    .or_else(|| self.enums.get(name).map(|i| i.generics.clone()))
                    .unwrap_or_default();
                if let Some(templates) = self.generic_trait_impls.get(name) {
                    for (base, arg_templates) in templates {
                        let real_args: Vec<Ty> = arg_templates
                            .iter()
                            .map(|a| substitute(&target_gens, args, a))
                            .collect();
                        let key = self.trait_inst_key(base, &real_args);
                        if key == tr || self.trait_implies(&key, tr) {
                            return true;
                        }
                    }
                }
                false
            }
            Ty::Dyn { trait_name, .. } => self.trait_implies(trait_name, tr),
            Ty::Param(n) => self.param_has_bound(n, tr),
            Ty::Error => true,
            _ => false,
        }
    }

    /// 不报诊断地查结构体字段类型（供 `h.cb(3)` 回落判断字段是否为函数值）。
    fn struct_field_ty_of(&self, base: &Ty, name: &str) -> Option<Ty> {
        let inner = strip_ref(base);
        if let Ty::Named { name: tn, args } = &inner
            && let Some(info) = self.structs.get(tn)
            && let Some((_, t)) = info.fields.iter().find(|(n, _)| n == name)
        {
            return Some(substitute(&info.generics, args, t));
        }
        None
    }

    fn field_ty(&mut self, base: &Ty, name: &str) -> Ty {
        let inner = strip_ref(base);
        // 元组按位置取字段：`t.0`、`t.1`
        if let Ty::Tuple(items) = &inner {
            if let Ok(i) = name.parse::<usize>() {
                return match items.get(i) {
                    Some(t) => t.clone(),
                    None => {
                        self.err(
                            "LX0208",
                            format!("元组只有 {} 个元素，没有 `.{}`", items.len(), name),
                        );
                        Ty::Error
                    }
                };
            }
        }
        if let Ty::Named { name: tyname, args } = &inner {
            if let Some(info) = self.structs.get(tyname).cloned() {
                match info.fields.iter().find(|(n, _)| n == name) {
                    Some((_, t)) => return substitute(&info.generics, args, t),
                    None => {
                        self.err("LX0208", format!("结构体 `{tyname}` 没有字段 `{name}`"));
                        return Ty::Error;
                    }
                }
            }
        }
        if inner.is_error() {
            return Ty::Error;
        }
        self.err("LX0208", format!("{} 没有字段 `{name}`", inner.render()));
        Ty::Error
    }

    fn index_ty(&mut self, base: &Ty) -> Ty {
        match strip_ref(base) {
            Ty::Array(e, _) => (*e).clone(),
            Ty::Slice(e) => (*e).clone(),
            Ty::Named { name, args } if name == "Vec" && args.len() == 1 => args[0].clone(),
            Ty::Named { name, args } if name == "RawBuf" && args.len() == 1 => args[0].clone(),
            // `m[k]`：键值容器的下标是**键**，取出来的是值类型
            Ty::Named { name, args } if name == "Map" && args.len() == 2 => args[1].clone(),
            // `s[i]` 取第 i 个**字节**（UTF-8 编码下的字节值），所以是 `u8` 不是 `char`：
            // `char` 是 32 位码点，把单字节塞进去只会得到 U+00E4 这种假码点。
            Ty::Str => Ty::Int(IntTy::U8),
            Ty::Error => Ty::Error,
            other => {
                self.err("LX0230", format!("{} 不能被下标访问", other.render()));
                Ty::Error
            }
        }
    }

    /// `Map`/`Set` 的键类型资格（Map/Set 键设计 v1 §3、§10 步骤 1）。
    /// `impl Hash for T` 的方法签名检查（Map/Set 键设计 v1 §4.1）。
    ///
    /// 形状必须是 `fn hash(&self, seed: u64): u64`：seed 让用户把哈希往下传给
    /// 字段的 `hash`，返回值是 u64（与运行时的 `uint64_t` 对齐）。
    /// 签名不对报 LX0314——键的哈希是表的正确性前提，不能拖到运行期才发现。
    /// 把父 trait impl 的关联类型绑定并入子 trait impl 的 `cur_assoc` 视角：
    /// 子 trait 的 `Self::Item` 可能指向父 trait 声明的关联类型，而绑定写在父 impl 里。
    fn merge_inherited_assocs(
        &mut self,
        assoc_map: &mut HashMap<String, Ty>,
        prog: &Program,
        key: &str,
        tr_name: &str,
        target: &Ty,
        span: Span,
    ) {
        let ancestors = self
            .trait_ancestors
            .get(tr_name)
            .cloned()
            .unwrap_or_default();
        for anc in ancestors {
            if let Some(m) = self.trait_impl_assocs.get(&(key.to_string(), anc.clone())) {
                for (n, t) in m {
                    assoc_map.entry(n.clone()).or_insert(t.clone());
                }
                continue;
            }
            // 同模块内父 impl 可能写在子 impl 之后：按目标类型形状匹配并替换泛型参数。
            let mut found = false;
            for item in &prog.items {
                let Item::Impl(pb) = item else {
                    continue;
                };
                let Some(pkey) = pb.trait_path.as_ref().and_then(|p| {
                    self.resolve_trait_ref(p, &impl_block_generics(pb), pb.target_span())
                }) else {
                    continue;
                };
                if pkey != anc {
                    continue;
                }
                let ptgens = impl_block_generics(pb);
                let ptarget = self.lower_ty(&pb.target, &ptgens, pb.target_span());
                let mut map: HashMap<String, Ty> = HashMap::new();
                if !align_target_params(&ptarget, target, &mut map) {
                    continue;
                }
                let child_args: Vec<Ty> = ptgens
                    .iter()
                    .map(|g| map.get(g).cloned().unwrap_or(Ty::Error))
                    .collect();
                for ab in &pb.assocs {
                    let ty = self.lower_ty(&ab.ty, &ptgens, pb.target_span());
                    let ty = substitute(&ptgens, &child_args, &ty);
                    assoc_map.entry(ab.name.clone()).or_insert(ty);
                }
                if let Some(defs) = self.trait_assoc_defaults.get(&anc).cloned() {
                    for (n, d) in defs {
                        if assoc_map.contains_key(&n) {
                            continue;
                        }
                        let ty = self.lower_ty(&d, &ptgens, pb.target_span());
                        let ty = substitute(&ptgens, &child_args, &ty);
                        assoc_map.insert(n, ty);
                    }
                }
                found = true;
                break;
            }
            let _ = (found, span);
        }
    }

    /// 关联类型界限必须是内建界限或已声明的 trait（全部 trait 壳登记完后校验，
    /// 允许前向引用）。
    fn validate_trait_assoc_bounds(&mut self, t: &crate::ast::TraitDecl) {
        let gnames = generic_names(&t.generics);
        for a in &t.assocs {
            for bd in &a.bounds {
                let Some(shown) = bd.path.last() else {
                    continue;
                };
                if self.resolve_trait_ref(bd, &gnames, t.span).is_none() && shown != "Copy" {
                    let name = bd.render();
                    self.err_at(
                        "LX0249",
                        format!(
                            "关联类型 `{}` 的界限 `{name}` 未定义（可用：内建界限或已声明的 trait）",
                            a.name
                        ),
                        t.span,
                    );
                }
            }
        }
    }

    /// 关联类型界限全量强制（§4.3 第 7 条）：impl 显式绑定的类型与回落默认类型
    /// 都必须满足 trait 声明的每个界限（`Copy`/`Display`/`Eq`/`Ord`/`Hash`/
    /// `IntoIterator`/用户 trait）。放在签名登记之后，`trait_impls` 已完整，
    /// 因此 `impl Display for T` 写在 `impl Holder for T` 之后也能通过。
    fn check_trait_assoc_bounds(&mut self, prog: &Program) {
        for item in &prog.items {
            match item {
                Item::Mod(m) => {
                    let dummy = Program {
                        items: m.items.clone().unwrap_or_default(),
                        pkg_deps: Vec::new(),
                        pkg_prefixes: Vec::new(),
                    };
                    self.mod_path.push(m.name.clone());
                    self.check_trait_assoc_bounds(&dummy);
                    self.mod_path.pop();
                }
                Item::Impl(b) => {
                    let tgens = impl_block_generics(b);
                    let Some(tr) = b
                        .trait_path
                        .as_ref()
                        .and_then(|p| self.resolve_trait_ref(p, &tgens, b.target_span()))
                    else {
                        continue;
                    };
                    let Some(bounds_map) = self.trait_assoc_bounds.get(&tr).cloned() else {
                        continue;
                    };
                    if bounds_map.is_empty() {
                        continue;
                    }
                    let ibounds = self.resolve_bounds(&b.generics, b.target_span());
                    let saved_bounds = std::mem::replace(&mut self.cur_bounds, ibounds);
                    let mut checked: HashSet<String> = HashSet::new();
                    for ab in &b.assocs {
                        let Some(bounds) = bounds_map.get(&ab.name) else {
                            continue;
                        };
                        let ty = self.lower_ty(&ab.ty, &tgens, b.target_span());
                        self.check_assoc_bound_ty(&tr, &ab.name, &ty, bounds, b.span);
                        checked.insert(ab.name.clone());
                    }
                    let defaults = self
                        .trait_assoc_defaults
                        .get(&tr)
                        .cloned()
                        .unwrap_or_default();
                    for (aname, bounds) in &bounds_map {
                        if checked.contains(aname) {
                            continue;
                        }
                        let Some(d) = defaults.get(aname) else {
                            continue;
                        };
                        let ty = self.lower_ty(d, &tgens, b.target_span());
                        self.check_assoc_bound_ty(&tr, aname, &ty, bounds, b.span);
                    }
                    self.cur_bounds = saved_bounds;
                }
                _ => {}
            }
        }
    }

    /// 校验所有 `&dyn Trait` / `&mut dyn Trait` 引用：
    /// - trait 存在；支持用户 trait 与内建 trait object（`Display`/`Eq`/`Hash`/`Ord`）
    /// - 对象安全（接收者 `&self`/`&mut self`、签名不含裸 `Self`、允许 `Self::Assoc`、父 trait 也对象安全）
    /// - 关联类型绑定：未知/缺失/重复已在 lowering 诊断，这里校验绑定类型满足关联界限
    fn check_dyn_traits(&mut self) {
        let refs = std::mem::take(&mut self.dyn_refs);
        for (tr, bindings, span) in refs {
            let _ = self.check_dyn_trait(&tr, span);
            for (assoc, ty) in &bindings {
                if ty.is_error() {
                    continue;
                }
                let infos = self.dyn_assoc_info(&tr);
                let Some((_, decl_tr)) = infos.iter().find(|(n, _)| n == assoc) else {
                    continue;
                };
                let bounds = self
                    .trait_assoc_bounds
                    .get(decl_tr)
                    .and_then(|m| m.get(assoc))
                    .cloned()
                    .unwrap_or_default();
                if !bounds.is_empty() {
                    self.check_assoc_bound_ty(decl_tr, assoc, ty, &bounds, span);
                }
            }
        }
    }

    /// 类型里是否出现不能出现在 trait object 方法签名里的 `Self`：
    /// 裸 `Self` 或未知的 `Self::X`；`Self::Assoc`（Assoc 在当前 trait 链的关联类型里）允许。
    fn type_has_bad_self(&self, t: &Type, tr: &str) -> bool {
        let assocs = self.dyn_assoc_info(tr);
        match t {
            Type::Path { path, args } => {
                if path.first().is_some_and(|p| p == "Self") {
                    let is_known_assoc = path.len() == 2
                        && args.is_empty()
                        && assocs.iter().any(|(n, _)| n == &path[1]);
                    if !is_known_assoc {
                        return true;
                    }
                }
                args.iter().any(|a| self.type_has_bad_self(a, tr))
            }
            Type::Ref { inner, .. } | Type::Slice(inner) => self.type_has_bad_self(inner, tr),
            Type::Array { elem, .. } => self.type_has_bad_self(elem, tr),
            Type::Tuple(ts) => ts.iter().any(|t| self.type_has_bad_self(t, tr)),
            Type::Fn { params, ret, .. } => {
                params.iter().any(|t| self.type_has_bad_self(t, tr))
                    || ret.as_ref().is_some_and(|r| self.type_has_bad_self(r, tr))
            }
            Type::Dyn(parts) => parts.iter().any(|p| {
                p.args.iter().any(|a| self.type_has_bad_self(a, tr))
                    || p.bindings
                        .iter()
                        .any(|(_, b)| self.type_has_bad_self(b, tr))
            }),
            _ => false,
        }
    }

    fn check_dyn_trait(&mut self, tr: &str, span: Span) -> bool {
        if let Some(ok) = self.dyn_trait_checked.get(tr) {
            return *ok;
        }
        if let Some(members) = self.dyn_members_of(tr) {
            self.dyn_trait_checked.insert(tr.to_string(), false);
            let mut ok = true;
            for m in members {
                if !self.check_dyn_trait(&m, span) {
                    ok = false;
                }
            }
            self.dyn_trait_checked.insert(tr.to_string(), ok);
            return ok;
        }
        // 先占位防环（循环父 trait 已在 step 2 单独诊断）
        self.dyn_trait_checked.insert(tr.to_string(), false);
        let mut ok = true;
        let is_builtin_dyn = matches!(tr, "Display" | "Eq" | "Hash" | "Ord");
        let is_user_trait = self.trait_method_sigs.contains_key(tr);
        if !is_user_trait && !is_builtin_dyn {
            if self.traits.contains_key(tr) {
                self.err_at(
                    "LX0263",
                    format!(
                        "`&dyn {tr}`：内建 trait `{tr}` 暂不支持 trait object（支持 `Display`/`Eq`/`Hash`/`Ord`/`IntoIterator`）"
                    ),
                    span,
                );
            } else {
                self.err_at("LX0263", format!("`&dyn {tr}`：未知 trait `{tr}`"), span);
            }
            ok = false;
        }
        if ok && is_user_trait {
            let sigs: Vec<(String, FnSig)> = self
                .trait_method_sigs
                .get(tr)
                .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default();
            let mut sigs = sigs;
            sigs.sort_by(|a, b| a.0.cmp(&b.0));
            for (mname, sig) in &sigs {
                if !sig.generics.is_empty() {
                    self.err_at(
                        "LX0264",
                        format!(
                            "trait `{tr}` 的方法 `{mname}` 不满足对象安全：泛型方法不能用于 trait object"
                        ),
                        sig.span,
                    );
                    ok = false;
                }
                let recv = sig.params.iter().find_map(|p| p.self_kind);
                if !matches!(recv, Some(SelfKind::Ref) | Some(SelfKind::RefMut)) {
                    self.err_at(
                        "LX0264",
                        format!(
                            "trait `{tr}` 的方法 `{mname}` 不满足对象安全：接收者必须是 `&self` 或 `&mut self`"
                        ),
                        sig.span,
                    );
                    ok = false;
                }
                let mut has_bad_self = sig
                    .ret
                    .as_ref()
                    .is_some_and(|r| self.type_has_bad_self(r, tr));
                for p in &sig.params {
                    if p.self_kind.is_none() {
                        if let Some(t) = &p.ty {
                            if self.type_has_bad_self(t, tr) {
                                has_bad_self = true;
                            }
                        }
                    }
                }
                if has_bad_self {
                    self.err_at(
                        "LX0264",
                        format!(
                            "trait `{tr}` 的方法 `{mname}` 不满足对象安全：参数或返回类型里出现裸 `Self`（关联类型需写 `Self::Assoc`）"
                        ),
                        sig.span,
                    );
                    ok = false;
                }
            }
            let supers = self.trait_supers.get(tr).cloned().unwrap_or_default();
            for sup in supers {
                if !self.check_dyn_trait(&sup, span) {
                    self.err_at(
                        "LX0264",
                        format!(
                            "trait `{tr}` 不能作为 trait object：父 trait `{sup}` 不满足对象安全"
                        ),
                        span,
                    );
                    ok = false;
                }
            }
        }
        self.dyn_trait_checked.insert(tr.to_string(), ok);
        ok
    }

    fn check_assoc_bound_ty(
        &mut self,
        trait_name: &str,
        assoc: &str,
        ty: &Ty,
        bounds: &[String],
        span: Span,
    ) {
        for bound in bounds {
            if !self.satisfies(ty, bound) {
                self.err_at(
                    "LX0255",
                    format!(
                        "trait `{trait_name}` 的关联类型 `{assoc}` 绑定的类型 {} 不满足 `{bound}` 界限",
                        ty.render()
                    ),
                    span,
                );
            }
        }
    }

    /// 子 trait 的 impl 必须同时提供每个父 trait 的 impl（签名登记完后统一校验，
    /// 这样父 impl 写在子 impl 之后也能通过）。
    fn check_trait_supertrait_impls(&mut self) {
        // 分层检查：`trait_impl_sites` 按追加顺序，基线段（前 base_trait_impl_sites 条）
        // 在基线阶段已校验过，只查本程序新增的尾部。
        let from = self.base_trait_impl_sites.min(self.trait_impl_sites.len());
        let sites = self.trait_impl_sites[from..].to_vec();
        for (key, tr, span) in sites {
            let supers = self.trait_supers.get(&tr).cloned().unwrap_or_default();
            for sup in supers {
                let ok = self
                    .trait_impls
                    .get(&key)
                    .is_some_and(|v| v.iter().any(|x| x == &sup));
                if !ok {
                    self.err_at(
                        "LX0261",
                        format!(
                            "`impl {tr}` 缺少父 trait `{sup}` 的实现：同一类型还需补 `impl {sup} for …`"
                        ),
                        span,
                    );
                }
            }
        }
    }

    /// 用户声明 trait 的 impl 完整性 / 签名校验（§4.3 第 5 条）。
    /// - 缺少无默认体的必需方法 → LX0256
    /// - 方法签名与 trait 声明不一致 → LX0257
    /// - impl 多出 trait 未声明的方法 → LX0258
    /// 内建 trait（Display/Eq/Ord/Hash/IntoIterator）没有 AST 声明，沿用专门检查。
    fn check_trait_impl_sig(&mut self, b: &ImplBlock, tr_name: &str, tgens: &[String]) {
        let sigs = self
            .trait_method_sigs
            .get(tr_name)
            .cloned()
            .unwrap_or_default();
        let mut provided: HashSet<String> = HashSet::new();
        for (mname, tsig) in &sigs {
            if tsig.is_async && !tgens.is_empty() && !b.methods.iter().any(|m| m.name == *mname) {
                self.err_at(
                    "LX0301",
                    format!("泛型 impl 上的 async trait 方法 `{mname}` 暂不支持（§16 v0）"),
                    tsig.span,
                );
            }
            for g in &tsig.generics {
                if tgens.contains(&g.name) {
                    self.err_at(
                        "LX0231",
                        format!(
                            "trait `{tr_name}` 的方法 `{mname}` 的类型参数 `{}` 与 impl 目标泛型参数重名",
                            g.name
                        ),
                        tsig.span,
                    );
                }
            }
        }
        for m in &b.methods {
            let Some(tsig) = sigs.get(&m.name) else {
                self.err_at(
                    "LX0258",
                    format!(
                        "trait `{tr_name}` 没有声明方法 `{}`，impl 里不能额外定义",
                        m.name
                    ),
                    m.span,
                );
                continue;
            };
            provided.insert(m.name.clone());
            self.check_one_trait_method_sig(tr_name, m, tsig, tgens);
        }
        for (name, tsig) in &sigs {
            if tsig.body.is_none() && !provided.contains(name) {
                self.err_at(
                    "LX0256",
                    format!(
                        "impl 缺少 trait `{tr_name}` 要求的方法 `{name}`（签名见 trait 声明处）"
                    ),
                    b.span,
                );
            }
        }
    }

    fn check_one_trait_method_sig(
        &mut self,
        tr_name: &str,
        m: &FnDecl,
        tsig: &FnSig,
        tgens: &[String],
    ) {
        let mismatch = |this: &mut Self, detail: String| {
            this.err_at(
                "LX0257",
                format!("trait `{tr_name}` 的方法 `{}` 签名不一致：{detail}", m.name),
                m.span,
            );
        };
        if m.is_async != tsig.is_async {
            mismatch(
                self,
                format!(
                    "`async` 修饰不一致（trait 要求 {}，impl 写了 {}）",
                    if tsig.is_async { "async" } else { "非 async" },
                    if m.is_async { "async" } else { "非 async" }
                ),
            );
            return;
        }
        if m.is_blocking != tsig.is_blocking {
            mismatch(
                self,
                format!(
                    "`blocking` 修饰不一致（trait 要求 {}，impl 写了 {}）",
                    if tsig.is_blocking {
                        "blocking"
                    } else {
                        "非 blocking"
                    },
                    if m.is_blocking {
                        "blocking"
                    } else {
                        "非 blocking"
                    }
                ),
            );
            return;
        }
        if m.generics.len() != tsig.generics.len() {
            mismatch(
                self,
                format!(
                    "类型参数个数不一致（trait 要求 {} 个，impl 写了 {} 个）",
                    tsig.generics.len(),
                    m.generics.len()
                ),
            );
            return;
        }
        for g in &m.generics {
            if tgens.contains(&g.name) {
                self.err_at(
                    "LX0231",
                    format!(
                        "trait `{tr_name}` 的方法 `{}` 的类型参数 `{}` 与 impl 目标泛型参数重名",
                        m.name, g.name
                    ),
                    m.span,
                );
                return;
            }
        }
        let norm_self = |k: Option<SelfKind>| match k {
            None | Some(SelfKind::Static) => None,
            other => other,
        };
        let tself = norm_self(tsig.params.iter().find_map(|p| p.self_kind));
        let iself = norm_self(m.params.iter().find_map(|p| p.self_kind));
        if tself != iself {
            let label = |k: Option<SelfKind>| match k {
                None => "无接收者",
                Some(SelfKind::Value) => "self",
                Some(SelfKind::Ref) => "&self",
                Some(SelfKind::RefMut) => "&mut self",
                Some(SelfKind::Static) => "无接收者",
            };
            mismatch(
                self,
                format!(
                    "接收者不一致（trait 要求 `{}`，impl 写了 `{}`）",
                    label(tself),
                    label(iself)
                ),
            );
            return;
        }
        let tparams: Vec<&Param> = tsig
            .params
            .iter()
            .filter(|p| p.self_kind.is_none())
            .collect();
        let iparams: Vec<&Param> = m.params.iter().filter(|p| p.self_kind.is_none()).collect();
        if tparams.len() != iparams.len() {
            mismatch(
                self,
                format!(
                    "参数个数不一致（trait 要求 {} 个，impl 写了 {} 个）",
                    tparams.len(),
                    iparams.len()
                ),
            );
            return;
        }
        // 方法泛型参数按位置映射（允许 trait/impl 用不同名字），用于比较签名类型。
        let mut rename: HashMap<String, Type> = HashMap::new();
        let mut trait_gens: Vec<String> = Vec::new();
        for (i, tg) in tsig.generics.iter().enumerate() {
            let ig = m.generics[i].name.clone();
            rename.insert(
                tg.name.clone(),
                Type::Path {
                    path: vec![ig.clone()],
                    args: Vec::new(),
                },
            );
            if !trait_gens.contains(&ig) {
                trait_gens.push(ig.clone());
            }
        }
        for g in tgens {
            if !trait_gens.contains(g) {
                trait_gens.push(g.clone());
            }
        }
        let mut gens = generic_names(&m.generics);
        for g in tgens {
            if !gens.contains(g) {
                gens.push(g.clone());
            }
        }
        if !tsig.generics.is_empty() {
            let mut t_renamed = tsig.generics.clone();
            for (i, g) in t_renamed.iter_mut().enumerate() {
                g.name = m.generics[i].name.clone();
                for b in &mut g.bounds {
                    *b = subst_trait_ref(b, &rename);
                }
            }
            let tb = self.resolve_bounds_with(&t_renamed, tgens, tsig.span);
            let ib = self.resolve_bounds_with(&m.generics, tgens, m.span);
            for (i, (tname, tbs)) in tb.iter().enumerate() {
                let ibs = ib.get(i).map(|(_, v)| v.clone()).unwrap_or_default();
                for b in tbs {
                    if !ibs.contains(b) {
                        mismatch(
                            self,
                            format!(
                                "第 {} 个类型参数 `{tname}` 的约束不一致（trait 要求 `{b}`）",
                                i + 1
                            ),
                        );
                        return;
                    }
                }
            }
        }
        for (i, (tp, ip)) in tparams.iter().zip(iparams.iter()).enumerate() {
            if tp.label != ip.label {
                mismatch(self, format!("第 {} 个参数的命名标记 `~` 不一致", i + 1));
                return;
            }
            let tt = match &tp.ty {
                Some(t) => self.lower_ty(&subst_ast_type(t, &rename), &trait_gens, m.span),
                None => Ty::Error,
            };
            let it = match &ip.ty {
                Some(t) => self.lower_ty(t, &gens, m.span),
                None => Ty::Error,
            };
            if tt != it && !tt.is_error() && !it.is_error() {
                mismatch(
                    self,
                    format!(
                        "第 {} 个参数类型不一致（trait 要求 `{}`，impl 写了 `{}`）",
                        i + 1,
                        tt.render(),
                        it.render()
                    ),
                );
                return;
            }
        }
        let tret = match &tsig.ret {
            Some(t) => self.lower_ty(&subst_ast_type(t, &rename), &trait_gens, m.span),
            None => Ty::Unit,
        };
        let iret = match &m.ret {
            Some(t) => self.lower_ty(t, &gens, m.span),
            None => Ty::Unit,
        };
        if tret != iret && !tret.is_error() && !iret.is_error() {
            mismatch(
                self,
                format!(
                    "返回类型不一致（trait 要求 `{}`，impl 写了 `{}`）",
                    tret.render(),
                    iret.render()
                ),
            );
        }
    }

    fn check_hash_impl_sig(&mut self, b: &ImplBlock) {
        let Some(m) = b.methods.iter().find(|m| m.name == "hash") else {
            self.err_at(
                "LX0314",
                "`impl Hash` 必须提供 `hash` 方法（形状：`fn hash(&self, seed: u64): u64`）",
                b.target_span(),
            );
            return;
        };
        let gens = impl_block_generics(b);
        let mut has_self = false;
        let mut extra: Vec<&Param> = Vec::new();
        for p in &m.params {
            if p.self_kind.is_some() {
                has_self = true;
            } else {
                extra.push(p);
            }
        }
        if !has_self {
            self.err_at("LX0314", "`hash` 方法必须带 `&self` 接收者", m.span);
        }
        if extra.len() != 1 {
            self.err_at(
                "LX0314",
                format!("`hash` 方法只接受一个 seed 参数（实际 {} 个）", extra.len()),
                m.span,
            );
        } else if let Some(t) = &extra[0].ty {
            let ty = self.lower_ty(t, &gens, m.span);
            if ty != Ty::Int(IntTy::U64) {
                self.err_at(
                    "LX0314",
                    format!("`hash` 的 seed 参数必须是 `u64`（实际 `{}`）", ty.render()),
                    m.span,
                );
            }
        }
        match &m.ret {
            Some(t) => {
                let ty = self.lower_ty(t, &gens, m.span);
                if ty != Ty::Int(IntTy::U64) {
                    self.err_at(
                        "LX0314",
                        format!("`hash` 的返回类型必须是 `u64`（实际 `{}`）", ty.render()),
                        m.span,
                    );
                }
            }
            None => self.err_at("LX0314", "`hash` 方法必须返回 `u64`", m.span),
        }
    }

    ///
    /// 键类型资格（Map/Set 键设计 v1 §3）：标量直接合格；具名的 struct / enum
    /// 要 Copy + Eq + Hash 三条件齐。运行时的 `lx_hash_<K>` / `lx_eq_<K>` 对
    /// 具名键类型转调用户的 `T_hash` / `T_eq`，所以这三条件就是表的正确性前提。
    fn check_map_key_ty(&mut self, k: &Ty, span: Span) {
        if self.map_key_ty_ok(k) {
            return;
        }
        // 具名类型缺哪一条说哪一条（设计稿 §3 的三条件：Copy + Eq + Hash）。
        if let Ty::Named { name, args } = k
            && args.is_empty()
            && let Some(why) = self.named_key_reason(name)
        {
            self.err_at(
                "LX0313",
                format!("`Map`/`Set` 的键类型 `{name}` 不能作键：{why}"),
                span,
            );
            return;
        }
        self.err_at(
            "LX0313",
            format!(
                "`Map`/`Set` 的键类型 `{}` 不能作键：只支持整数 / `char` / `bool` / `str`，以及实现了 `Hash` + `Eq` 的 `copy` struct / enum（泛型 struct / enum 键 v1 不支持，见 Map/Set 键设计稿）",
                k.render()
            ),
            span,
        );
    }

    /// 键类型是否合格（Map/Set 键设计 v1 §3）。
    ///
    /// 标量（整数 / 浮点 / `char` / `bool` / `str`）直接合格；
    /// 具名的 struct / enum 要三条件齐：Copy + Eq + Hash。
    /// 类型没解析出来（`Ty::Error`）或还是泛型参数时不叠加诊断。
    fn map_key_ty_ok(&self, k: &Ty) -> bool {
        match k {
            Ty::Int(_) | Ty::Float(_) | Ty::Char | Ty::Bool | Ty::Str => true,
            Ty::Error | Ty::Param(_) => true,
            Ty::Named { name, args } if args.is_empty() => self.named_key_reason(name).is_none(),
            _ => false,
        }
    }

    /// 具名键类型不合格的原因（合格返回 None）。
    ///
    /// 三条件：Copy（键按值存进表、插入序账本里再存一份，带 drop 会双重析构）、
    /// Eq（相等语义——`==` 对结构体本就要求它）、Hash（哈希）。
    fn named_key_reason(&self, name: &str) -> Option<String> {
        if !self.structs.contains_key(name) && !self.enums.contains_key(name) {
            return Some("它不是用户定义的 `struct` / `enum`".to_string());
        }
        let t = Ty::Named {
            name: name.to_string(),
            args: Vec::new(),
        };
        if !self.class(&t).is_copy() {
            return Some(format!(
                "`{name}` 不是 `copy` 类型：键按值存进表、插入序账本里再存一份，带 `drop` 会双重析构"
            ));
        }
        if !self.satisfies(&t, "Eq") {
            return Some(format!("`{name}` 没有实现 `Eq`（相等语义）"));
        }
        if !self.satisfies(&t, "Hash") {
            return Some(format!(
                "`{name}` 没有实现 `Hash`（哈希）：写 `impl Hash for {name} {{ fn hash(&self, seed: u64): u64 {{ … }} }}`"
            ));
        }
        None
    }

    /// `m[k]` 的键类型：只有 `Map<K, V>` 的下标是键而不是序号。
    fn map_key_ty(&self, base: &Ty) -> Option<Ty> {
        match strip_ref(base) {
            Ty::Named { name, args } if name == "Map" && args.len() == 2 => Some(args[0].clone()),
            _ => None,
        }
    }

    /// 下标表达式求值：`Map` 的下标按键类型 K 检查，其余类型必须是整数序号。
    fn index_expr(&mut self, base_ty: &Ty, index: &Expr) -> Ty {
        match self.map_key_ty(base_ty) {
            Some(k) => {
                let kt = self.expr(index, Some(&k));
                self.eq_or_report(&kt, &k, "`m[k]` 的键类型不匹配");
                kt
            }
            None => {
                let i = self.expr(index, None);
                if !self.is_int(&i) {
                    self.err("LX0229", "下标必须是整数");
                }
                i
            }
        }
    }

    /// 借用冲突的后置判定：先按“最后一次使用”定区间（NLL），再逐对检查。
    ///
    /// 增量第二十批：把原先的 `borrows × accesses` / `borrows × borrows` 全表扫描改成索引：
    /// - 每个 local 的最高访问点（O(A)）用来算 NLL 结束点；
    /// - 访问日志按 `(local, region)` 分组，冲突只查同位置同区域的访问；
    /// - 借用按 local 建“子借用 → 父借用”依赖图，用队列沿载体链传播结束点（固定点）。
    fn resolve_borrows(&mut self) {
        let mut conflicts = collect_borrow_conflicts(&self.borrows, &self.accesses, self.fn_end);
        conflicts.extend(std::mem::take(&mut self.pending_borrow_conflicts));
        let mut out: Vec<Diag> = conflicts.iter().filter_map(borrow_conflict_diag).collect();
        // 同一个借用若同时有读冲突和写冲突，只保留更严重的 LX0217
        let writes: Vec<usize> = out
            .iter()
            .filter(|d| d.code == "LX0217")
            .map(|d| d.span.start)
            .collect();
        out.retain(|d| d.code != "LX0216" || !writes.contains(&d.span.start));
        // 同一位置可能被多条借用重复报告，按 (码, span) 去重
        out.sort_by_key(|d| (d.code, d.span.start));
        out.dedup_by(|a, b| a.code == b.code && a.span == b.span);
        self.diags.extend(out);
    }

    fn is_int(&self, t: &Ty) -> bool {
        matches!(t, Ty::Int(_)) || matches!(t, Ty::Param(_))
    }

    fn is_signed_int(&self, t: &Ty) -> bool {
        matches!(t, Ty::Int(k) if k.is_signed())
    }

    fn is_float(&self, t: &Ty) -> bool {
        matches!(t, Ty::Float(_))
    }

    fn is_numeric(&self, t: &Ty) -> bool {
        matches!(t, Ty::Int(_) | Ty::Float(_))
    }

    /// 二元运算两侧的数值提升（SPEC §12）：给出「共同类型」，`None` 表示不隐式提升。
    ///
    /// 规则只有三条，前提都是**不悄悄改符号**：
    /// 1. 同型不动；
    /// 2. 任一侧是 `f64` → `f64`（整数转浮点按 C 的常规转换；`i64` 超过 2^53 会丢精度，
    ///    这是选择隐式提升时就接受的取舍，需要精确整数运算就别混浮点）；
    /// 3. 两侧都是整数且**同符号** → 取宽度大的；同宽时 `isize`/`usize` 优先
    ///    （同族内换名字不改 C 表示：`isize` 与 `i64` 都是 `int64_t`，`usize` 与 `u64`
    ///    都是 `uint64_t`，与 codegen 的 `promote_cty` 同口径）。
    ///
    /// **符号混合不提升**：`i32` 与 `u32`、`i64` 与 `u64` 一律要求显式 `as`。
    /// C 里 `-1 < 1u` 是 false，这类静默转换是 bug 温床，宁可多写一个 `as`。
    fn promote_numeric(&self, a: &Ty, b: &Ty) -> Option<Ty> {
        if a == b {
            return Some(a.clone());
        }
        match (a, b) {
            // 浮点与整数混算：整数跟随该浮点类型；`f32` 与 `f64` 混合不隐式提升。
            (Ty::Float(x), Ty::Int(_)) | (Ty::Int(_), Ty::Float(x)) => Some(Ty::Float(*x)),
            (Ty::Int(x), Ty::Int(y)) => {
                if x.is_signed() != y.is_signed() {
                    return None;
                }
                let w = if x.width() >= y.width() { *x } else { *y };
                // 同宽同符号但名字不同：只有 `i64`/`isize` 与 `u64`/`usize` 两组
                let w = if x.width() == y.width() {
                    match (x, y) {
                        (IntTy::Isize, _) | (_, IntTy::Isize) => IntTy::Isize,
                        (IntTy::Usize, _) | (_, IntTy::Usize) => IntTy::Usize,
                        _ => w,
                    }
                } else {
                    w
                };
                Some(Ty::Int(w))
            }
            _ => None,
        }
    }

    /// 求值二元运算的两个操作数，字面量优先跟随对面：
    /// `u8 + 1` 的 `1` 是 `u8`，`1 + 2.5` 的 `1` 是 `2.5` 的浮点。
    /// 左侧不是字面量时按「左定右」——与改前一致，只是不再要求右侧必须同型。
    fn num_pair(&mut self, lhs: &Expr, rhs: &Expr) -> (Ty, Ty) {
        if is_int_literal(Some(lhs)) {
            let r = self.expr(rhs, None);
            let l = self.expr(lhs, Some(&r));
            (l, r)
        } else {
            let l = self.expr(lhs, None);
            let r = self.expr(rhs, Some(&l));
            (l, r)
        }
    }

    /// `num_pair` 的只读版本：比较是借比较，不能把操作数移走。
    fn num_pair_read(&mut self, lhs: &Expr, rhs: &Expr) -> (Ty, Ty) {
        if is_int_literal(Some(lhs)) {
            let r = self.read_arg_expect(rhs, None);
            let l = self.read_arg_expect(lhs, Some(&r));
            (l, r)
        } else {
            let l = self.read_arg_expect(lhs, None);
            let r = self.read_arg_expect(rhs, Some(&l));
            (l, r)
        }
    }

    /// 给出二元运算的共同类型；不成立时报错并返回 `Ty::Error`。
    ///
    /// 报错分三种，`what` 只用于最后那种（非数值、也非符号混合的普通类型不一致），
    /// 保持各处原有文案。
    fn promote_or_report(&mut self, l: &Ty, r: &Ty, span: Span, what: &str) -> Ty {
        if let Some(t) = self.promote_numeric(l, r) {
            return t;
        }
        self.cur_span = span;
        if self.is_numeric(l) && self.is_numeric(r) {
            let msg = if matches!((l, r), (Ty::Float(_), Ty::Float(_))) {
                format!(
                    "两侧的浮点精度不同（{} 与 {}）：不隐式提升，请显式 `as` 表态",
                    l.render(),
                    r.render()
                )
            } else {
                format!(
                    "两侧的有符号性不同（{} 与 {}）：不隐式提升，请显式 `as` 表态",
                    l.render(),
                    r.render()
                )
            };
            self.err("LX0211", msg);
            return Ty::Error;
        }
        self.eq_or_report(r, l, what);
        l.clone()
    }

    fn castable(&self, from: &Ty, to: &Ty) -> bool {
        use Ty::*;
        match (from, to) {
            (Error, _) | (_, Error) => true,
            (Int(_), Int(_)) | (Int(_), Float(_)) | (Float(_), Int(_)) | (Float(_), Float(_)) => {
                true
            }
            // `char` 是 32 位 Unicode 标量值，与 `u32` 同宽：两个方向都是位模式重解释
            (Char, Int(IntTy::U32)) | (Int(IntTy::U32), Char) => true,
            // 字节升成码点（U+0000..=U+00FF）无损；反向 `char as u8` 会把码点截成
            // 一个字节，几乎总是 bug，所以不放行——真要低字节就写 `(c as u32) & 0xFF`
            (Int(IntTy::U8), Char) => true,
            // FFI 阶段 4：`Ptr<T>` 与整数互转（`usize` 地址算术/序列化场景），
            // 以及不同标记指针之间的显式转换。
            (Ptr(_), Int(_)) | (Int(_), Ptr(_)) | (Ptr(_), Ptr(_)) => true,
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------------
// 自由函数
// ---------------------------------------------------------------------------

/// 初始化表达式是否直接产生一个借用（`&x`、`&mut x`，可带括号）。
/// 返回类型里是否带引用（含 `Option<&T>` / `Result<&T, E>` 这种嵌套）：
/// `Some(true)` 表示带 `&mut`（独占），`Some(false)` 表示只有共享 `&`。
/// 方法返回引用时要把借用挂到调用结果上，否则 `let r = v.get(0)` 之后
/// `v.push(..)` 会被漏掉（借用区间只到语句末尾，指针其实还活着）。
fn ret_borrow_kind(t: &Ty) -> Option<bool> {
    match t {
        Ty::Ref { mutable, .. } => Some(*mutable),
        // `Map::entry(k)` 的句柄持有表的可变借用：绑成具名变量后按借用载体处理，
        // 句柄活着期间改表要报 LX0217
        Ty::Named { name, .. } if name == "MapEntry" => Some(true),
        Ty::Named { args, .. } | Ty::Tuple(args) => {
            let mut shared = false;
            for a in args {
                match ret_borrow_kind(a) {
                    Some(true) => return Some(true),
                    Some(false) => shared = true,
                    None => {}
                }
            }
            if shared { Some(false) } else { None }
        }
        Ty::Array(inner, _) | Ty::Slice(inner) => ret_borrow_kind(inner),
        _ => None,
    }
}

/// 元素（或它的元组字段）是不是可变引用：决定 `for` 循环变量要不要可变绑定。
fn elem_carries_mut_ref(t: &Ty) -> bool {
    match t {
        Ty::Ref { mutable: true, .. } => true,
        Ty::Tuple(items) => items.iter().any(elem_carries_mut_ref),
        _ => false,
    }
}

fn direct_ref(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Unary {
            op: UnOp::Ref | UnOp::RefMut,
            ..
        } => true,
        ExprKind::Group(inner) => direct_ref(inner),
        _ => false,
    }
}

/// 对一组借用/访问日志做区间传播与路径重叠检查，输出冲突记录（点号为传入
/// 日志内的绝对点号）。缓存单元用局部切片调用，非缓存路径用整份日志调用，
/// 两者共用同一套判定，避免缓存路径漏报或重复实现。
fn collect_borrow_conflicts(
    borrows: &[Borr],
    accesses: &[Access],
    fn_end: usize,
) -> Vec<crate::fcache::BorrowConflictData> {
    let mut max_access_by_local: HashMap<usize, usize> = HashMap::new();
    let mut accesses_by_site: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (idx, a) in accesses.iter().enumerate() {
        max_access_by_local
            .entry(a.local)
            .and_modify(|p| {
                if a.point > *p {
                    *p = a.point;
                }
            })
            .or_insert(a.point);
        accesses_by_site
            .entry((a.local, a.region))
            .or_default()
            .push(idx);
    }
    let mut ends: Vec<usize> = borrows
        .iter()
        .map(|b| {
            let mut end = b.start;
            for c in &b.carriers {
                if let Some(&p) = max_access_by_local.get(c) {
                    if p >= b.start {
                        end = end.max(p);
                    }
                }
            }
            if b.escaped {
                end = fn_end.max(end);
            }
            end.max(b.min_end)
        })
        .collect();
    // 载体上的子借用把父借用一起撑长（reborrow）：建立“子借用 → 父借用”的依赖边，
    // 用工作队列把结束点沿载体链传播到不动点。
    let mut by_local: HashMap<usize, Vec<usize>> = HashMap::new();
    for (j, b) in borrows.iter().enumerate() {
        by_local.entry(b.local).or_default().push(j);
    }
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); borrows.len()];
    for (k, b) in borrows.iter().enumerate() {
        for c in &b.carriers {
            if let Some(js) = by_local.get(c) {
                for &j in js {
                    if j != k {
                        dependents[j].push(k);
                    }
                }
            }
        }
    }
    let mut queue: VecDeque<usize> = (0..borrows.len()).collect();
    while let Some(j) = queue.pop_front() {
        let child_end = ends[j];
        for &k in &dependents[j] {
            if ends[k] < child_end {
                ends[k] = child_end;
                queue.push_back(k);
            }
        }
    }
    if std::env::var("LX_BORROW_DEBUG").is_ok() {
        for (k, b) in borrows.iter().enumerate() {
            eprintln!(
                "BORROW #{k} local={} path={:?} mut={} start={} min_end={} end={} escaped={} carriers={:?} region={} -> 区间 [{},{}]",
                b.local,
                b.path,
                b.mutable,
                b.start,
                b.min_end,
                b.end,
                b.escaped,
                b.carriers,
                b.region,
                b.start,
                ends[k]
            );
        }
        for a in accesses {
            eprintln!(
                "ACCESS local={} path={:?} point={} kind={:?} region={}",
                a.local, a.path, a.point, a.kind, a.region
            );
        }
    }
    let mut out = Vec::new();
    for (k, b) in borrows.iter().enumerate() {
        let end = ends[k];
        let Some(indices) = accesses_by_site.get(&(b.local, b.region)) else {
            continue;
        };
        for &ai in indices {
            let a = &accesses[ai];
            if !path_overlap(&a.path, &b.path) {
                continue;
            }
            if a.point < b.start || a.point > end {
                continue;
            }
            if !b.mutable && a.kind == AccessKind::Read {
                continue;
            }
            out.push(crate::fcache::BorrowConflictData {
                start: b.start,
                path: b.path.clone(),
                mutable: b.mutable,
                kind: match a.kind {
                    AccessKind::Read => 0,
                    AccessKind::Write => 1,
                    AccessKind::Move => 2,
                },
                span: b.span,
            });
        }
    }
    out
}

fn borrow_conflict_diag(c: &crate::fcache::BorrowConflictData) -> Option<Diag> {
    let kind = match c.kind {
        0 => AccessKind::Read,
        1 => AccessKind::Write,
        _ => AccessKind::Move,
    };
    let path_text = if c.path.is_empty() {
        String::new()
    } else {
        format!(" 的字段 `{}`", c.path.join("."))
    };
    let msg = match (c.mutable, kind) {
        (true, AccessKind::Read) => format!(
            "`&mut` 借用存续期间读取了同一位置{}（借用开始于第 {} 个顺序点）",
            path_text, c.start
        ),
        (true, _) => format!("`&mut` 借用存续期间移动或改写了同一位置{}", path_text),
        (false, AccessKind::Read) => return None,
        (false, _) => format!("共享借用存续期间移动或改写了同一位置{}", path_text),
    };
    let code: &'static str = if c.kind == 1 || c.kind == 2 {
        "LX0217"
    } else {
        "LX0216"
    };
    Some(Diag::new(code, msg, c.span))
}

/// 两个字段路径是否重叠：一方是另一方的前缀即视为重叠（`[]` 与任意路径重叠）。
fn path_overlap(a: &[String], b: &[String]) -> bool {
    let n = a.len().min(b.len());
    a[..n] == b[..n]
}

/// v0 内建 trait。用户声明的 trait 另在 signatures 里登记。
fn builtin_traits() -> HashMap<String, Vec<String>> {
    let mut m = HashMap::new();
    m.insert("Display".to_string(), vec!["to_string".to_string()]);
    m.insert("Eq".to_string(), vec!["eq".to_string()]);
    // Map/Set 键设计 v1 §4.1：`impl Hash for T { fn hash(&self, seed: u64): u64 }`。
    // 带 seed 才能把哈希往下传给字段的 `hash`；返回值 u64 与运行时的 uint64_t 对齐。
    m.insert("Hash".to_string(), vec!["hash".to_string()]);
    // Ord 没有方法名：`impl Ord for P {}` 是空体标记，比较函数由 codegen
    // 按字段声明顺序生成（§11.4.2），方法表为空即“不要求实现任何方法”。
    m.insert("Ord".to_string(), Vec::new());
    m.insert("IntoIterator".to_string(), vec!["into_iter".to_string()]);
    m
}

/// 内建 `IntoIterator` 的协议签名：`type Item; fn into_iter(&self): Iter<Self::Item>`。
fn builtin_intoiter_item(t: &Ty) -> Option<Ty> {
    match t {
        Ty::Array(e, _) | Ty::Slice(e) => Some((**e).clone()),
        Ty::Named { name, args }
            if (name == "Vec" || name == "Range" || name == "Iter") && args.len() == 1 =>
        {
            Some(args[0].clone())
        }
        Ty::Ref { inner, .. } => builtin_intoiter_item(inner),
        _ => None,
    }
}

fn builtin_intoiterator_sig() -> FnSig {
    FnSig {
        span: Span::default(),
        name: "into_iter".to_string(),
        generics: Vec::new(),
        is_async: false,
        is_blocking: false,
        params: vec![Param {
            name: Some("self".to_string()),
            self_kind: Some(SelfKind::Ref),
            is_mut: false,
            ty: None,
            span: Span::default(),
            label: false,
            optional: false,
            default: None,
        }],
        ret: Some(Type::Path {
            path: vec!["Iter".to_string()],
            args: vec![Type::Path {
                path: vec!["Self".to_string(), "Item".to_string()],
                args: Vec::new(),
            }],
        }),
        body: None,
    }
}

/// 用参数类型模式匹配实参类型，推断泛型实参（只处理直接出现的位置）。
/// 把多 trait 交集键 `"A + B"` 按顶层 `" + "` 拆成成员（跳过 `<...>` 内的 `+`）。
fn split_dyn_join(tr: &str) -> Option<Vec<String>> {
    let bytes = tr.as_bytes();
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'<' => depth += 1,
            b'>' => depth -= 1,
            b'+' if depth == 0
                && i >= 1
                && bytes[i - 1] == b' '
                && i + 1 < bytes.len()
                && bytes[i + 1] == b' ' =>
            {
                out.push(tr[start..i - 1].to_string());
                start = i + 2;
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    if out.is_empty() {
        None
    } else {
        out.push(tr[start..].to_string());
        Some(out)
    }
}

fn unify(pat: &Ty, act: &Ty, out: &mut HashMap<String, Ty>) {
    match (pat, act) {
        (Ty::Param(n), t) => {
            if !matches!(t, Ty::Param(m) if m == n) {
                out.entry(n.clone()).or_insert_with(|| t.clone());
            }
        }
        (
            Ty::Projection {
                param: pp,
                trait_name: pt,
                assoc: pa,
            },
            Ty::Projection {
                param: ap,
                trait_name: at,
                assoc: aa,
            },
        ) if pt == at && pa == aa => unify(pp, ap, out),
        (Ty::Ref { inner: p, .. }, Ty::Ref { inner: a, .. }) => unify(p, a, out),
        (Ty::Array(p, _), Ty::Array(a, _)) => unify(p, a, out),
        (Ty::Slice(p), Ty::Slice(a)) => unify(p, a, out),
        (Ty::Tuple(ps), Ty::Tuple(as_)) => {
            for (p, a) in ps.iter().zip(as_.iter()) {
                unify(p, a, out);
            }
        }
        (Ty::Named { name: pn, args: pa }, Ty::Named { name: an, args: aa }) if pn == an => {
            for (p, a) in pa.iter().zip(aa.iter()) {
                unify(p, a, out);
            }
        }
        (
            Ty::Fn {
                params: pp,
                ret: pr,
                ..
            },
            Ty::Fn {
                params: ap,
                ret: ar,
                ..
            },
        ) => {
            for (p, a) in pp.iter().zip(ap.iter()) {
                unify(p, a, out);
            }
            unify(pr, ar, out);
        }
        _ => {}
    }
}

/// 把已具体化的语义类型转回 AST 类型（供 lowering 补 `let` 标注）。
fn ty_to_ast(t: &Ty) -> Option<Type> {
    let scalar = |name: &str| Type::Path {
        path: vec![name.to_string()],
        args: Vec::new(),
    };
    Some(match t {
        Ty::Unit => Type::Tuple(Vec::new()),
        Ty::Never => Type::Never,
        Ty::Bool => scalar("bool"),
        Ty::Char => scalar("char"),
        Ty::Int(k) => scalar(k.name()),
        Ty::Float(k) => scalar(k.name()),
        Ty::Str => scalar("str"),
        Ty::Named { name, args } => Type::Path {
            path: name.split("::").map(str::to_string).collect(),
            args: args.iter().map(ty_to_ast).collect::<Option<Vec<_>>>()?,
        },
        Ty::Ref { mutable, inner } => Type::Ref {
            mutable: *mutable,
            inner: Box::new(ty_to_ast(inner)?),
        },
        Ty::Ptr(inner) => Type::Path {
            path: vec!["Ptr".to_string()],
            args: vec![ty_to_ast(inner)?],
        },
        Ty::Slice(inner) => Type::Slice(Box::new(ty_to_ast(inner)?)),
        Ty::Dyn {
            trait_name,
            trait_args,
            bindings,
            parts,
        } => {
            let mut ast_parts = Vec::new();
            if parts.is_empty() {
                ast_parts.push(DynTrait {
                    path: trait_name
                        .split('<')
                        .next()
                        .unwrap_or(trait_name)
                        .split("::")
                        .map(str::to_string)
                        .collect(),
                    args: trait_args
                        .iter()
                        .map(ty_to_ast)
                        .collect::<Option<Vec<_>>>()?,
                    bindings: bindings
                        .iter()
                        .map(|(n, t)| Some((n.clone(), ty_to_ast(t)?)))
                        .collect::<Option<Vec<_>>>()?,
                });
            } else {
                for (i, (mkey, margs)) in parts.iter().enumerate() {
                    ast_parts.push(DynTrait {
                        path: mkey
                            .split('<')
                            .next()
                            .unwrap_or(mkey)
                            .split("::")
                            .map(str::to_string)
                            .collect(),
                        args: margs.iter().map(ty_to_ast).collect::<Option<Vec<_>>>()?,
                        bindings: if i == 0 {
                            bindings
                                .iter()
                                .map(|(n, t)| Some((n.clone(), ty_to_ast(t)?)))
                                .collect::<Option<Vec<_>>>()?
                        } else {
                            Vec::new()
                        },
                    });
                }
            }
            Type::Dyn(ast_parts)
        }
        Ty::Tuple(items) => Type::Tuple(items.iter().map(ty_to_ast).collect::<Option<Vec<_>>>()?),
        Ty::Fn {
            is_mut,
            params,
            ret,
        } => Type::Fn {
            is_mut: *is_mut,
            params: params.iter().map(ty_to_ast).collect::<Option<Vec<_>>>()?,
            ret: Some(Box::new(ty_to_ast(ret)?)),
        },
        Ty::Param(name) => scalar(name),
        Ty::Projection { param, assoc, .. } => match &**param {
            Ty::Param(p) => Type::Path {
                path: vec![p.clone(), assoc.clone()],
                args: Vec::new(),
            },
            _ => return None,
        },
        Ty::Array(..) | Ty::Future(_) | Ty::Error => return None,
    })
}

/// 把 AST 类型里的指定泛型参数名替换成实参类型（trait 实例化用）。
fn subst_ast_type(t: &Type, map: &HashMap<String, Type>) -> Type {
    match t {
        Type::Path { path, args } => {
            if args.is_empty() && path.len() == 1 {
                if let Some(rep) = map.get(&path[0]) {
                    return rep.clone();
                }
            }
            Type::Path {
                path: path.clone(),
                args: args.iter().map(|a| subst_ast_type(a, map)).collect(),
            }
        }
        Type::Ref { mutable, inner } => Type::Ref {
            mutable: *mutable,
            inner: Box::new(subst_ast_type(inner, map)),
        },
        Type::Array { elem, len } => Type::Array {
            elem: Box::new(subst_ast_type(elem, map)),
            len: len.clone(),
        },
        Type::Slice(inner) => Type::Slice(Box::new(subst_ast_type(inner, map))),
        Type::Tuple(items) => Type::Tuple(items.iter().map(|t| subst_ast_type(t, map)).collect()),
        Type::Fn {
            is_mut,
            params,
            ret,
        } => Type::Fn {
            is_mut: *is_mut,
            params: params.iter().map(|t| subst_ast_type(t, map)).collect(),
            ret: ret.as_ref().map(|r| Box::new(subst_ast_type(r, map))),
        },
        Type::Dyn(parts) => Type::Dyn(
            parts
                .iter()
                .map(|p| DynTrait {
                    path: p.path.clone(),
                    args: p.args.iter().map(|a| subst_ast_type(a, map)).collect(),
                    bindings: p
                        .bindings
                        .iter()
                        .map(|(n, t)| (n.clone(), subst_ast_type(t, map)))
                        .collect(),
                })
                .collect(),
        ),
        Type::Raise { base, err } => Type::Raise {
            base: Box::new(subst_ast_type(base, map)),
            err: match err {
                RaiseAnn::Concrete(e) => RaiseAnn::Concrete(Box::new(subst_ast_type(e, map))),
                RaiseAnn::Poly => RaiseAnn::Poly,
            },
        },
        Type::Never => Type::Never,
    }
}

fn subst_trait_ref(tr: &TraitRef, map: &HashMap<String, Type>) -> TraitRef {
    TraitRef {
        path: tr.path.clone(),
        args: tr.args.iter().map(|a| subst_ast_type(a, map)).collect(),
    }
}

fn generic_names(g: &[GenericParam]) -> Vec<String> {
    g.iter().map(|p| p.name.clone()).collect()
}

/// 类型里是否出现了给定的泛型参数名（决定关联函数实参要不要带期望类型提示）
fn ty_mentions(t: &Ty, gens: &[String]) -> bool {
    match t {
        Ty::Param(n) => gens.iter().any(|g| g == n),
        Ty::Ref { inner, .. } | Ty::Array(inner, _) | Ty::Slice(inner) | Ty::Future(inner) => {
            ty_mentions(inner, gens)
        }
        Ty::Tuple(items) => items.iter().any(|t| ty_mentions(t, gens)),
        Ty::Fn { params, ret, .. } => {
            params.iter().any(|t| ty_mentions(t, gens)) || ty_mentions(ret, gens)
        }
        Ty::Named { args, .. } => args.iter().any(|t| ty_mentions(t, gens)),
        _ => false,
    }
}

fn strip_ref(t: &Ty) -> Ty {
    match t {
        Ty::Ref { inner, .. } => (**inner).clone(),
        other => other.clone(),
    }
}

fn ty_args(t: &Ty, _name: &str) -> Vec<Ty> {
    match t {
        Ty::Named { args, .. } => args.clone(),
        Ty::Ref { inner, .. } => ty_args(inner, _name),
        _ => Vec::new(),
    }
}

/// `impl Pair<T>` 目标类型里的类型参数名（只认最简单的单段路径）
/// `impl` 头上生效的泛型参数名：先取显式声明的（`impl<T: Ord> Vec<T>`），
/// 再补目标里出现的裸名（`impl Vec<T>` 的老写法）。
fn impl_block_generics(b: &crate::ast::ImplBlock) -> Vec<String> {
    let mut out: Vec<String> = generic_names(&b.generics);
    for g in impl_target_generics(&b.target) {
        if !out.contains(&g) {
            out.push(g);
        }
    }
    out
}

/// 合并两份「参数名 -> 约束」表：同名参数的约束取并集。
fn merge_bounds(
    mut a: Vec<(String, Vec<String>)>,
    b: &[(String, Vec<String>)],
) -> Vec<(String, Vec<String>)> {
    for (g, bs) in b {
        match a.iter_mut().find(|(n, _)| n == g) {
            Some((_, have)) => {
                for x in bs {
                    if !have.contains(x) {
                        have.push(x.clone());
                    }
                }
            }
            None => a.push((g.clone(), bs.clone())),
        }
    }
    a
}

fn impl_target_generics(t: &crate::ast::Type) -> Vec<String> {
    match t {
        crate::ast::Type::Path { args, .. } if !args.is_empty() => args
            .iter()
            .filter_map(|a| match a {
                crate::ast::Type::Path { path, args } if args.is_empty() && path.len() == 1 => {
                    Some(path[0].clone())
                }
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// 内建类型在 `methods` 表里的键：`impl str { … }` 注册成 `("str", name)`。
/// 只列「可以用 impl 扩展」的内建类型；`Ty::Named` 走原有路径，不在这里。
fn builtin_impl_key(t: &Ty) -> Option<String> {
    match t {
        Ty::Str => Some("str".into()),
        Ty::Char => Some("char".into()),
        Ty::Bool => Some("bool".into()),
        Ty::Int(k) => Some(k.name().to_string()),
        Ty::Float(k) => Some(k.name().to_string()),
        _ => None,
    }
}

fn type_key(t: &Ty) -> Option<String> {
    match strip_ref(t) {
        Ty::Named { name, .. } => Some(name),
        Ty::Int(k) => Some(k.name().to_string()),
        Ty::Float(k) => Some(k.name().to_string()),
        Ty::Bool => Some("bool".into()),
        Ty::Char => Some("char".into()),
        Ty::Str => Some("str".into()),
        _ => None,
    }
}

// ---- Impl 键设计 v1（docs/design/流星语言Impl键设计-v1.md）-----------------
// 三态键：内建 / 裸名 / 指纹。`type_key` 保持原样（drop 分析按类型名不分实例），
// 这里新增的 `impl_key` 才是 impl 表（methods / trait_impls）的注册与查表键。

/// 名字净化（与 codegen 的 `sanitize` 同口径）——指纹键的 base。
fn sanitize_name(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// 类型里是否出现泛型参数（`Ty::Param`）。具体实例的实参全为具体类型时落
/// 指纹键；含参数（`impl Vec<T>` / `impl Map<K, V>` 的 open-args 写法）落裸名键。
fn ty_has_param(t: &Ty) -> bool {
    match t {
        Ty::Param(_) => true,
        Ty::Projection { param, .. } => ty_has_param(param),
        Ty::Named { args, .. } => args.iter().any(ty_has_param),
        Ty::Ref { inner, .. } | Ty::Array(inner, _) | Ty::Slice(inner) | Ty::Future(inner) => {
            ty_has_param(inner)
        }
        Ty::Tuple(items) | Ty::Fn { params: items, .. } => items.iter().any(ty_has_param),
        _ => false,
    }
}

/// sema 侧的 mangle（与 codegen 的 `mangle_ty(CTy)` 逐项同口径），用于具体
/// 实例指纹的实参部分。`isize` 与 `i64` 沿用既有同型口径（都落 `i64`）。
fn ty_mangle(t: &Ty) -> String {
    match t {
        Ty::Int(k) => {
            if *k == IntTy::Isize {
                "i64".into()
            } else {
                k.name().into()
            }
        }
        Ty::Float(FloatTy::F32) => "f32".into(),
        Ty::Float(FloatTy::F64) => "f64".into(),
        Ty::Bool => "b".into(),
        Ty::Char => "c".into(),
        Ty::Str => "s".into(),
        Ty::Unit => "u".into(),
        Ty::Named { name, args } => {
            if name == "Vec" && args.len() == 1 {
                format!("vc{}", ty_mangle(&args[0]))
            } else if name == "Map" && args.len() == 2 {
                format!("mp{}_{}", ty_mangle(&args[0]), ty_mangle(&args[1]))
            } else if name == "Set" && args.len() == 1 {
                // codegen 里 `Set<T>` 就是 `Map<T, bool>`。
                format!("mp{}_b", ty_mangle(&args[0]))
            } else if args.is_empty() {
                format!("T{}", sanitize_name(name))
            } else {
                // 嵌套的具体实例（`Pair<Vec<i32>>` 的实参）：codegen 先把内层
                // 单态化成 `CTy::Named(cname)`，mangle 后是 `T + sanitize(cname)`。
                let cname = impl_fingerprint_raw(name, args);
                format!("T{}", sanitize_name(&cname))
            }
        }
        Ty::Ref { inner, mutable } => {
            format!("{}r{}", if *mutable { "m" } else { "c" }, ty_mangle(inner))
        }
        Ty::Array(e, n) => format!("a{}_{}", n, ty_mangle(e)),
        Ty::Slice(e) => format!("sl{}", ty_mangle(e)),
        Ty::Tuple(items) => format!(
            "t{}",
            items.iter().map(ty_mangle).collect::<Vec<_>>().join("_")
        ),
        Ty::Future(_) => "fu".into(),
        Ty::Dyn {
            trait_name,
            bindings,
            ..
        } => {
            let mut out = format!("dy{}", sanitize_name(trait_name));
            for (n, t) in bindings {
                out.push_str("__");
                out.push_str(&sanitize_name(n));
                out.push('_');
                out.push_str(&ty_mangle(t));
            }
            out
        }
        Ty::Projection {
            param,
            trait_name,
            assoc,
        } => format!(
            "pr{}_{}_{}",
            ty_mangle(param),
            sanitize_name(trait_name),
            sanitize_name(assoc)
        ),
        other => other.render(),
    }
}

/// 指纹原始拼接：`sanitize(base) + "__" + mangle(arg)`×N——与 codegen
/// `instantiate_struct` 的 cname 逐字同源。
fn impl_fingerprint_raw(base: &str, args: &[Ty]) -> String {
    let mut out = sanitize_name(base);
    for a in args {
        out.push_str("__");
        out.push_str(&ty_mangle(a));
    }
    out
}

/// impl 表的三态键（设计稿 §4.1）：
/// - 目标带实参且实参全具体 → 指纹（`Pair<i32>` → `Pair__i64`）；
/// - 目标带实参但含类型参数 → 裸名（`Vec<T>` / `Map<K, V>`）；
/// - 目标无实参（含内建类型）→ 与 `type_key` 一致（内建 / 裸名）。
fn impl_key(t: &Ty) -> Option<String> {
    match strip_ref(t) {
        Ty::Named { name, args } if !args.is_empty() => {
            if args.iter().any(ty_has_param) {
                Some(name)
            } else {
                Some(impl_fingerprint_raw(&name, &args))
            }
        }
        other => type_key(&other),
    }
}

/// 是否是无后缀整数字面量（`0` 这种可以跟随上下文的写法）
fn is_int_literal(e: Option<&Expr>) -> bool {
    matches!(e.map(|e| &e.kind), Some(ExprKind::Int { suffix: None, .. }))
}

/// 把父 trait impl 的目标类型与子 impl 的目标类型对齐，得到父泛型参数到子类型实参的映射。
/// 用于父 impl 写在子 impl 后面时，仍能把父关联类型绑定里的 `T` 换到子 impl 的泛型参数。
fn align_target_params(p: &Ty, c: &Ty, out: &mut HashMap<String, Ty>) -> bool {
    match (p, c) {
        (Ty::Param(n), c) => match out.get(n) {
            Some(prev) => prev == c,
            None => {
                out.insert(n.clone(), c.clone());
                true
            }
        },
        (Ty::Named { name: n1, args: a1 }, Ty::Named { name: n2, args: a2 })
            if n1 == n2 && a1.len() == a2.len() =>
        {
            a1.iter()
                .zip(a2.iter())
                .all(|(x, y)| align_target_params(x, y, out))
        }
        (
            Ty::Ref {
                mutable: m1,
                inner: i1,
            },
            Ty::Ref {
                mutable: m2,
                inner: i2,
            },
        ) if m1 == m2 => align_target_params(i1, i2, out),
        (Ty::Array(e1, n1), Ty::Array(e2, n2)) if n1 == n2 => align_target_params(e1, e2, out),
        (Ty::Slice(e1), Ty::Slice(e2)) => align_target_params(e1, e2, out),
        (Ty::Ptr(e1), Ty::Ptr(e2)) => align_target_params(e1, e2, out),
        (Ty::Future(e1), Ty::Future(e2)) => align_target_params(e1, e2, out),
        (Ty::Tuple(a), Ty::Tuple(b)) if a.len() == b.len() => a
            .iter()
            .zip(b.iter())
            .all(|(x, y)| align_target_params(x, y, out)),
        _ => p == c,
    }
}

fn substitute(generics: &[String], args: &[Ty], t: &Ty) -> Ty {
    match t {
        Ty::Param(p) => match generics.iter().position(|g| g == p) {
            Some(i) => args.get(i).cloned().unwrap_or(Ty::Error),
            None => t.clone(),
        },
        Ty::Projection {
            param,
            trait_name,
            assoc,
        } => Ty::Projection {
            param: Box::new(substitute(generics, args, param)),
            trait_name: trait_name.clone(),
            assoc: assoc.clone(),
        },
        Ty::Ref { mutable, inner } => Ty::Ref {
            mutable: *mutable,
            inner: Box::new(substitute(generics, args, inner)),
        },
        Ty::Dyn {
            trait_name,
            trait_args,
            bindings,
            parts,
        } => {
            let new_args: Vec<Ty> = trait_args
                .iter()
                .map(|a| substitute(generics, args, a))
                .collect();
            let new_parts: Vec<(String, Vec<Ty>)> = parts
                .iter()
                .map(|(k, ps)| {
                    let new_ps: Vec<Ty> =
                        ps.iter().map(|a| substitute(generics, args, a)).collect();
                    let new_k = if new_ps.is_empty() {
                        k.clone()
                    } else {
                        let base = k.split('<').next().unwrap_or(k);
                        format!(
                            "{}<{}>",
                            base,
                            new_ps
                                .iter()
                                .map(|t| t.render())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    };
                    (new_k, new_ps)
                })
                .collect();
            let new_name = if new_parts.len() <= 1 {
                if new_args.is_empty() {
                    trait_name.clone()
                } else {
                    let base = trait_name.split('<').next().unwrap_or(trait_name);
                    format!(
                        "{}<{}>",
                        base,
                        new_args
                            .iter()
                            .map(|t| t.render())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            } else {
                let mut keys: Vec<String> = new_parts.iter().map(|(k, _)| k.clone()).collect();
                keys.sort();
                keys.dedup();
                keys.join(" + ")
            };
            Ty::Dyn {
                trait_name: new_name,
                trait_args: new_args,
                bindings: bindings
                    .iter()
                    .map(|(n, b)| (n.clone(), substitute(generics, args, b)))
                    .collect(),
                parts: new_parts,
            }
        }
        Ty::Array(e, n) => Ty::Array(Box::new(substitute(generics, args, e)), *n),
        Ty::Slice(e) => Ty::Slice(Box::new(substitute(generics, args, e))),
        Ty::Tuple(items) => Ty::Tuple(
            items
                .iter()
                .map(|i| substitute(generics, args, i))
                .collect(),
        ),
        Ty::Fn {
            is_mut,
            params,
            ret,
        } => Ty::Fn {
            is_mut: *is_mut,
            params: params
                .iter()
                .map(|p| substitute(generics, args, p))
                .collect(),
            ret: Box::new(substitute(generics, args, ret)),
        },
        Ty::Named { name, args: a } => Ty::Named {
            name: name.clone(),
            args: a.iter().map(|x| substitute(generics, args, x)).collect(),
        },
        other => other.clone(),
    }
}

fn arm_span(_arm: &MatchArm) -> Span {
    Span::default()
}

impl ImplBlock {
    fn target_span(&self) -> Span {
        Span::default()
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 析构分析（规范 §3、§8.1 的 P1/P2、§8.5 的定义级诊断）
// ---------------------------------------------------------------------------

/// 规范 §8.1 P1 的 `DropKind`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropKind {
    /// 无 `drop()` 且字段都不需要释放：不合成 glue（§3.6）
    None,
    /// 用户自定义 `drop()`（§3.2）
    User,
    /// 编译器按字段合成的 glue（§3.1）
    Auto,
}

impl Default for DropKind {
    fn default() -> Self {
        DropKind::None
    }
}

/// 规范 §8.2 的 `DropInfo`（P1 + P2 的结果）。
#[derive(Clone, Debug, Default)]
pub struct DropInfo {
    pub kind: DropKind,
    /// `NeedsRelease(T)`：只影响 glue 与检查，不影响任何函数签名（§3.4）
    pub needs_release: bool,
    /// 字段声明顺序，供逆序释放生成（§4.4）
    pub field_order: Vec<String>,
    /// `MustClose`：类型上声明了 `close()`，未关闭时给 `W0101`（§6.7）
    pub must_close: bool,
}

impl Checker {
    /// 容器/内建泛型：释放责任由元素类型决定（§3.5）
    fn builtin_container_args(name: &str) -> Option<usize> {
        Some(match name {
            "Vec" | "Set" | "Iter" | "Option" => 1,
            "Map" | "Result" => 2,
            _ => return None,
        })
    }

    /// `NeedsRelease(ty)`，`rel` 是已确定有释放责任的具名类型集合
    fn ty_needs_release(&self, t: &Ty, rel: &HashSet<String>) -> bool {
        match t {
            Ty::Named { name, args } => {
                if name == "RawBuf" && args.len() == 1 {
                    return true;
                }
                if rel.contains(name) {
                    return true;
                }
                match Self::builtin_container_args(name) {
                    Some(n) => args.iter().take(n).any(|a| self.ty_needs_release(a, rel)),
                    // 用户泛型 struct：字段含 Ty::Param，单态化后才能定；此处按不含处理（§3.5）
                    None => false,
                }
            }
            Ty::Array(e, _) => self.ty_needs_release(e, rel),
            Ty::Tuple(items) => items.iter().any(|t| self.ty_needs_release(t, rel)),
            // 引用不拥有被指向对象（§7.5）
            Ty::Ref { .. } | Ty::Slice(_) => false,
            _ => false,
        }
    }

    /// P1+P2：收集 DropKind / NeedsRelease / MustClose，并做定义级检查。
    fn drop_analysis(&mut self, prog: &Program) {
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut user_drop: HashSet<String> = HashSet::new();
        let mut must_close: HashSet<String> = HashSet::new();

        fn walk(
            items: &[Item],
            mod_path: &mut Vec<String>,
            lower: &dyn Fn(&[String], &Type) -> Option<String>,
            seen: &mut HashMap<String, usize>,
            user_drop: &mut HashSet<String>,
            must_close: &mut HashSet<String>,
            out: &mut Vec<(&'static str, String, Span)>,
        ) {
            for item in items {
                match item {
                    Item::Impl(b) => {
                        let Some(key) = lower(mod_path, &b.target) else {
                            continue;
                        };
                        for m in &b.methods {
                            match m.name.as_str() {
                                "drop" => {
                                    let n = seen.entry(key.clone()).or_insert(0);
                                    *n += 1;
                                    if *n > 1 {
                                        out.push((
                                            "E0202",
                                            format!(
                                                "类型 `{key}` 重复定义 `drop`（§2.1：至多一个）"
                                            ),
                                            m.span,
                                        ));
                                        continue;
                                    }
                                    if m.is_async {
                                        out.push((
                                            "E0201",
                                            "v1 不支持 `async fn drop()`；异步收尾请使用 close()（§2.3、§2.4）"
                                                .into(),
                                            m.span,
                                        ));
                                    }
                                    let extra = m.params.iter().any(|p| p.self_kind.is_none());
                                    if extra || m.ret.is_some() || m.is_pub {
                                        out.push((
                                            "E0203",
                                            "`drop` 不得声明参数、返回类型，也不得声明为 pub（§2.1）"
                                                .into(),
                                            m.span,
                                        ));
                                    }
                                    user_drop.insert(key.clone());
                                }
                                "close" => {
                                    // §6.1：`close` 必须是同步、取 `&mut self`、返回 `Result`
                                    // 的方法。否则状态机（Open→Closing→Closed）无法推进，
                                    // 失败也无法带 `retryable` 上报。
                                    if m.is_async {
                                        out.push((
                                            "LX0215",
                                            format!(
                                                "`{key}` 的 `close` 不能是 `async`（§6.1）：\
                                                 同步收尾才能在 `defer` 与作用域退出时执行"
                                            ),
                                            m.span,
                                        ));
                                    }
                                    match m.params.iter().find_map(|p| p.self_kind) {
                                        Some(SelfKind::RefMut) | Some(SelfKind::Value) => {}
                                        Some(SelfKind::Ref) => out.push((
                                            "LX0215",
                                            format!(
                                                "`{key}` 的 `close` 取 `&self`，无法推进关闭状态（§6.1 要求 `&mut self`）"
                                            ),
                                            m.span,
                                        )),
                                        _ => out.push((
                                            "LX0215",
                                            format!(
                                                "`{key}` 的 `close` 缺少 `&mut self` 接收者（§6.1）"
                                            ),
                                            m.span,
                                        )),
                                    }
                                    if let Some(r) = &m.ret {
                                        let is_result = matches!(
                                            r,
                                            Type::Path { path, .. }
                                                if path.last().is_some_and(|s| s == "Result")
                                        );
                                        if !is_result {
                                            out.push((
                                                "LX0215",
                                                format!(
                                                    "`{key}` 的 `close` 必须返回 `Result<(), CloseError>`（§6.1），\
                                                     以便区分可重试与终态失败"
                                                ),
                                                m.span,
                                            ));
                                        }
                                    }
                                    must_close.insert(key.clone());
                                }
                                _ => {}
                            }
                        }
                    }
                    Item::Mod(m) => {
                        if let Some(inner) = &m.items {
                            mod_path.push(m.name.clone());
                            walk(inner, mod_path, lower, seen, user_drop, must_close, out);
                            mod_path.pop();
                        }
                    }
                    _ => {}
                }
            }
        }

        let mut decl_diags = Vec::new();
        {
            let structs = &self.structs;
            let enums = &self.enums;
            let lower = |mp: &[String], t: &Type| -> Option<String> {
                let gens = impl_target_generics(t);
                let ty = match t {
                    Type::Path { path, args } if args.is_empty() && !path.is_empty() => {
                        if path.len() == 1 {
                            let name = &path[0];
                            let mut found = None;
                            // 从当前模块向上找：core/net 里的 `impl TcpStream` 要落成
                            // `core::net::TcpStream`，否则独立检查 core 文件时根副本
                            // 与 core 副本会被算成同一类型的两次 drop（误报 E0202）。
                            for i in (0..=mp.len()).rev() {
                                let mut v = mp[..i].to_vec();
                                v.push(name.clone());
                                let k = v.join("::");
                                if structs.contains_key(&k) || enums.contains_key(&k) {
                                    found = Some(k);
                                    break;
                                }
                            }
                            found
                        } else {
                            let k = path.join("::");
                            if structs.contains_key(&k) || enums.contains_key(&k) {
                                Some(k)
                            } else {
                                None
                            }
                        }
                    }
                    _ => {
                        let _ = gens;
                        None
                    }
                };
                ty
            };
            let mut mod_path: Vec<String> = Vec::new();
            walk(
                &prog.items,
                &mut mod_path,
                &lower,
                &mut seen,
                &mut user_drop,
                &mut must_close,
                &mut decl_diags,
            );
        }
        self.diags
            .extend(decl_diags.into_iter().map(|(c, m, s)| Diag::new(c, m, s)));

        // NeedsRelease 的不动点：种子是用户定义 drop 的类型，沿字段包含关系向上传播。
        // 用不动点而不是递归，是为了让互递归的类型（`struct A { b: B }` / `struct B { a: A }`）
        // 也能收敛，不会无限展开。
        // 分层检查：基线的 `drop_infos` 已是闭包结果，needs_release 作种子；
        // 基线类型（`base_keys`）不重算也不覆盖（`drop_infos` 随基线克隆）。
        let mut rel: HashSet<String> = user_drop.clone();
        for (name, d) in self.drop_infos.iter() {
            if d.needs_release {
                rel.insert(name.clone());
            }
        }
        loop {
            let mut changed = false;
            for (name, info) in self.structs.iter() {
                if rel.contains(name) || self.base_keys.contains(name) {
                    continue;
                }
                if info
                    .fields
                    .iter()
                    .any(|(_, t)| self.ty_needs_release(t, &rel))
                {
                    rel.insert(name.clone());
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        for (name, info) in self.structs.iter() {
            if self.base_keys.contains(name) {
                continue;
            }
            let kind = if user_drop.contains(name) {
                DropKind::User
            } else if rel.contains(name) {
                DropKind::Auto
            } else {
                DropKind::None
            };
            self.drop_infos.insert(
                name.clone(),
                DropInfo {
                    kind,
                    needs_release: rel.contains(name),
                    field_order: info.fields.iter().map(|(n, _)| n.clone()).collect(),
                    must_close: must_close.contains(name),
                },
            );
        }
        for name in must_close {
            // 只声明 close 而没有 drop 的类型也要记录 MustClose（§6.7）
            if let Some(d) = self.drop_infos.get_mut(&name) {
                d.must_close = true;
            }
        }
    }

    // ---- `drop` 体的禁令检查（§2.3、§7.1；对应 §8.1 的 P5）----------------

    fn check_drop_body(&mut self, body: &Block) {
        let mut hits: Vec<(&'static str, String, Span)> = Vec::new();
        walk_drop_block(body, &mut hits);
        for (code, msg, span) in hits {
            self.diags.push(Diag::new(code, msg, span));
        }
    }
}

/// §17.5：drop 内疑似阻塞的函数名黑名单（W0110 补充检查）
fn is_blocking_blacklist(name: &str) -> bool {
    matches!(
        name,
        "sleep"
            | "sleep_ms"
            | "read"
            | "write"
            | "connect"
            | "accept"
            | "fsync"
            | "lock"
            | "join"
            | "recv"
            | "send"
            | "flush"
            | "wait"
    )
}

/// `self` / `self.a.b` 这类以 self 为根的接收者
fn rooted_at_self(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Index { base, .. } => rooted_at_self(base),
        ExprKind::SelfExpr => true,
        ExprKind::Field { base, .. } => rooted_at_self(base),
        ExprKind::Unary {
            op: UnOp::Deref,
            expr,
        } => rooted_at_self(expr),
        ExprKind::Group(inner) => rooted_at_self(inner),
        _ => false,
    }
}

/// §7.4：表达式里是否出现从 `self` 派生的借用（`&self.a`、`&mut self.a.b`）。
/// 只认「直接出现在逃逸位置」的形状：借用本身、元组/数组元素、括号与 `as`。
fn has_self_borrow(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Unary {
            op: UnOp::Ref | UnOp::RefMut,
            expr,
        } => rooted_at_self(expr),
        ExprKind::Group(inner) => has_self_borrow(inner),
        ExprKind::Tuple(items) | ExprKind::Array(items) => items.iter().any(has_self_borrow),
        ExprKind::Cast { expr, .. } => has_self_borrow(expr),
        _ => false,
    }
}

/// 会「把实参留下来」的容器/注册表方法：把借用交给它们等于延长寿命（§7.4）
fn is_storing_method(name: &str) -> bool {
    matches!(
        name,
        "insert" | "push" | "append" | "set" | "add" | "put" | "store" | "register"
    )
}

fn walk_drop_block(b: &Block, out: &mut Vec<(&'static str, String, Span)>) {
    for st in &b.stmts {
        walk_drop_stmt(st, out);
    }
}

fn walk_drop_stmt(st: &Stmt, out: &mut Vec<(&'static str, String, Span)>) {
    match &st.kind {
        StmtKind::Let { init, .. } => {
            // §7.1：只允许静态可确定的字段路径，动态索引部分移动报 E0304
            if let ExprKind::Index { base, .. } = &init.kind
                && rooted_at_self(base)
            {
                out.push((
                    "E0304",
                    "`drop` 内不得用动态索引把字段移出（§7.1）：请先取出整个字段或改用字段路径"
                        .into(),
                    init.span,
                ));
            }
            walk_drop_expr(init, out);
        }
        StmtKind::Defer(e) | StmtKind::ErrDefer(e) => walk_drop_expr(e, out),
        StmtKind::Assign { place, value, .. } => {
            // §7.4：把从 self 派生的借用存进字段/元素，等于自引用
            if matches!(&place.kind, ExprKind::Field { .. } | ExprKind::Index { .. })
                && rooted_at_self(place)
                && has_self_borrow(value)
            {
                out.push((
                    "E0302",
                    "`drop` 内不得把从 self 派生的借用存进自身（§7.4）：借用只在本次调用内有效"
                        .into(),
                    value.span,
                ));
            }
            walk_drop_expr(place, out);
            walk_drop_expr(value, out);
        }
        StmtKind::Return(Some(e)) => {
            if has_self_borrow(e) {
                // §7.4：借用不得作为返回值逃逸（比「不得返回业务值」更具体）
                out.push((
                    "E0302",
                    "`drop` 内从 self 派生的借用不得作为返回值逃逸（§7.4）：借用只在本次调用内有效"
                        .into(),
                    e.span,
                ));
            } else {
                // §2.3 第 4 条：drop 不得返回业务值 / 向外传播错误
                out.push((
                    "E0213",
                    "`drop` 不得返回业务值或向外传播错误（§2.3）：错误通道是 close()".into(),
                    st.span,
                ));
            }
            walk_drop_expr(e, out);
        }
        StmtKind::Return(None) => {}
        StmtKind::Break(Some(e)) => walk_drop_expr(e, out),
        StmtKind::Break(None) | StmtKind::Continue => {}
        StmtKind::While { cond, body } => {
            walk_drop_expr(cond, out);
            walk_drop_block(body, out);
        }
        StmtKind::Loop(body) => walk_drop_block(body, out),
        StmtKind::For { iter, body, .. } => {
            walk_drop_expr(iter, out);
            walk_drop_block(body, out);
        }
        StmtKind::Expr { expr, .. } => walk_drop_expr(expr, out),
    }
}

fn walk_drop_expr(e: &Expr, out: &mut Vec<(&'static str, String, Span)>) {
    match &e.kind {
        ExprKind::Call { callee, args, .. } => {
            match &callee.kind {
                ExprKind::Field { base, name } if name == "drop" => {
                    let msg = if matches!(base.kind, ExprKind::SelfExpr) {
                        "`drop` 内不得递归调用自身的 `drop()`（§2.3 第 3 条）"
                    } else {
                        "`drop` 内不得手动调用字段的 `drop()`（§2.3 第 3 条）；需要接管释放时机请把字段 move 成局部量（§4.8）"
                    };
                    out.push(("E0212", msg.into(), e.span));
                }
                ExprKind::Field { base, name } if name == "close" && rooted_at_self(base) => {
                    out.push((
                        "E0211",
                        "`drop` 内不得调用自身的 `close()`（§2.3 第 2 条）：close 是业务侧显式路径，drop 是兜底"
                            .into(),
                        e.span,
                    ));
                }
                ExprKind::Path(p) if p.last().map(|s| s.as_str()) == Some("spawn") => {
                    out.push((
                        "E0210",
                        "`drop` 内不得 spawn 新任务（§2.3 第 1 条）：drop 结束时 self 已失效"
                            .into(),
                        e.span,
                    ));
                }
                // §17.5：blocking fn 黑名单（W0110）——覆盖尚未标 `blocking` 的
                // 疑似阻塞函数；类型化检查（E0214）为主，黑名单为补充
                ExprKind::Path(p)
                    if p.last()
                        .map(|s| is_blocking_blacklist(s.as_str()))
                        .unwrap_or(false) =>
                {
                    out.push((
                        "W0110",
                        format!(
                            "`drop` 内调用的 `{}` 疑似阻塞（§5.5/§17.5）：如确会阻塞请标 `blocking fn`（届时报 E0214），清理段只允许不阻塞的底层释放",
                            p.last().unwrap().as_str()
                        ),
                        e.span,
                    ));
                }
                _ => {}
            }
            // §7.4：把从 self 派生的借用交给容器/注册表，寿命会超出本次调用
            if let ExprKind::Field { name, .. } = &callee.kind
                && is_storing_method(name)
                && args.iter().any(has_self_borrow)
            {
                out.push((
                    "E0302",
                    format!(
                        "`drop` 内不得把从 self 派生的借用交给 `{name}`（§7.4）：借用会在本次调用结束后失效"
                    ),
                    e.span,
                ));
            }
            walk_drop_expr(callee, out);
            for a in args {
                walk_drop_expr(a, out);
            }
        }
        ExprKind::Try(inner) => {
            out.push((
                "E0213",
                "`drop` 不得向外传播错误（§2.3 第 4 条）：`?` 在清理路径上没有可返回的错误位置"
                    .into(),
                e.span,
            ));
            walk_drop_expr(inner, out);
        }
        ExprKind::Unary { expr, .. } => walk_drop_expr(expr, out),
        ExprKind::Binary { lhs, rhs, .. } => {
            walk_drop_expr(lhs, out);
            walk_drop_expr(rhs, out);
        }
        ExprKind::Index { base, index } => {
            walk_drop_expr(base, out);
            walk_drop_expr(index, out);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            walk_drop_expr(base, out);
            if let Some(x) = lo {
                walk_drop_expr(x, out);
            }
            if let Some(x) = hi {
                walk_drop_expr(x, out);
            }
        }
        ExprKind::Field { base, .. } => walk_drop_expr(base, out),
        ExprKind::Cast { expr, .. } => walk_drop_expr(expr, out),
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for i in items {
                walk_drop_expr(i, out);
            }
        }
        ExprKind::ArrayRepeat { elem, count } => {
            walk_drop_expr(elem, out);
            walk_drop_expr(count, out);
        }
        ExprKind::Block(b) | ExprKind::Loop(b) => walk_drop_block(b, out),
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            walk_drop_expr(cond, out);
            walk_drop_block(then_block, out);
            if let Some(e) = else_ {
                walk_drop_expr(e, out);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            walk_drop_expr(scrutinee, out);
            for a in arms {
                if let Some(g) = &a.guard {
                    walk_drop_expr(g, out);
                }
                walk_drop_expr(&a.body, out);
            }
        }
        ExprKind::Closure { body, .. } => match body {
            ClosureBody::Expr(e) => walk_drop_expr(e, out),
            ClosureBody::Block(b) => walk_drop_block(b, out),
        },
        ExprKind::SpawnThread { body } => walk_drop_expr(body, out),
        // §17.3：spawn 的 body 也是 0 参闭包；task_group 块体按块走
        ExprKind::Spawn { body } => walk_drop_expr(body, out),
        ExprKind::SpawnBlocking { .. } => {
            out.push((
                "E0210",
                "`drop` 内不得 spawn_blocking（§2.3 第 1 条：drop 禁止 spawn）".to_string(),
                e.span,
            ));
        }
        ExprKind::TaskGroup { body } => walk_drop_block(body, out),
        ExprKind::Await { base } => walk_drop_expr(base, out),
        ExprKind::StructLit { fields, rest, .. } => {
            for f in fields {
                if let Some(v) = &f.value {
                    walk_drop_expr(v, out);
                }
            }
            if let Some(r) = rest {
                walk_drop_expr(r, out);
            }
        }
        ExprKind::Range { lo, hi, .. } => {
            if let Some(x) = lo {
                walk_drop_expr(x, out);
            }
            if let Some(x) = hi {
                walk_drop_expr(x, out);
            }
        }
        ExprKind::Group(inner) => walk_drop_expr(inner, out),
        _ => {}
    }
}

// ===== §17.2 `share` 能力推导（纯编译期，零运行时开销） =====

/// E0501 字段路径树的结点：本层的描述 + 下一层的字段标签与违例
struct ShareViol {
    /// 本层为何不可 share（叶子原因；复合层为空——由子层继续展开）
    leaf: Option<String>,
    /// 指向违例成员的标签（`字段 \`server\`` / `变体 \`Some\` 的载荷`）与子违例
    child: Option<(String, Box<ShareViol>)>,
}

impl Checker {
    /// §17.2 传染规则：`share(T)` 当且仅当 T 的全部成员都 share。
    /// - 值类型（整数/浮点/bool/char/str）share；
    /// - 容器按元素类型推导；
    /// - 借用（`&T`）不 share——借用不能跨线程；
    /// - 泛型参数（`Ty::Param`）在单态化前未知，按不共享处理（§16.3 的同一原则）；
    /// - 函数/闭包类型 share：v1 闭包按值捕获，捕获值自身的 share 检查在
    ///   spawn/spawn_thread 提交点按捕获集合做（E0502/E0503，M3/M4 接线）；
    /// - `unsafe share` 声明的类型直接判 share，不再看字段。
    fn is_share(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Unit | Ty::Never | Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) | Ty::Str => {
                true
            }
            // Error 不再引发连锁报错
            Ty::Error => true,
            Ty::Ref { .. } => false,
            // FFI 指针默认不 share（资源规范 §17.2）；跨线程要 `unsafe share` 显式担责
            Ty::Ptr(_) => false,
            Ty::Param(_) | Ty::Projection { .. } => false,
            Ty::Array(elem, _) | Ty::Slice(elem) => self.is_share(elem),
            Ty::Tuple(items) => items.iter().all(|t| self.is_share(t)),
            Ty::Fn { .. } => true,
            // 匿名 Future 装着任意跨挂起点状态：不 share（§16.5 的 dyn 版本
            // 按装箱前具体类型推导，v0 匿名一律不共享）
            Ty::Future(_) | Ty::Dyn { .. } => false,
            Ty::Named { name, args } => self.named_is_share(name, args),
        }
    }

    /// Named 类型的 share 判定：带缓存与递归保护（结果按类型文本缓存）。
    fn named_is_share(&self, name: &str, args: &[Ty]) -> bool {
        let key = if args.is_empty() {
            name.to_string()
        } else {
            format!(
                "{name}<{}>",
                args.iter()
                    .map(|t| t.render())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        if let Some(v) = self.share_cache.borrow().get(&key) {
            return *v;
        }
        // 进行中的递归：乐观 share。无裸指针的语言里，环只能经容器中转
        // （`struct Node { next: Vec<Node> }`），环本身不引入不可 share 成员；
        // 若环里真有借用/泛型参数，展开路径会在别的分支落到 false。
        if !self.share_visiting.borrow_mut().insert(key.clone()) {
            return true;
        }
        let result = self.compute_named_share(name, args);
        self.share_visiting.borrow_mut().remove(&key);
        self.share_cache.borrow_mut().insert(key, result);
        result
    }

    fn compute_named_share(&self, name: &str, args: &[Ty]) -> bool {
        // RawBuf 稿 §4.4（P5=A）：唯一所有者的可释放资源，永不 share
        if name == "RawBuf" {
            return false;
        }
        // 内建容器：按元素类型推导（§17.2「容器按元素类型推导」）
        match name {
            "Vec" | "Range" | "Iter" | "Set" => {
                return args.iter().all(|a| self.is_share(a));
            }
            // spawn_thread 的句柄本身可传递（await 之后才有跨线程语义）
            "JoinHandle" => return true,
            // §17.3：spawn 句柄是 malloc 的纯 C 结构（不进 GC 堆），可随容器传递
            "TaskHandle" => return true,
            "Map" => {
                return args.iter().all(|a| self.is_share(a));
            }
            _ => {}
        }
        // unsafe share 显式声明：作者承担责任（§17.2 末条），不再看字段。
        // 但含 `RawBuf` 的类型不放行（RawBuf 稿 §4.4 P5=A：跨线程释放没有安全视图）。
        if self
            .unsafe_share
            .iter()
            .any(|k| k.ends_with(name) || k == name)
            && !self.ty_contains_rawbuf(&Ty::Named {
                name: name.to_string(),
                args: args.to_vec(),
            })
        {
            return true;
        }
        if let Some(info) = self.struct_of(name) {
            let info = info.clone();
            let bound = bind_generic(&info.generics, args);
            return info
                .fields
                .iter()
                .all(|(_, ft)| self.is_share(&subst_ty(ft, &bound)));
        }
        if let Some(info) = self.enum_of(name) {
            let info = info.clone();
            let bound = bind_generic(&info.generics, args);
            let payloads: Vec<Ty> = info
                .variants
                .iter()
                .flat_map(|(_, vf)| match vf {
                    VarFields::Unit => Vec::new(),
                    VarFields::Tuple(ts) => ts.iter().map(|t| subst_ty(t, &bound)).collect(),
                    VarFields::Struct(fs) => fs.iter().map(|(_, t)| subst_ty(t, &bound)).collect(),
                })
                .collect();
            return payloads.iter().all(|t| self.is_share(t));
        }
        // 表里查不到的具名类型（依赖包的外部类型等）：默认不 share
        false
    }

    /// E0501 要求的字段路径树：从 ty 找第一条「不可 share」的路径逐层展开。
    /// 规范示例：
    /// ```text
    /// 类型 `App` 不是 `share`，不能跨线程共享
    ///   └─ 字段 `server` 不是 `share`
    ///      └─ 字段 `raw` 是 `*mut Conn`，默认不可跨线程共享
    /// ```
    fn share_violation(&self, ty: &Ty) -> Option<ShareViol> {
        if self.is_share(ty) {
            return None;
        }
        let leaf = |reason: String| {
            Some(ShareViol {
                leaf: Some(reason),
                child: None,
            })
        };
        match ty {
            Ty::Ref { .. } => leaf(format!("借用 `{}` 不能跨线程", ty.render())),
            Ty::Param(p) => leaf(format!("泛型参数 `{p}` 在单态化前未知，按不共享处理")),
            Ty::Named { name, args } => {
                // 先展开复合层：struct 找第一个违例字段，enum 找第一个违例变体。
                // 子层是叶子时把原因合并进同一行（对齐规范 E0501 示例的两行式树）。
                let expand = |label: String, sub: Option<ShareViol>| {
                    sub.map(|v| {
                        if let Some(reason) = v.leaf {
                            ShareViol {
                                leaf: Some(format!("{label}（{reason}）")),
                                child: None,
                            }
                        } else {
                            ShareViol {
                                leaf: None,
                                child: Some((label, Box::new(v))),
                            }
                        }
                    })
                };
                if let Some(info) = self.struct_of(name) {
                    let info = info.clone();
                    let bound = bind_generic(&info.generics, args);
                    for (fname, ft) in &info.fields {
                        let ft = subst_ty(ft, &bound);
                        if let Some(v) = self.share_violation(&ft) {
                            return expand(format!("字段 `{fname}` 不是 `share`"), Some(v));
                        }
                    }
                    return None;
                }
                if let Some(info) = self.enum_of(name) {
                    let info = info.clone();
                    let bound = bind_generic(&info.generics, args);
                    for (vname, vf) in &info.variants {
                        let payloads: Vec<Ty> = match vf {
                            VarFields::Unit => Vec::new(),
                            VarFields::Tuple(ts) => {
                                ts.iter().map(|t| subst_ty(t, &bound)).collect()
                            }
                            VarFields::Struct(fs) => {
                                fs.iter().map(|(_, t)| subst_ty(t, &bound)).collect()
                            }
                        };
                        for pt in &payloads {
                            if let Some(v) = self.share_violation(pt) {
                                return expand(
                                    format!("变体 `{vname}` 的载荷不是 `share`"),
                                    Some(v),
                                );
                            }
                        }
                    }
                    return None;
                }
                leaf(format!("类型 `{}` 默认不可跨线程共享", ty.render()))
            }
            // 容器/元组不可 share 必然因为元素不可 share
            Ty::Array(elem, _) | Ty::Slice(elem) => {
                let t = elem.clone();
                self.share_violation(&t).map(|v| ShareViol {
                    leaf: None,
                    child: Some((
                        format!("元素类型 `{}` 不是 `share`", ty.render()),
                        Box::new(v),
                    )),
                })
            }
            Ty::Tuple(items) => {
                for (i, it) in items.iter().enumerate() {
                    if let Some(v) = self.share_violation(it) {
                        return Some(ShareViol {
                            leaf: None,
                            child: Some((format!("第 {i} 个成员不是 `share`"), Box::new(v))),
                        });
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// 跨线程入口（M3/M4 的 spawn / spawn_thread / spawn_blocking 接线点）：
    /// ty 不可 share 时报 E0501，消息带字段路径树与修法帮助。
    /// v1 语言尚无跨线程入口，本方法先立框架（单测直接驱动）。
    #[allow(dead_code)]
    fn require_share(&mut self, ty: &Ty, span: Span, ctx: &str) {
        if self.is_share(ty) {
            return;
        }
        let header = format!(
            "类型 `{}` 不是 `share`，不能跨线程共享（{ctx}）",
            ty.render()
        );
        self.push_share_diag("E0501", ty, header, span);
    }

    /// E0503：spawn_thread 闭包捕获了不 share 的值（§17.4）。与 E0501 分开报，
    /// 因为修复方式不同——spawn 可以改本地任务，spawn_thread 必须改数据结构。
    fn require_share_spawn(&mut self, ty: &Ty, captured: Option<String>, span: Span) {
        let what = match captured {
            Some(n) => format!("捕获值 `{n}`"),
            None => "捕获值".into(),
        };
        let header = format!(
            "{what}（`{}`）不是 `share`，不能被 spawn_thread 的 OS 线程捕获",
            ty.render()
        );
        self.push_share_diag("E0503", ty, header, span);
    }

    /// §17.3：spawn 提交点的 share 检查（E0502）。与 E0503 分开报——修复方式
    /// 不同：spawn 的捕获改成 share 数据即可，spawn_thread 必须改数据结构。
    fn require_share_pool(&mut self, ty: &Ty, captured: Option<String>, span: Span) {
        let what = match captured {
            Some(n) => format!("捕获值 `{n}`"),
            None => "捕获值".into(),
        };
        let header = format!(
            "{what}（`{}`）不是 `share`，不能被 spawn 提交到工作池（任务可能被 work stealing 搬移，§17.3）",
            ty.render()
        );
        self.push_share_diag("E0502", ty, header, span);
    }

    /// 共享诊断骨架：首行 + 字段路径树 + 帮助（树由 M2 的 share_violation 构建）
    fn push_share_diag(&mut self, code: &'static str, ty: &Ty, header: String, span: Span) {
        let mut msg = header;
        if let Some(v) = self.share_violation(ty) {
            // 树形缩进：每层两个空格，结点前缀 `└─ `
            let mut prefix = String::from("  ");
            let mut cur = &v;
            loop {
                match (&cur.leaf, &cur.child) {
                    (Some(reason), _) => {
                        msg.push_str(&format!("\n{prefix}└─ {reason}"));
                    }
                    (None, Some((label, sub))) => {
                        msg.push_str(&format!("\n{prefix}└─ {label}"));
                        prefix.push_str("   ");
                        cur = sub.as_ref();
                        continue;
                    }
                    (None, None) => {}
                }
                break;
            }
            msg.push_str("\n帮助：若确认安全，可对包装类型声明 `unsafe share`，或改为持有互斥包装（如 Mutex）");
        }
        self.err_at(code, msg, span);
    }
}

/// 泛型形参 → 实参 的按名绑定（`generics[i]` 对应 `args[i]`）
fn bind_generic(generics: &[String], args: &[Ty]) -> HashMap<String, Ty> {
    let mut m = HashMap::new();
    for (i, g) in generics.iter().enumerate() {
        if let Some(a) = args.get(i) {
            m.insert(g.clone(), a.clone());
        }
    }
    m
}

/// 把 ty 里的 `Param(name)` 替换为绑定值（只替换当前层；嵌套 Named 的实参
/// 由其自身推导时处理）
fn subst_ty(ty: &Ty, bound: &HashMap<String, Ty>) -> Ty {
    match ty {
        Ty::Param(p) => bound.get(p).cloned().unwrap_or_else(|| ty.clone()),
        Ty::Named { name, args } => Ty::Named {
            name: name.clone(),
            args: args.iter().map(|a| subst_ty(a, bound)).collect(),
        },
        Ty::Ref { mutable, inner } => Ty::Ref {
            mutable: *mutable,
            inner: Box::new(subst_ty(inner, bound)),
        },
        Ty::Array(elem, n) => Ty::Array(Box::new(subst_ty(elem, bound)), *n),
        Ty::Slice(elem) => Ty::Slice(Box::new(subst_ty(elem, bound))),
        Ty::Tuple(items) => Ty::Tuple(items.iter().map(|t| subst_ty(t, bound)).collect()),
        Ty::Fn {
            is_mut,
            params,
            ret,
        } => Ty::Fn {
            is_mut: *is_mut,
            params: params.iter().map(|t| subst_ty(t, bound)).collect(),
            ret: Box::new(subst_ty(ret, bound)),
        },
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::check;
    use super::{Access, AccessKind, Borr, Checker, IntTy, Ty};
    use crate::diagnostics::Span;
    use crate::lexer::lex;
    use crate::parser::parse_program;

    fn diags_of(src: &str) -> Vec<crate::diagnostics::Diag> {
        let mut diags = Vec::new();
        let toks = lex(src, &mut diags);
        let prog = parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "语法错误：{diags:?}");
        check(&prog)
    }

    fn codes(src: &str) -> Vec<&'static str> {
        diags_of(src).into_iter().map(|d| d.code).collect()
    }

    /// 带依赖别名的检查：模拟 `lx.toml [deps]` 展开后的程序
    fn codes_with_deps(src: &str, deps: &[&str]) -> Vec<&'static str> {
        let mut diags = Vec::new();
        let toks = lex(src, &mut diags);
        let mut prog = parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "语法错误：{diags:?}");
        prog.pkg_deps = deps.iter().map(|d| d.to_string()).collect();
        prog.pkg_prefixes = prog.pkg_deps.clone();
        check(&prog).into_iter().map(|d| d.code).collect()
    }

    /// 依赖包（模块路径以依赖别名为前缀）里仍能解析根级预置类型 `Result`/`Option`
    /// 与全局 `core::*` 路径：不能因为包边界把候选键截断在依赖前缀里。
    #[test]
    fn dep_package_resolves_prelude_and_core_paths() {
        let src = "mod core {\n    mod demo {\n        pub fn make(): i32 { return 1 }\n    }\n}\nfn main() {\n    match json::f() {\n        Result::Ok(x) => println(x),\n        Result::Err(_) => println(0)\n    }\n}\nmod json {\n    pub fn f(): Result<i32, str> {\n        let x = core::demo::make()\n        return Result::Ok(x)\n    }\n}\n";
        assert_eq!(codes_with_deps(src, &["json"]), Vec::<&'static str>::new());
    }

    // ---- S13：可变迭代器（`Vec::iter_mut` / `&mut [T]::iter_mut`）----

    /// 正例：`for x in v.iter_mut()` 与具名句柄 + `next()` 都不报错
    #[test]
    fn iter_mut_positive() {
        let src = "fn f(v: &mut Vec<i32>) {\n    for x in v.iter_mut() { *x = *x * 2 }\n}\nfn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    f(&mut v)\n    let mut it = v.iter_mut()\n    let a = it.next()\n    println(v[0])\n}";
        assert_eq!(codes(src), Vec::<&'static str>::new());
    }

    /// 结构改动落在独占借用区间里：`push` / 下标赋值 / 重新绑定
    #[test]
    fn iter_mut_structural_change_rejected() {
        for (what, body) in [
            ("push", "for x in v.iter_mut() { v.push(2) }"),
            ("index write", "for x in v.iter_mut() { v[0] = 2 }"),
            (
                "rebind",
                "let it = v.iter_mut()\n    v = Vec::new()\n    for x in it { *x = 1 }",
            ),
        ] {
            let src = format!(
                "fn main() {{\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    {body}\n}}"
            );
            assert_eq!(codes(&src), vec!["LX0217"], "{what} 应该被拒");
        }
    }

    /// 借用存续期间的「读」也算冲突（保守近似，Rust 同样拒）
    #[test]
    fn iter_mut_read_conflicts_while_alive() {
        let src = "fn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    for x in v.iter_mut() { println(v.len()) }\n}";
        assert_eq!(codes(src), vec!["LX0216"]);
    }

    /// 接收者不可写：不可变绑定 / `&[T]` 都要 LX0204
    #[test]
    fn iter_mut_needs_writable_receiver() {
        let no_mut = "fn main() {\n    let v: Vec<i32> = Vec::new()\n    for x in v.iter_mut() { *x = 1 }\n}";
        assert_eq!(codes(no_mut), vec!["LX0204"]);

        let shared = "fn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    let s = &v[..]\n    for x in s.iter_mut() { *x = 1 }\n}";
        assert_eq!(codes(shared), vec!["LX0204"]);
    }

    /// 回归：`let it = v.iter()` 之后写 `v` 过去漏诊（`for` 不记访问 → 借用
    /// 区间零长度）。`for` 补记访问事件之后必须落 LX0217。
    #[test]
    fn shared_iter_binding_blocks_write_before_loop() {
        let src = "fn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    let it = v.iter()\n    v.push(2)\n    for x in it { println(x) }\n}";
        assert_eq!(codes(src), vec!["LX0217"]);
    }

    /// 回归：`&mut [T]` 上的子借用要撑长源向量的借用（reborrow），
    /// 否则 `let s = &mut v[..]; for x in s.iter_mut() { v.push(1) }` 漏诊。
    #[test]
    fn slice_mut_reborrow_extends_vec_borrow() {
        let bad = "fn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    let s = &mut v[..]\n    for x in s.iter_mut() { v.push(2) }\n}";
        assert_eq!(codes(bad), vec!["LX0217"]);

        let ok = "fn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    let s = &mut v[..]\n    for x in s.iter_mut() { *x = 1 }\n    println(v[0])\n}";
        assert_eq!(codes(ok), Vec::<&'static str>::new());
    }

    /// 第二十批：`resolve_borrows` 的索引化实现要保持同 local 同 region 才配对、
    /// 以及 reborrow 载体链多级传播结束点的语义。
    #[test]
    fn resolve_borrows_groups_by_site_and_propagates_carrier_chain() {
        let mut diags = Vec::new();
        let toks = lex("fn main() {}", &mut diags);
        let prog = parse_program(&toks, &mut diags);
        assert!(diags.is_empty());
        let mut c = Checker::new(&prog);
        c.fn_end = 100;
        let borr = |local: usize, carriers: Vec<usize>, span_start: usize| Borr {
            local,
            path: Vec::new(),
            mutable: true,
            start: 0,
            end: 0,
            escaped: false,
            escape_on_bind: false,
            min_end: 0,
            carriers,
            span: Span::new(span_start, span_start + 1),
            region: 0,
            scope: 0,
        };
        let access = |point: usize, local: usize, kind: AccessKind, region: usize| Access {
            point,
            local,
            path: Vec::new(),
            kind,
            region,
            span: Span::new(point, point + 1),
        };
        // b0(local1) 的载体链 local1 -> local2 -> local3；只有 local3 在点 50 被写，
        // 结束点必须沿载体链传播回 b0，才能和点 20 对 local1 的写冲突。
        c.borrows = vec![borr(1, vec![2], 10), borr(2, vec![3], 30)];
        c.accesses = vec![
            access(50, 3, AccessKind::Write, 0),
            access(20, 1, AccessKind::Write, 0),
            access(10, 1, AccessKind::Write, 1), // 不同 region：不得与 b0 配对
        ];
        c.resolve_borrows();
        assert_eq!(c.diags.len(), 1, "应只报一条冲突：{:?}", c.diags);
        assert_eq!(c.diags[0].code, "LX0217");
        assert_eq!(c.diags[0].span, Span::new(10, 11));
    }

    // ---- §17.2 share 能力推导 ----

    /// 只跑到签名阶段（声明与字段类型都已解析），供 share 推导单测直接查询
    fn share_checker(src: &str) -> Checker {
        let mut diags = Vec::new();
        let toks = lex(src, &mut diags);
        let prog = parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "语法错误：{diags:?}");
        let mut c = Checker::new(&prog);
        c.declare(&prog);
        c.install_builtin_types();
        c.signatures(&prog);
        c
    }

    fn named(name: &str) -> Ty {
        Ty::Named {
            name: name.into(),
            args: vec![],
        }
    }

    #[test]
    fn share_derives_through_fields_and_containers() {
        let c = share_checker(
            "struct Cfg { name: str, level: i32 }\n\
             struct App { cfg: Cfg, tag: str?, nums: Vec<i32> }\n\
             struct Bad { r: &i32 }\n\
             struct Wrap { b: Bad }",
        );
        assert!(c.is_share(&named("Cfg")), "值字段全 share → Cfg share");
        assert!(c.is_share(&named("App")), "嵌套复合 + 容器按元素推导");
        assert!(!c.is_share(&named("Bad")), "借用字段不 share");
        assert!(
            !c.is_share(&named("Wrap")),
            "传染：字段不 share → 整体不 share"
        );
        assert!(c.is_share(&Ty::Int(IntTy::I32)));
        assert!(c.is_share(&Ty::Str));
        assert!(!c.is_share(&Ty::Ref {
            mutable: false,
            inner: Box::new(Ty::Int(IntTy::I32)),
        }));
        // 容器按元素类型推导
        assert!(c.is_share(&Ty::Named {
            name: "Vec".into(),
            args: vec![Ty::Int(IntTy::I32)],
        }));
        assert!(!c.is_share(&Ty::Named {
            name: "Vec".into(),
            args: vec![named("Bad")],
        }));
        // 递归类型经容器间接引用自己：乐观 share（环不引入不可 share 成员）
        let c2 = share_checker("struct Node { children: Vec<Node> }");
        assert!(c2.is_share(&named("Node")));
    }

    #[test]
    fn share_enum_variants_and_generics() {
        let c = share_checker(
            "struct Bad { r: &i32 }\n\
             enum E { Num(i32), Wrapped(Bad) }\n\
             enum G<T> { Val(T), Nothing }",
        );
        assert!(!c.is_share(&named("E")), "变体载荷不 share → 整体不 share");
        assert!(c.is_share(&Ty::Named {
            name: "G".into(),
            args: vec![Ty::Int(IntTy::I32)],
        }));
        assert!(!c.is_share(&Ty::Named {
            name: "G".into(),
            args: vec![named("Bad")],
        }));
        // 泛型参数单态化前未知：按不共享处理
        assert!(!c.is_share(&Ty::Param("T".into())));
    }

    #[test]
    fn unsafe_share_struct_overrides_field_derivation() {
        let c = share_checker("struct W { r: &i32 }");
        assert!(!c.is_share(&named("W")));
        let c = share_checker("unsafe share struct W { r: &i32 }");
        assert!(
            c.is_share(&named("W")),
            "unsafe share 显式声明优先于字段推导"
        );
        // 语法层面干净（不惊动借用/移动检查路径）
        assert!(diags_of("unsafe share struct W { r: &i32 }\nfn main() {}").is_empty());
        let c = share_checker("unsafe share enum E { V(&i32) }");
        assert!(c.is_share(&named("E")), "unsafe share 对 enum 同样生效");
    }

    #[test]
    fn e0501_points_out_field_path_tree() {
        let src = "struct Conn { fd: i32 }\n\
                   struct Server { raw: &Conn }\n\
                   struct App { server: Server }";
        let mut c = share_checker(src);
        c.require_share(&named("App"), Span::default(), "提交给工作池");
        assert_eq!(
            c.diags.len(),
            1,
            "{:?}",
            c.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
        );
        assert_eq!(c.diags[0].code, "E0501");
        let m = &c.diags[0].msg;
        assert!(m.contains("类型 `App` 不是 `share`"), "{m}");
        assert!(m.contains("└─ 字段 `server` 不是 `share`"), "{m}");
        assert!(
            m.contains("字段 `raw` 不是 `share`（借用 `&Conn` 不能跨线程）"),
            "{m}"
        );
        assert!(m.contains("帮助"), "{m}");
    }

    #[test]
    fn unsafe_share_only_on_type_decls() {
        let mut diags = Vec::new();
        let toks = lex("unsafe share fn f() {}", &mut diags);
        let _ = parse_program(&toks, &mut diags);
        assert!(diags.iter().any(|d| d.code == "LX0282"), "{diags:?}");
    }

    // ---- §17.4 spawn_thread ----

    #[test]
    fn e0503_spawn_thread_capture_must_share() {
        // 借用字段不能跨 OS 线程：捕获值不 share → E0503（带字段路径树）
        let src = r#"
struct Bad { r: &i32 }
fn main() {
    let x = 1
    let b = Bad { r: &x }
    let h = spawn_thread { b }
    let v = h.await
    println(v)
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0503"), "{got:?}");
        let diags = diags_of(src);
        let m = &diags.iter().find(|d| d.code == "E0503").unwrap().msg;
        assert!(m.contains("捕获值 `b`"), "{m}");
        assert!(m.contains("字段 `r`"), "{m}");
    }

    #[test]
    fn e0503_spawn_thread_mut_capture_rejected() {
        let src = r#"
fn main() {
    let mut n = 0
    let h = spawn_thread { n += 1 }
    let v = h.await
    println(v)
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0503"), "{got:?}");
    }

    #[test]
    fn spawn_thread_ok_and_await_types_the_result() {
        let src = r#"
fn f(n: i64): i64 { n * 2 }
fn main() {
    let h = spawn_thread { f(21) }
    let v: i64 = h.await
    println(v)
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn await_on_non_handle_is_lx0286() {
        let src = "fn main() {\n    let x = 1\n    let v = x.await\n    println(v)\n}";
        let got = codes(src);
        assert!(got.contains(&"LX0286"), "{got:?}");
    }

    // ---- M4：spawn + task_group（§16.6 / §17.3）----

    #[test]
    fn e0410_spawn_outside_task_group() {
        let src = r#"
fn f(n: i64): i64 { n }
fn main() {
    let h = spawn f(1)
    let v = h.await
    println(v)
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0410"), "{got:?}");
    }

    #[test]
    fn e0411_bare_spawn_statement() {
        let src = r#"
fn f(n: i64): i64 { n }
fn main() {
    task_group {
        spawn f(1)
        println(0)
    }
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0411"), "{got:?}");
    }

    #[test]
    fn e0411_spawn_handle_discarded_to_wild() {
        let src = r#"
fn f(n: i64): i64 { n }
fn main() {
    task_group {
        let _ = spawn f(1)
        println(0)
    }
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0411"), "{got:?}");
    }

    #[test]
    fn e0502_spawn_capture_must_share() {
        // 借用字段不能随任务被 work stealing 搬移：E0502（带字段路径树）
        let src = r#"
struct Bad { r: &i32 }
fn main() {
    let x = 1
    let b = Bad { r: &x }
    task_group {
        let h = spawn b.r
        let v = h.await
        println(v)
    }
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0502"), "{got:?}");
        let diags = diags_of(src);
        let m = &diags.iter().find(|d| d.code == "E0502").unwrap().msg;
        assert!(m.contains("捕获值 `b`"), "{m}");
    }

    #[test]
    fn e0502_spawn_mut_capture_rejected() {
        let src = r#"
fn main() {
    let mut n = 0
    task_group {
        let h = spawn { n += 1 }
        h.await
    }
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0502"), "{got:?}");
    }

    #[test]
    fn e0504_spawn_result_must_share() {
        // 结果类型含借用（字段访问产出 `&i32`）→ 结果无法随句柄跨线程传递
        //（§17.3）；捕获 b 本身不 share 也会同时报 E0502
        let src = r#"
struct Bad { r: &i32 }
fn main() {
    let x = 1
    let b = Bad { r: &x }
    task_group {
        let h = spawn b.r
        let v = h.await
        println(v)
    }
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0504"), "{got:?}");
    }

    #[test]
    fn task_group_spawn_await_cancel_check_cancelled_ok() {
        let src = r#"
fn f(n: i64): i64 {
    if check_cancelled() { return 0 }
    n * 2
}
fn main() {
    task_group {
        let h = spawn f(21)
        let v: i64 = h.await
        let h2 = spawn f(1)
        h2.cancel()
        let v2: i64 = h2.await
        println(v + v2)
    }
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn task_handle_unknown_method_rejected() {
        let src = r#"
fn f(n: i64): i64 { n }
fn main() {
    task_group {
        let h = spawn f(1)
        h.frobnicate()
        h.await
    }
}
"#;
        let got = codes(src);
        assert!(got.contains(&"LX0287"), "{got:?}");
    }

    // ---- §17.5 blocking fn 与 spawn_blocking（M5）----------------------

    #[test]
    fn e0214_blocking_fn_call_in_drop() {
        let c = codes(
            "blocking fn read_all(fd: i64): i64 { fd }\n\
             struct R { v: i64 }\n\
             impl R {\n\
                 fn drop() { let _x = read_all(self.v) }\n\
             }\n\
             fn main() { let r = R { v: 1 }; println(r.v) }",
        );
        assert!(c.contains(&"E0214"), "实际：{c:?}");
    }

    #[test]
    fn e0214_blocking_method_call_in_drop() {
        let c = codes(
            "struct R { v: i64 }\n\
             impl R {\n\
                 blocking fn flush_remote(): i64 { self.v }\n\
                 fn drop() { let _x = self.flush_remote() }\n\
             }\n\
             fn main() { let r = R { v: 1 }; println(r.v) }",
        );
        assert!(c.contains(&"E0214"), "实际：{c:?}");
    }

    #[test]
    fn e0214_drop_cannot_be_marked_blocking() {
        let c = codes(
            "struct R { v: i64 }\n\
             impl R {\n\
                 blocking fn drop() { println(self.v) }\n\
             }\n\
             fn main() { let r = R { v: 1 }; println(r.v) }",
        );
        assert!(c.contains(&"E0214"), "实际：{c:?}");
    }

    #[test]
    fn e0214_blocking_fn_legal_in_sync_context() {
        // 同步上下文调用 blocking fn 合法（§17.5：同步本来就是阻塞语义）
        let c = codes(
            "blocking fn read_all(n: i64): i64 { n * 2 }\n\
             fn main() { println(read_all(21)) }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn e0210_spawn_blocking_in_drop() {
        let c = codes(
            "fn f(n: i64): i64 { n }\n\
             struct R { v: i64 }\n\
             impl R {\n\
                 fn drop() { let _h = spawn_blocking f(self.v) }\n\
             }\n\
             fn main() { let r = R { v: 1 }; println(r.v) }",
        );
        assert!(c.contains(&"E0210"), "实际：{c:?}");
    }

    #[test]
    fn w0110_suspected_blocking_call_in_drop() {
        let c = codes(
            "struct R { v: i64 }\n\
             impl R {\n\
                 fn drop() { sleep_ms(self.v) }\n\
             }\n\
             fn main() { let r = R { v: 1 }; println(r.v) }",
        );
        assert!(c.contains(&"W0110"), "实际：{c:?}");
    }

    #[test]
    fn lx0302_async_blocking_conflict() {
        let c = codes("async blocking fn f(): i64 { 1 }\nfn main() { }");
        assert!(c.contains(&"LX0302"), "实际：{c:?}");
    }

    #[test]
    fn e0502_spawn_blocking_capture_must_share() {
        // 借用不能随任务被搬移到阻塞池线程：E0502
        let src = r#"
struct Bad { r: &i32 }
fn f(b: Bad): i32 { *b.r }
fn main() {
    let x = 1
    let b = Bad { r: &x }
    let h = spawn_blocking f(b)
    let v = h.await
    println(v)
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0502"), "{got:?}");
    }

    #[test]
    fn e0504_spawn_blocking_result_must_share() {
        // 结果类型含借用 → 结果无法随句柄跨线程传递（§17.5）
        let c = codes(
            "fn f(x: i64): &i64 { &x }\n\
             fn main() {\n\
                 let x = 1\n\
                 let h = spawn_blocking f(x)\n\
                 let v = h.await\n\
                 println(v)\n\
             }",
        );
        assert!(c.contains(&"E0504"), "实际：{c:?}");
    }

    #[test]
    fn spawn_blocking_outside_group_is_legal() {
        // spawn_blocking 不要求在 task_group 块内（§17.5）；组内出现则计入 drain
        let src = r#"
fn f(n: i64): i64 { n * 2 }
fn main() {
    let h = spawn_blocking f(21)
    let v: i64 = h.await
    println(v)
    task_group {
        let h2 = spawn_blocking f(1)
        let v2: i64 = h2.await
        println(v2)
    }
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn test_attr_rejects_params_return_and_main() {
        let c = codes("#[test]\nfn t(x: i32) {\n    assert(x > 0)\n}");
        assert!(c.contains(&"LX0283"), "{c:?}");
        let c = codes("#[test]\nfn t(): i32 {\n    1\n}");
        assert!(c.contains(&"LX0284"), "{c:?}");
        let c = codes("#[test]\nfn main() {}");
        assert!(c.contains(&"LX0285"), "{c:?}");
    }

    #[test]
    fn mod_name_semi_is_rejected_with_lx0274() {
        let mut diags = Vec::new();
        let toks = lex("mod geom;\nfn main() {}\n", &mut diags);
        let _prog = parse_program(&toks, &mut diags);
        assert!(
            diags.iter().any(|d| d.code == "LX0274"),
            "{:?}",
            diags.iter().map(|d| d.code).collect::<Vec<_>>()
        );
    }

    #[test]
    fn at_path_and_self_super_paths_are_accepted() {
        let c = codes(
            "mod m {\n  pub fn f(): i32 { 1 }\n}\nfn main() {\n  let a = @m::f()\n  let b = self::m::f()\n  println(a + b)\n}",
        );
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn dep_package_at_sign_points_to_its_own_root() {
        // 依赖展开后长这样：根模块内容在 `mod json { … }` 里，`json::util` 是它的子模块。
        // 依赖内部的 `@util::twice` 必须落到 `json::util::twice`，而不是入口包的 `util`。
        let src = "mod json {\n  pub fn parse(): i32 { @util::twice() }\n  mod util {\n    pub fn twice(): i32 { 2 }\n  }\n}\nuse json::parse;\nfn main() { println(parse()) }";
        assert!(
            codes_with_deps(src, &["json"]).is_empty(),
            "{:?}",
            codes_with_deps(src, &["json"])
        );
    }

    #[test]
    fn dep_inner_at_does_not_escape_into_entry_package() {
        // 入口包根有 `util`，但依赖里的 `@util` 只看它自己的根
        let src = "mod util {\n  pub fn twice(): i32 { 2 }\n}\nmod json {\n  pub fn parse(): i32 { @util::twice() }\n}\nuse json::parse;\nfn main() { println(parse()) }";
        let c = codes_with_deps(src, &["json"]);
        assert!(c.contains(&"LX0206"), "{c:?}");
    }

    #[test]
    fn dep_bare_name_does_not_reach_entry_package() {
        let src = "fn helper(): i32 { 1 }\nmod json {\n  pub fn bad(): i32 { helper() }\n}\nuse json::bad;\nfn main() { println(bad()) }";
        let c = codes_with_deps(src, &["json"]);
        assert!(c.contains(&"LX0206"), "{c:?}");
    }

    #[test]
    fn dep_public_items_are_visible_entry_private_not() {
        // 依赖的 pub 项可以给入口包用；依赖反过来看不到入口包的私有项（上面那条）
        let src =
            "mod json {\n  pub fn parse(): i32 { 1 }\n}\nfn main() { println(json::parse()) }";
        assert!(codes_with_deps(src, &["json"]).is_empty());
    }

    #[test]
    fn private_item_is_not_visible_from_other_module() {
        let c = codes("mod m {\n  fn f(): i32 { 1 }\n}\nfn main() { println(@m::f()) }");
        assert!(c.contains(&"LX0277"), "{c:?}");
    }

    #[test]
    fn private_item_is_visible_in_own_module_and_children() {
        let c = codes(
            "mod m {\n  fn f(): i32 { 1 }\n  mod n {\n    pub fn g(): i32 { super::f() }\n  }\n  pub fn h(): i32 { f() + self::n::g() }\n}\nfn main() { println(@m::h()) }",
        );
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn private_item_from_parent_into_child_module_is_rejected() {
        let c = codes(
            "mod m {\n  mod n {\n    fn g(): i32 { 1 }\n  }\n  pub fn h(): i32 { self::n::g() }\n}\nfn main() { println(@m::h()) }",
        );
        assert!(c.contains(&"LX0277"), "{c:?}");
    }

    #[test]
    fn pub_struct_and_enum_are_usable_across_modules() {
        let c = codes(
            "mod m {\n  pub struct P { x: i32 }\n  pub enum C { Red, Blue }\n}\nfn main() {\n  let p: @m::P = @m::P { x: 1 }\n  let c: @m::C = @m::C::Red\n  match c { @m::C::Red => println(p.x), _ => println(0) }\n}",
        );
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn private_struct_is_not_visible_across_modules() {
        let c = codes(
            "mod m {\n  struct P { x: i32 }\n}\nfn main() { let p: @m::P = @m::P { x: 1 }\n println(p.x) }",
        );
        assert!(c.contains(&"LX0277"), "{c:?}");
    }

    #[test]
    fn module_paths_resolve_by_absolute_and_relative_form() {
        let c = codes(
            "mod a {\n  pub fn f(): i32 { 1 }\n  pub fn g(): i32 { self::f() + super::h() }\n}\nfn h(): i32 { 2 }\nfn main() { println(@a::f() + @a::g()) }",
        );
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn bare_name_is_not_visible_across_modules_without_use() {
        let c = codes("mod a {\n  pub fn f(): i32 { 1 }\n}\nfn main() { println(f()) }");
        assert!(c.contains(&"LX0206"), "{c:?}");
    }

    #[test]
    fn use_binds_module_item_into_scope() {
        let c =
            codes("mod a {\n  pub fn f(): i32 { 1 }\n}\nuse @a::f;\nfn main() { println(f()) }");
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn qualified_module_types_and_struct_literals_resolve() {
        let c = codes(
            "mod m {\n  pub struct P { x: i32 }\n}\nfn main() {\n  let p: @m::P = @m::P { x: 1 }\n  println(p.x)\n}",
        );
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn same_leaf_name_in_two_modules_is_allowed() {
        // C13.3 起跨模块同名合法：符号表按全路径分键，C 侧靠 mangle 区分
        let c = codes(
            "mod a {\n  pub fn f(): i32 { 1 }\n}\nmod b {\n  pub fn f(): i32 { 2 }\n}\nfn main() { println(@a::f() + @b::f()) }",
        );
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn test_attr_accepts_plain_unit_fn() {
        let c = codes("#[test]\nfn ok() {\n    assert(1 + 1 == 2)\n}");
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn struct_pattern_wrong_type_reports_lx0241() {
        let c = codes(
            "struct A { x: i32 }\n\
             struct B { x: i32 }\n\
             fn f(a: A): i32 {\n\
                 match a {\n\
                     B { x } => { x },\n\
                     _ => 0,\n\
                 }\n\
             }",
        );
        // 类型不符时模式整体失效，分支体里的 `x` 连带报未定义
        assert_eq!(c, vec!["LX0241", "LX0206"]);
    }

    #[test]
    fn loop_expr_with_break_value_is_accepted() {
        // 正值用例：`loop` 作表达式 + 带值 break，且类型从 break 推断
        let c = codes(
            "fn main() {\n\
                 let mut n = 0\n\
                 let x = loop {\n\
                     n += 1\n\
                     if n == 3 { break n * 2 }\n\
                 }\n\
                 println(x)\n\
             }",
        );
        assert_eq!(c, Vec::<&str>::new());
    }

    #[test]
    fn break_value_in_statement_loop_is_rejected() {
        // 语句式 loop（无值）里的带值 break → LX0240
        let c = codes("fn main() { loop { break 5 } }");
        assert!(c.contains(&"LX0240"), "实际：{c:?}");
    }

    #[test]
    fn break_value_in_while_is_rejected() {
        let c = codes(
            "fn main() {\n\
                 let mut i = 0\n\
                 while i < 3 {\n\
                     i += 1\n\
                     break i\n\
                 }\n\
             }",
        );
        assert!(c.contains(&"LX0240"), "while 带值 break：{c:?}");
    }

    #[test]
    fn multiple_break_values_type_mismatch_is_rejected() {
        let c = codes(
            "fn main() {\n\
                 let x = loop {\n\
                     if true { break 1 }\n\
                     break \"s\"\n\
                 }\n\
                 println(x)\n\
             }",
        );
        assert!(c.contains(&"LX0211"), "多个 break 值类型不一致：{c:?}");
    }

    #[test]
    fn closure_body_cannot_break_outer_loop() {
        // 闭包块体里的 break 不得泄漏到外层 loop
        let c = codes(
            "fn main() {\n\
                 let x = loop {\n\
                     let f = (): i32 => { break 1 }\n\
                     f()\n\
                     break 2\n\
                 }\n\
                 println(x)\n\
             }",
        );
        assert!(c.contains(&"LX0240"), "闭包内 break 越界：{c:?}");
    }

    #[test]
    fn struct_pattern_missing_field_without_rest_reports_lx0241() {
        let c = codes(
            "struct P { x: i32, y: i32 }\n\
             fn f(p: P): i32 {\n\
                 match p {\n\
                     P { x } => { x },\n\
                     _ => 0,\n\
                 }\n\
             }",
        );
        assert_eq!(c, vec!["LX0241"]);
    }

    #[test]
    fn struct_pattern_unknown_field_reports_lx0208() {
        let c = codes(
            "struct P { x: i32 }\n\
             fn f(p: P): i32 {\n\
                 match p {\n\
                     P { z, .. } => 0,\n\
                     _ => 1,\n\
                 }\n\
             }",
        );
        assert_eq!(c, vec!["LX0208"]);
    }

    #[test]
    fn enum_named_variant_pattern_valid_and_unknown_field() {
        let ok = codes(
            "enum C { Rgb { r: i32, g: i32, b: i32 }, Named(str) }\n\
             fn f(c: C): i32 {\n\
                 match c {\n\
                     C::Rgb { r, g: 0, .. } => { r },\n\
                     C::Named(s) => 0 - 1,\n\
                     _ => 0,\n\
                 }\n\
             }",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
        let bad = codes(
            "enum C { Rgb { r: i32 } }\n\
             fn f(c: C): i32 {\n\
                 match c {\n\
                     C::Rgb { z, .. } => 0,\n\
                     _ => 1,\n\
                 }\n\
             }",
        );
        assert_eq!(bad, vec!["LX0208"]);
    }

    #[test]
    fn tuple_pattern_arity_checked() {
        let c = codes(
            "fn f(t: (i32, i32)): i32 {\n\
                 match t {\n\
                     (a, b, _) => 0,\n\
                     _ => 1,\n\
                 }\n\
             }",
        );
        assert_eq!(c, vec!["LX0241"]);
    }

    #[test]
    fn match_on_tuple_ok_but_enum_exhaustive_still_required() {
        // 元组被匹配值不要求穷尽；枚举仍要（LX0237）
        let ok = codes("fn f(t: (i32, i32)): i32 {\n match t {\n (0, 0) => 1,\n _ => 2,\n }\n }");
        assert!(ok.is_empty(), "实际：{ok:?}");
    }

    #[test]
    fn match_missing_variant_reports_lx0237() {
        let c = codes(
            "enum Shape { Circle(f64), Square(f64) }\n\
             fn area(s: Shape): f64 {\n\
                 match s {\n\
                     Shape::Circle(r) => { r },\n\
                 }\n\
             }",
        );
        assert_eq!(c, vec!["LX0237"]);
    }

    #[test]
    fn match_with_wildcard_is_exhaustive() {
        let c = codes(
            "enum Shape { Circle(f64), Square(f64) }\n\
             fn area(s: Shape): f64 {\n\
                 match s {\n\
                     Shape::Circle(r) => { r },\n\
                     _ => { 0.0 },\n\
                 }\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn match_option_needs_none_arm() {
        let c = codes(
            "fn f(o: i32?): i32 {\n\
                 match o {\n\
                     Some(x) => { x },\n\
                 }\n\
             }",
        );
        assert_eq!(c, vec!["LX0237"]);
    }

    #[test]
    fn or_pattern_covers_variants_for_exhaustiveness() {
        // 或模式的顶层覆盖 = 各分支覆盖并集，穷尽性应通过
        let c = codes(
            "enum E { A, B, C }\n\
             fn f(e: E): i32 {\n\
                 match e {\n\
                     E::A | E::B => { 1 },\n\
                     E::C => { 2 },\n\
                 }\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn struct_variant_pattern_counts_for_exhaustiveness() {
        // 具名字段变体模式（`Rect { w, h }` / `Rect { .. }`）要算进覆盖，否则误报 LX0237
        let c = codes(
            "enum Shape { Circle(f64), Rect { w: f64, h: f64 } }\n\
             fn f(s: Shape): f64 {\n\
                 match s {\n\
                     Shape::Circle(r) => { r },\n\
                     Shape::Rect { w: w, h: h } => { w * h },\n\
                 }\n\
             }\n\
             fn g(s: Shape): str {\n\
                 match s {\n\
                     Shape::Circle(_) => { \"c\" },\n\
                     Shape::Rect { .. } => { \"r\" },\n\
                 }\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn or_pattern_unknown_variant_is_reported() {
        // 每个分支都要查（旧实现只查第一个，会漏掉后分支的错名）
        let c = codes(
            "enum E { A, B, C }\n\
             fn f(e: E): i32 {\n\
                 match e {\n\
                     E::A | E::Zz => { 1 },\n\
                     _ => { 2 },\n\
                 }\n\
             }",
        );
        assert_eq!(c, vec!["LX0209"]);
    }

    #[test]
    fn or_pattern_literal_type_is_checked() {
        // 字面量分支类型也要核对
        let c = codes(
            "fn f(n: i32): i32 {\n\
                 match n {\n\
                     1 | 2 => { 9 },\n\
                     _ => { 0 },\n\
                 }\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn struct_literal_inside_parens_in_condition_is_ok() {
        // 条件位置禁止裸结构体字面量，但括号把 `{` 隔开了，括号内应当允许（与 Rust 一致）
        let c = codes(
            "struct P { x: i32 }\n\
             fn main() {\n\
                 let p = P { x: 1 }\n\
                 if (P { x: 2 }).x > 0 {\n\
                     println(p.x)\n\
                 }\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn struct_literal_inside_call_args_in_condition_is_ok() {
        // 调用参数由 `(` `,` 分隔，不再和语句块混淆
        let c = codes(
            "struct P { x: i32 }\n\
             fn f(p: P): i32 { p.x }\n\
             fn main() {\n\
                 if f(P { x: 1 }) > 0 {\n\
                     println(\"yes\")\n\
                 }\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    // ---- 析构（规范 v1.1 §2、§3、§7）----------------------------------

    #[test]
    fn struct_body_drop_is_a_lifecycle_method() {
        // 规范 §2.1 的写法：drop 写在类型体内、无参、体内用 self
        let c = codes(
            "struct File { fd: i32\n\
             \n\
                 fn drop() {\n\
                     println(self.fd)\n\
                 }\n\
             }\n\
             fn main() {\n\
                 let f = File { fd: 3 }\n\
                 println(f.fd)\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn duplicate_drop_reports_e0202() {
        let c = codes(
            "struct R { v: i32 }\n\
             impl R {\n\
                 fn drop() { println(self.v) }\n\
                 fn drop() { println(1) }\n\
             }\n\
             fn main() { let r = R { v: 1 }; println(r.v) }",
        );
        assert_eq!(c, vec!["E0202"], "重复 drop 只报一次 E0202");
    }

    #[test]
    fn async_drop_reports_e0201() {
        let c = codes(
            "struct A { v: i32 }\n\
             impl A { async fn drop() { println(self.v) } }\n\
             fn main() { let a = A { v: 1 }; println(a.v) }",
        );
        assert!(c.contains(&"E0201"), "实际：{c:?}");
    }

    #[test]
    fn drop_with_params_or_return_reports_e0203() {
        let c = codes(
            "struct A { v: i32 }\n\
             impl A { fn drop(x: i32): i32 { x } }\n\
             fn main() { let a = A { v: 1 }; println(a.v) }",
        );
        assert_eq!(c, vec!["E0203"], "实际：{c:?}");
    }

    #[test]
    fn drop_calling_own_close_reports_e0211() {
        let c = codes(
            "struct A { v: i32 }\n\
             impl A {\n\
                 fn close(&mut self): i32 { self.v }\n\
                 fn drop() { self.close() }\n\
             }\n\
             fn main() { let a = A { v: 1 }; println(a.v) }",
        );
        assert!(c.contains(&"E0211"), "实际：{c:?}");
    }

    #[test]
    fn drop_calling_field_drop_reports_e0212() {
        let c = codes(
            "struct Inner { v: i32 }\n\
             impl Inner { fn drop() { println(self.v) } }\n\
             struct Outer { inner: Inner }\n\
             impl Outer { fn drop() { self.inner.drop() } }\n\
             fn main() { let o = Outer { inner: Inner { v: 1 } }; println(o.inner.v) }",
        );
        assert!(c.contains(&"E0212"), "实际：{c:?}");
    }

    #[test]
    fn drop_with_try_or_return_value_reports_e0213() {
        let c = codes(
            "struct A { v: i32 }\n\
             impl A {\n\
                 fn helper(&mut self): i32 { self.v }\n\
                 fn drop() { let x = self.helper()? }\n\
             }\n\
             fn main() { let a = A { v: 1 }; println(a.v) }",
        );
        assert!(c.contains(&"E0213"), "实际：{c:?}");

        let c = codes(
            "struct B { v: i32 }\n\
             impl B { fn drop() { return 1 } }\n\
             fn main() { let b = B { v: 1 }; println(b.v) }",
        );
        assert!(c.contains(&"E0213"), "实际：{c:?}");
    }

    #[test]
    fn drop_moving_by_dynamic_index_reports_e0304() {
        let c = codes(
            "struct V { items: [i32; 3] }\n\
             impl V { fn drop() { let x = self.items[0]; println(x) } }\n\
             fn main() { let v = V { items: [1, 2, 3] }; println(v.items[0]) }",
        );
        assert!(c.contains(&"E0304"), "实际：{c:?}");
    }

    #[test]
    fn drop_may_move_field_to_local() {
        // §4.8 / §7.1：字段 move 成局部量是合法通道
        let c = codes(
            "struct Inner { v: i32 }\n\
             impl Inner { fn drop() { println(self.v) } }\n\
             struct Outer { inner: Inner }\n\
             impl Outer { fn drop() { let i = self.inner; println(i.v) } }\n\
             fn main() { let o = Outer { inner: Inner { v: 1 } }; println(o.inner.v) }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn move_then_use_is_error() {
        let c = codes(
            "struct S { a: i32 }\n\
             fn main() {\n\
                 let s = S { a: 1 }\n\
                 let t = s\n\
                 let u = s\n\
             }",
        );
        assert!(c.contains(&"LX0201"), "实际：{c:?}");
    }

    #[test]
    fn copy_struct_can_be_reused() {
        let c = codes(
            "copy struct P { x: i32 }\n\
             fn main() {\n\
                 let p = P { x: 1 }\n\
                 let q = p\n\
                 let r = p\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn assigning_immutable_is_error() {
        let c = codes("fn main() {\n let x = 1\n x = 2\n }");
        assert!(c.contains(&"LX0204"), "实际：{c:?}");
    }

    #[test]
    fn mutable_borrow_needs_mut() {
        let c = codes("fn main() {\n let y = 1\n let r = &mut y\n }");
        assert!(c.contains(&"LX0204"), "实际：{c:?}");
    }

    /// DESIGN §19.3 的决议是"只提供自动 GC"，运行时的 `lx_gc_collect` 只是内部
    /// 函数，不能变成 lx 源码里能点到的名字
    #[test]
    fn no_manual_gc_entry_in_language() {
        for name in ["lx_gc_collect", "gc_collect", "lx_gc_report"] {
            let c = codes(&format!("fn main() {{ {name}() }}"));
            assert!(
                c.contains(&"LX0206"),
                "`{name}` 不该是语言层可见的名字：{c:?}"
            );
        }
    }

    #[test]
    fn unknown_name_is_error() {
        let c = codes("fn main() {\n let x = nope\n }");
        assert!(c.contains(&"LX0206"), "实际：{c:?}");
    }

    #[test]
    fn type_mismatch_in_let() {
        let c = codes("fn main() {\n let x: i32 = 1.0\n }");
        assert!(c.contains(&"LX0211"), "实际：{c:?}");
    }

    /// unit 值：`()` 写的类型（空元组）与推断出的 Ty::Unit 是同一类型——
    /// 「期望 ()，实际 ()」的自相矛盾诊断不再出现；能绑（let/返回/标注）能跑
    #[test]
    fn unit_bind_and_return_ok() {
        let c = codes(
            "fn f(): () { }\n\
             fn main() {\n\
                 let u = f()\n\
                 let v: () = u\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    /// unit 作实参：明确报「能绑不能传」，不再生成 void C 或自相矛盾文案
    #[test]
    fn unit_as_argument_is_rejected() {
        let c = codes(
            "fn f(): () { }\n\
             fn g(x: ()) { }\n\
             fn main() {\n\
                 let u = f()\n\
                 g(u)\n\
             }",
        );
        assert!(c.contains(&"LX0211"), "实际：{c:?}");
    }

    /// unit 作结构体字段：声明期就拦（C 表达不了 void 字段）
    #[test]
    fn unit_struct_field_is_rejected() {
        let c = codes(
            "struct S { u: () }\n\
             fn main() { }",
        );
        assert!(c.contains(&"LX0211"), "实际：{c:?}");
    }

    #[test]
    fn mut_closure_is_unique_handle() {
        let c = codes(
            "fn main() {\n\
                 let mut c = 0\n\
                 let f = () => { c += 1 }\n\
                 let g = f\n\
                 let h = f\n\
             }",
        );
        assert!(c.contains(&"LX0201"), "可变闭包应不可复制，实际：{c:?}");
    }

    #[test]
    fn immutable_closure_is_copy() {
        let c = codes(
            "fn main() {\n\
                 let c = 1\n\
                 let f = () => c + 1\n\
                 let g = f\n\
                 let h = f\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn fn_returns_value() {
        let c =
            codes("fn add(a: i32, b: i32): i32 {\n a + b\n }\nfn main() {\n print(add(1, 2))\n }");
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn print_requires_display() {
        // 结构体没实现 Display 不能 print；实现了就行
        let bad = codes(
            "struct P { x: i32 }\n\
             fn main() {\n\
                 let p = P { x: 1 }\n\
                 print(p)\n\
             }",
        );
        assert!(bad.contains(&"LX0247"), "实际：{bad:?}");
        let ok = codes(
            "struct P { x: i32 }\n\
             impl Display for P {\n\
                 fn to_string(self): str { \"p\" }\n\
             }\n\
             fn main() {\n\
                 let p = P { x: 1 }\n\
                 print(p)\n\
             }",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
    }

    #[test]
    fn generic_bound_is_checked_at_call() {
        // `T: Display` 在调用点检查：i32 满足，自定义结构体不满足
        let prog = "fn show<T: Display>(v: T) { print(v) }\n\
                    fn main() {\n\
                        show(1)\n\
                    }";
        assert!(codes(prog).is_empty());
        let bad = codes(
            "struct P { x: i32 }\n\
             fn show<T: Display>(v: T) { print(v) }\n\
             fn main() {\n\
                 let p = P { x: 1 }\n\
                 show(p)\n\
             }",
        );
        assert!(bad.contains(&"LX0249"), "实际：{bad:?}");
    }

    #[test]
    fn mut_ref_cannot_be_named_inside_a_container() {
        // `&mut` 只在形参和 `let` 别名里有效：`Vec`/`Map`/`Option`/元组/数组的
        // 元素槽位活得比被借用者久，装进去就是悬垂。
        for prog in [
            "fn main() {\n    let v: Vec<&mut i32> = Vec::new()\n    println(0)\n}",
            "fn main() {\n    let m: Map<str, &mut i32> = Map::new()\n    println(0)\n}",
            "fn main() {\n    let mut n = 1\n    let t: (i32, &mut i32) = (1, &mut n)\n    println(1)\n}",
            "fn main() {\n    let mut n = 1\n    let a: [&mut i32; 1] = [&mut n]\n    println(1)\n}",
        ] {
            let got = codes(prog);
            assert!(got.contains(&"LX0303"), "{prog}\n实际：{got:?}");
        }
        // 形参里的顶层 `&mut` 与 `let` 别名不受影响
        let ok = codes(
            "fn bump(v: &mut i32) {\n    *v = *v + 1\n}\n\
             fn main() {\n    let mut n = 1\n    bump(&mut n)\n    let r = &mut n\n    *r = 3\n    println(n)\n}",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
    }

    #[test]
    fn nested_mut_ref_diagnostic_is_emitted_once() {
        let diags = diags_of(
            "struct S { x: i32 }\nimpl S {\n    fn get_mut(&mut self): (&mut i32)? {\n        return Some(&mut self.x)\n    }\n}\nfn main() { println(0) }",
        );
        let n = diags.iter().filter(|d| d.code == "LX0303").count();
        assert_eq!(n, 1, "同一处 LX0303 只应报一次：{diags:?}");
    }

    #[test]
    fn mut_ref_is_allowed_in_fn_type_parameter_position() {
        let ok = codes(
            "fn each(cb: fn(&mut i32)) {\n    let mut n = 1\n    cb(&mut n)\n}\n\
             fn visit(mut cb: fn mut(&mut i32)) {\n    let mut n = 2\n    cb(&mut n)\n}\n\
             fn main() {\n    each((p: &mut i32) => { *p = 3 })\n    visit((p: &mut i32) => { *p = 4 })\n}",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
        // 函数类型的返回位置仍不能返回 `&mut`；形参内部嵌套的容器/元组也不放宽
        for prog in [
            "fn h(cb: fn(): &mut i32) {}\nfn main() { println(0) }",
            "fn h(cb: fn(&mut Vec<&mut i32>)) {}\nfn main() { println(0) }",
            "fn h(cb: fn((&mut i32, i32))) {}\nfn main() { println(0) }",
        ] {
            let got = codes(prog);
            assert!(got.contains(&"LX0303"), "{prog}\n实际：{got:?}");
        }
    }

    #[test]
    fn mut_ref_cannot_be_a_struct_field_or_variant_payload() {
        let got = codes("struct H { r: &mut i32 }\nfn main() { println(0) }");
        assert!(got.contains(&"LX0303"), "实际：{got:?}");
        let got = codes("enum E { V(&mut i32) }\nfn main() { println(0) }");
        assert!(got.contains(&"LX0303"), "实际：{got:?}");
    }

    #[test]
    fn closure_cannot_capture_a_mut_ref() {
        // 捕获环境是堆对象：`let r = &mut n` 之后把闭包存进容器，再调用就是
        // 往已退栈的位置写。
        let got = codes(
            "fn main() {\n    let mut fs: Vec<fn(): i32> = Vec::new()\n    {\n\
                 let mut n = 7\n        let r = &mut n\n        fs.push(() => *r)\n    }\n\
                 println(fs.len())\n}",
        );
        assert!(got.contains(&"LX0303"), "实际：{got:?}");
    }

    #[test]
    fn early_return_in_a_branch_does_not_leak_the_move() {
        // 泛型 impl 里「越界就早退」是常规写法：`return` 那条路径到不了后面的语句，
        // 它移走的值不该在汇合点算「已移出」（旧行为在这里报 LX0201，编不过）
        let ok = codes(
            "impl<T> Vec<T> {\n    fn cut(&mut self, begin: usize, end: usize): Vec<T> {\n\
                 let mut out: Vec<T> = Vec::new()\n\
                 if begin >= end {\n            return out\n        }\n\
                 let mut k = end - begin\n\
                 while k > 0 {\n\
                     match self.pop() {\n\
                         Some(x) => out.push(x),\n                         None => {}\n\
                     }\n                    k = k - 1\n                }\n\
                 return out\n    }\n}\nfn main() { println(0) }",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
    }

    #[test]
    fn a_move_in_a_branch_that_falls_through_still_reports() {
        // 会落回的分支移走了值 → 汇合点之后再使用仍是 LX0201（与 Rust 同口径，
        // 分支合并只丢掉「发散分支」的记账，不是无条件放宽）
        let got = codes(
            "fn main() {\n    let v: Vec<i32> = Vec::new()\n    let c = true\n\
                 if c {\n        let g = v\n    }\n    println(v.len())\n}",
        );
        assert!(got.contains(&"LX0201"), "实际：{got:?}");
        // `else` 那条路径落回且 v 已移出，同样要报
        let got = codes(
            "fn main() {\n    let v: Vec<i32> = Vec::new()\n    let c = true\n\
                 if c {\n        return\n    } else {\n        let g = v\n    }\n\
                 println(v.len())\n}",
        );
        assert!(got.contains(&"LX0201"), "实际：{got:?}");
    }

    #[test]
    fn match_arms_merge_moves_per_branch() {
        // `match` 的一条臂早退、另一条臂移走值：汇合点后仍要报
        let got = codes(
            "fn main() {\n    let v: Vec<i32> = Vec::new()\n    let k = 0\n\
                 match k {\n        0 => {\n            return\n        },\n\
                 _ => {\n            let g = v\n        },\n    }\n    println(v.len())\n}",
        );
        assert!(got.contains(&"LX0201"), "实际：{got:?}");
        // 全臂都早退 → 后面够不着，不报
        let ok = codes(
            "fn main() {\n    let v: Vec<i32> = Vec::new()\n    let k = 0\n\
                 match k {\n        0 => {\n            let g = v\n            return\n        },\n\
                 _ => {\n            return\n        },\n    }\n    println(0)\n}",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
    }

    #[test]
    fn a_return_inside_a_loop_body_does_not_leak_the_move() {
        // 循环体里所有路径都 `return` → 循环之后够不着，体里的移动不该漏到循环外
        let ok = codes(
            "fn f(flag: bool) {\n    let v: Vec<i32> = Vec::new()\n                 while flag {\n        let g = v\n        return\n    }\n                 println(v.len())\n}\nfn main() { f(false) }",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
        // `for` 同口径
        let ok = codes(
            "fn f(n: i32) {\n    let mut v: Vec<i32> = Vec::new()\n                 for i in 0..n {\n        if i > 3 {\n            let g = v\n            return\n        }\n                 v.push(i)\n    }\n    println(v.len())\n}\nfn main() { f(1) }",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
        // 体可能落回（`continue` 不算退出函数）：移动仍要报
        let got = codes(
            "fn f(c: bool) {\n    let v: Vec<i32> = Vec::new()\n                 while c {\n        let g = v\n        continue\n    }\n                 println(v.len())\n}\nfn main() { f(false) }",
        );
        assert!(got.contains(&"LX0201"), "实际：{got:?}");
    }

    #[test]
    fn a_break_that_carries_a_move_still_reports_after_the_loop() {
        // `break` 走的是循环外这条边：`if` 分支里的移动在循环之后仍可见
        let got = codes(
            "fn f(c: bool) {\n    let v: Vec<i32> = Vec::new()\n                 while c {\n        if c {\n            let g = v\n            break\n        }\n    }\n                 println(v.len())\n}\nfn main() { f(false) }",
        );
        assert!(got.contains(&"LX0201"), "实际：{got:?}");
        // body 只 `continue`、没有移动 → 不报
        let ok = codes(
            "fn f(c: bool) {\n    let v: Vec<i32> = Vec::new()\n                 while c {\n        continue\n    }\n    println(v.len())\n}\nfn main() { f(false) }",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
    }

    #[test]
    fn map_values_mut_is_an_exclusive_borrow_over_the_loop() {
        // 迭代器持有槽位地址：循环体内插表会重排桶数组 → LX0217
        let bad = codes(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n    m.insert(\"a\", 1)\n\
                 for v in m.values_mut() {\n        *v = *v + 1\n        m.insert(\"b\", 2)\n    }\n}",
        );
        assert!(bad.contains(&"LX0217"), "实际：{bad:?}");
        // 循环外改表、再开一轮迭代是合法的（借用止于循环体）
        let ok = codes(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n    m.insert(\"a\", 1)\n\
                 for v in m.values_mut() {\n        *v = *v + 1\n    }\n    m.insert(\"b\", 2)\n\
                 for v in m.values_mut() {\n        *v = *v * 2\n    }\n}",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
        // 非 `let mut` 的表不能取可变迭代器
        let ro = codes(
            "fn main() {\n    let m: Map<str, i32> = Map::new()\n\
                 for v in m.values_mut() {\n        *v = 1\n    }\n}",
        );
        assert!(ro.contains(&"LX0204"), "实际：{ro:?}");
    }

    #[test]
    fn map_get_or_insert_returns_a_slot_that_blocks_table_edits_until_last_use() {
        // 槽位地址活着的时候插表会重排 → LX0217
        let bad = codes(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n\
                 let r = m.get_or_insert(\"a\", 0)\n    m.insert(\"b\", 1)\n    *r = 5\n    println(m.len() as i64)\n}",
        );
        assert!(bad.contains(&"LX0217"), "实际：{bad:?}");
        // 最后一次使用（`*r = …`）之后改表没问题
        let ok = codes(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n\
                 let r = m.get_or_insert(\"a\", 0)\n    *r = *r + 5\n    m.insert(\"b\", 3)\n    println(m.len() as i64)\n}",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
        // 「查不到就插」要写表：非 `let mut` 的表拒绝
        let ro = codes(
            "fn main() {\n    let m: Map<str, i32> = Map::new()\n    let r = m.get_or_insert(\"a\", 0)\n    println(*r)\n}",
        );
        assert!(ro.contains(&"LX0204"), "实际：{ro:?}");
    }

    #[test]
    fn closure_argument_cannot_write_the_container_it_is_iterating() {
        // 迭代器手里攥着 `&data[i]`，闭包里 `push` 可能扩容 → LX0217
        let vec_bad = codes(
            "fn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n\
                 v.iter_mut().for_each((x: &mut i32) => { v.push(7); *x = 9 })\n}",
        );
        assert!(vec_bad.contains(&"LX0217"), "实际：{vec_bad:?}");
        // 惰性链构造点同样挡住（消费端才执行，但捕获已经把容器写进去了）
        let lazy_bad = codes(
            "fn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n\
                 v.iter_mut().map((x) => { v.push(9); *x + 1 }).count()\n}",
        );
        assert!(lazy_bad.contains(&"LX0217"), "实际：{lazy_bad:?}");
        // Map 的可变迭代同理
        let map_bad = codes(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n    m.insert(\"a\", 1)\n\
                 m.values_mut().for_each((v: &mut i32) => { m.insert(\"b\", 2); *v = 5 })\n}",
        );
        assert!(map_bad.contains(&"LX0217"), "实际：{map_bad:?}");
        // 只改元素、改别的局部量、循环后再改容器：都合法
        let ok = codes(
            "fn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    v.push(2)\n\
                 let mut total = 0\n    v.iter_mut().for_each((x) => { total = total + *x; *x = *x * 2 })\n\
                 println(total)\n    v.push(3)\n    println(v.len() as i64)\n}",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
    }

    #[test]
    fn map_upsert_closures_are_checked() {
        // 命中就地改 / 未命中不插表都是合法用法
        let ok = codes(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n    m.insert(\"a\", 1)\n\
                 let b = m.and_modify(\"a\", (x: &mut i32) => { *x = *x + 1 })\n    println(b)\n\
                 let r = m.get_or_insert_with(\"b\", () => 2)\n    println(*r)\n}",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
        // 闭包里改这张表：调用期间槽位地址还活着，会悬垂
        let w = codes(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n    m.insert(\"a\", 1)\n\
                 let b = m.and_modify(\"a\", (x: &mut i32) => { m.insert(\"b\", 2); *x = 3 })\n\
                 println(b)\n}",
        );
        assert!(w.contains(&"LX0217"), "实际：{w:?}");
        // 闭包里只读这张表也不允许（独占借用期间）
        let r = codes(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n    m.insert(\"a\", 1)\n\
                 let b = m.and_modify(\"a\", (x: &mut i32) => { println(m.len() as i64); *x = 3 })\n\
                 println(b)\n}",
        );
        assert!(r.contains(&"LX0216"), "实际：{r:?}");
        // 非 `let mut` 的表两个方法都要拒绝
        let ro = codes(
            "fn main() {\n    let m: Map<str, i32> = Map::new()\n\
                 let r = m.get_or_insert_with(\"a\", () => 2)\n    println(*r)\n}",
        );
        assert!(ro.contains(&"LX0204"), "实际：{ro:?}");
        // 闭包形状要匹配：`get_or_insert_with` 不吃带参数的闭包
        let shape = codes(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n\
                 let r = m.get_or_insert_with(\"a\", (x: i32) => 1)\n    println(*r)\n}",
        );
        assert!(shape.contains(&"LX0211"), "实际：{shape:?}");
    }

    #[test]
    fn ref_returning_method_borrow_escapes_into_binding() {
        // `Map::get` 借的是桶数组里的槽位：绑成变量后改表要拦（insert 会重排）
        let bad = codes(
            "fn main() {\n\
                 let mut m: Map<str, i32> = Map::new()\n\
                 m.insert(\"a\", 1)\n\
                 let r = m.get(\"a\")\n\
                 m.insert(\"b\", 2)\n\
                 match r {\n\
                     Some(v) => println(*v),\n\
                     None => println(\"none\"),\n\
                 }\n\
             }",
        );
        assert!(bad.contains(&"LX0217"), "实际：{bad:?}");

        // 一次性 `match m.get(..)` 不登记长期借用，之后写表是合法的
        let ok = codes(
            "fn main() {\n\
                 let mut m: Map<str, i32> = Map::new()\n\
                 m.insert(\"a\", 1)\n\
                 match m.get(\"a\") {\n\
                     Some(v) => println(*v),\n\
                     None => println(-1),\n\
                 }\n\
                 m.insert(\"b\", 2)\n\
                 println(m.len() as i64)\n\
             }",
        );
        assert!(ok.is_empty(), "实际：{ok:?}");
    }

    #[test]
    fn unbounded_param_cannot_be_printed() {
        let c = codes("fn f<T>(v: T) { print(v) }\nfn main() { f(1) }");
        assert!(c.contains(&"LX0247"), "实际：{c:?}");
    }

    #[test]
    fn generic_return_type_is_substituted() {
        // 返回类型由实参推断，`i32` 标注应成立
        let c = codes(
            "fn id<T>(x: T): T { x }\n\
             fn main() {\n\
                 let a: i32 = id(1)\n\
                 print(a)\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn self_field_read_in_ref_method() {
        // `&self` 方法里直接读字段是重借用，不是移动 self
        let c = codes(
            "struct P { r: f64 }\n\
             impl P {\n\
                 fn two(&self): f64 { self.r * self.r }\n\
             }\n\
             fn main() {\n\
                 let p = P { r: 1.0 }\n\
                 print(p.two())\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn float_comparable_but_not_eq_bound() {
        // 浮点可以 `==`（SPEC §12.6）
        let ok = codes("fn main() {\n    let a = 1.5\n    let b = 2.5\n    let c = a == b\n}");
        assert!(ok.is_empty(), "实际：{ok:?}");
        // 但浮点不实现 Eq，不能当 `T: Eq` 的实参
        let bad = codes(
            "fn same<T: Eq>(a: T, b: T): bool { a == b }\n\
             fn main() {\n\
                 let r = same(1.5, 2.5)\n\
             }",
        );
        assert!(bad.contains(&"LX0249"), "实际：{bad:?}");
    }

    #[test]
    fn unknown_trait_in_impl_is_error() {
        let c = codes(
            "struct P { x: i32 }\n\
             impl Nope for P {\n\
                 fn f(self) { }\n\
             }\n\
             fn main() { }",
        );
        assert!(c.contains(&"LX0249"), "实际：{c:?}");
    }

    #[test]
    fn diagnostics_point_at_subexpression() {
        // `&mut x` 整段被脱字符覆盖，而不是整条语句
        let src = "fn main() {\n    let mut x = 1\n    let r = &mut x\n    x = 2\n    *r = 3\n}";
        let d = diags_of(src);
        let d = d.iter().find(|d| d.code == "LX0217").expect("应有借用冲突");
        assert_eq!(&src[d.span.start..d.span.end], "&mut x");
    }

    #[test]
    fn nll_borrow_ends_at_last_use() {
        // r 最后一次使用是 `*r = 2`，之后的 `x = 3` 合法（SPEC §5.2 第 3 条）
        let c = codes(
            "fn main() {\n\
                 let mut x = 1\n\
                 let r = &mut x\n\
                 *r = 2\n\
                 x = 3\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn for_over_vec_shares_source_for_the_whole_body() {
        // 循环体沿用 `for` 复制出去的句柄，push 触发 realloc 后句柄里的 data
        // 悬垂（实测 ASan: heap-use-after-free），所以体内改写源向量必须挡住。
        let bad = codes(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(1)\n\
                 for x in v {\n\
                     v.push(x)\n\
                 }\n\
             }",
        );
        assert!(
            bad.contains(&"LX0217"),
            "循环体内 push 源向量应报 LX0217：{bad:?}"
        );
        let field = codes(
            "struct B { v: Vec<i32> }\n\
             fn main() {\n\
                 let mut b = B { v: Vec::new() }\n\
                 b.v.push(1)\n\
                 for x in b.v {\n\
                     b.v.push(x)\n\
                 }\n\
             }",
        );
        assert!(field.contains(&"LX0217"), "字段向量同样要挡住：{field:?}");
        // 只读遍历、循环之后再写、快照遍历、按下标遍历都合法
        let ok = codes(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(1)\n\
                 let mut t: i32 = 0\n\
                 for x in v {\n\
                     t += x\n\
                 }\n\
                 v.push(t)\n\
                 let s = v.iter().collect()\n\
                 for y in s {\n\
                     v.push(y)\n\
                 }\n\
                 let n = v.len()\n\
                 for i in 0..n {\n\
                     let a = v[i]\n\
                     v.push(a)\n\
                 }\n\
                 println(v.len())\n\
             }",
        );
        assert!(ok.is_empty(), "只读/快照/下标遍历不该报错：{ok:?}");
    }

    #[test]
    fn mut_calls_in_nested_scope_do_not_conflict() {
        // 块 / 循环 / if 作为外层的一条语句时，"借用至少活到语句末尾"只能按
        // 创建它的那条语句拉伸；按整块拉伸会让块内前后两次 `&mut` 方法调用互撞。
        let block = codes(
            "fn main() {\n\
                 {\n\
                     let mut w: Vec<i32> = Vec::new()\n\
                     w.push(1)\n\
                     w.push(2)\n\
                     println(w.len())\n\
                 }\n\
             }",
        );
        assert!(block.is_empty(), "块内两次 push 不该报错：{block:?}");
        let case = codes(
            "fn main() {\n\
                 let mut t: i32 = 0\n\
                 while t < 2 {\n\
                     let mut m: Map<i32, i32> = Map::new()\n\
                     m.insert(t, t)\n\
                     m.insert(t + 8, t)\n\
                     t += 1\n\
                 }\n\
                 println(t)\n\
             }",
        );
        assert!(case.is_empty(), "循环里两次 insert 不该报错：{case:?}");
        let branch = codes(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 if v.is_empty() {\n\
                     v.push(1)\n\
                     v.push(2)\n\
                 }\n\
                 println(v.len())\n\
             }",
        );
        assert!(branch.is_empty(), "分支里两次 push 不该报错：{branch:?}");
        // 反向：块内借用真的跨过后续访问时仍要报，载体外推不受本次修复影响。
        let bad = codes(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 {\n\
                     let it = v.iter()\n\
                     v.push(1)\n\
                     println(it.count())\n\
                 }\n\
             }",
        );
        assert!(
            bad.contains(&"LX0217"),
            "块内迭代器存活期间写源向量应报 LX0217：{bad:?}"
        );
        let same = codes(
            "fn main() {\n\
                 {\n\
                     let mut v: Vec<i32> = Vec::new()\n\
                     v.push(v.len())\n\
                 }\n\
             }",
        );
        assert!(
            same.contains(&"LX0216") || same.contains(&"LX0217"),
            "块内同一语句的可变借用与读取仍应冲突：{same:?}"
        );
    }

    #[test]
    fn borrow_conflict_before_last_use() {
        // x 的写入夹在借用区间中（r 之后还会用），必须报错
        let c = codes(
            "fn main() {\n\
                 let mut x = 1\n\
                 let r = &mut x\n\
                 x = 2\n\
                 *r = 3\n\
             }",
        );
        assert!(
            c.contains(&"LX0216") || c.contains(&"LX0217"),
            "实际：{c:?}"
        );
    }

    #[test]
    fn partial_move_allows_other_fields() {
        let c = codes(
            "struct Inner { v: i32 }\n\
             struct P { a: Inner, b: Inner }\n\
             fn main() {\n\
                 let p = P { a: Inner { v: 1 }, b: Inner { v: 2 } }\n\
                 let a = p.a\n\
                 let b = p.b\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn whole_use_after_partial_move_is_error() {
        let c = codes(
            "struct Inner { v: i32 }\n\
             struct P { a: Inner, b: Inner }\n\
             fn main() {\n\
                 let p = P { a: Inner { v: 1 }, b: Inner { v: 2 } }\n\
                 let a = p.a\n\
                 let q = p\n\
             }",
        );
        assert!(c.contains(&"LX0201"), "实际：{c:?}");
    }

    #[test]
    fn alias_with_mut_borrow_in_same_call() {
        let c = codes(
            "fn f(a: &mut i32, b: i32) { }\n\
             fn main() {\n\
                 let mut x = 1\n\
                 f(&mut x, x)\n\
             }",
        );
        assert!(c.contains(&"LX0216"), "实际：{c:?}");
    }

    #[test]
    fn mutating_closure_environment_conflicts() {
        let c = codes(
            "fn main() {\n\
                 let mut c = 0\n\
                 let f = () => { c += 1 }\n\
                 c += 1\n\
                 f();\n\
             }",
        );
        assert!(
            c.contains(&"LX0216") || c.contains(&"LX0217"),
            "实际：{c:?}"
        );
    }

    #[test]
    fn closure_shared_capture_is_ok() {
        let c = codes(
            "fn main() {\n\
                 let mut x = 0\n\
                 let mut f = () => { x += 1; x }\n\
                 println(f())\n\
                 println(f())\n\
                 println(x)\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn string_concat_and_len_are_ok() {
        let c = codes(
            "fn main() {\n\
                 let a = \"hello\"\n\
                 let b = \" world\"\n\
                 let c = a + b\n\
                 println(c.len())\n\
                 println(c.is_empty())\n\
                 println(a == \"hello\")\n\
                 println(a < b)\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn template_interpolation_and_string_slice_are_ok() {
        let c = codes(
            r#"fn main() {
                let name = "x"
                let n = 1
                println(`hi ${name} ${n}`)
                let s = """a
b"""
                println(s[1..2])
                println(s[..1])
                println(s[1..])
                println(&s[1..2])
                println(s[0])
            }"#,
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn string_index_is_read_only() {
        let c = codes("fn main() {\n let mut s = \"abc\"\n s[0] = 'x'\n }");
        assert!(c.contains(&"LX0203"), "实际：{c:?}");
    }

    #[test]
    fn closure_returning_closure_is_ok() {
        let c = codes(
            "fn main() {\n\
                 let make = () => {\n\
                     let mut y = 1\n\
                     let mut g = () => { y += 1; y }\n\
                     g\n\
                 }\n\
                 let mut h = make()\n\
                 println(h())\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn for_over_range() {
        let c = codes("fn main() {\n for i in 0..3 {\n print(\"x\")\n }\n }");
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn println_requires_display() {
        let c = codes(
            "struct P { x: i32 }\n\
             fn main() {\n\
                 let p = P { x: 1 }\n\
                 println(p)\n\
             }",
        );
        assert_eq!(c, vec!["LX0247"], "实际：{c:?}");
    }

    #[test]
    fn print_does_not_move() {
        let c = codes(
            "struct P { x: f64 }\n\
             fn main() {\n\
                 let a = [P { x: 1.0 }, P { x: 2.0 }]\n\
                 println(a.len())\n\
                 println(a.len())\n\
                 println(a[0].x)\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn free_len_is_rejected_with_hint() {
        let c = codes(
            "fn main() {\n\
                 let a = [1, 2]\n\
                 println(len(a))\n\
             }",
        );
        assert_eq!(c, vec!["LX0260"], "实际：{c:?}");
    }

    #[test]
    fn generic_method_own_type_param_is_inferred() {
        let c = codes(
            "struct Pair<T> { a: T, b: T }\n\
             impl Pair<T> {\n\
                 fn map<U>(self, f: fn(T): U): Pair<U> {\n\
                     Pair { a: f(self.a), b: f(self.b) }\n\
                 }\n\
             }\n\
             fn to_f64(x: i32): f64 { x as f64 }\n\
             fn main() {\n\
                 let p = Pair { a: 1, b: 2 }\n\
                 let q = p.map(to_f64)\n\
                 println(q.a)\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn generic_impl_method_substitutes_receiver_args() {
        let c = codes(
            "struct Pair<T> { a: T, b: T }\n\
             impl Pair<T> {\n\
                 fn first(&self): T { self.a }\n\
                 fn swap(self): Pair<T> { Pair { a: self.b, b: self.a } }\n\
             }\n\
             fn main() {\n\
                 let p = Pair { a: 1, b: 2 }\n\
                 print(p.first())\n\
                 print(p.swap().first())\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn generic_enum_infers_from_payload() {
        let c = codes(
            "enum Maybe<T> { None, Some(T) }\n\
             fn main() {\n\
                 let a = Maybe::Some(3)\n\
                 let b: Maybe<i32> = Maybe::None\n\
                 match a { Maybe::Some(x) => print(x), Maybe::None => print(0) }\n\
                 match b { Maybe::Some(x) => print(x), Maybe::None => print(-1) }\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn generic_enum_without_context_reports_lx0252() {
        let c = codes(
            "enum Maybe<T> { None, Some(T) }\n\
             fn main() {\n\
                 let a = Maybe::None\n\
             }",
        );
        assert_eq!(c, vec!["LX0252"], "实际：{c:?}");
    }

    #[test]
    fn mut_self_can_write_field() {
        let c = codes(
            "struct P { x: f64 }\n\
             impl P {\n\
                 fn bump(&mut self) { self.x += 1.0 }\n\
             }\n\
             fn main() {\n\
                 let mut p = P { x: 0.0 }\n\
                 p.bump()\n\
                 print(p.x)\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }
    #[test]
    fn if_as_value_and_associated_function_are_ok() {
        let c = codes(
            "struct P { x: i32, y: i32 }\n\
             impl P {\n\
                 fn new(x: i32, y: i32): P { P { x: x, y: y } }\n\
             }\n\
             fn main() {\n\
                 let p = P::new(1, 2)\n\
                 let v = if p.x > 0 { 1 } else if p.y > 0 { 2 } else { 3 }\n\
                 print(v)\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn generic_associated_function_infers_target() {
        let c = codes(
            "struct Pair<T> { a: T, b: T }\n\
             impl Pair<T> {\n\
                 fn new(a: T, b: T): Pair<T> { Pair { a: a, b: b } }\n\
             }\n\
             fn main() {\n\
                 let p = Pair::new(1, 2)\n\
                 print(p.a)\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn associated_function_cannot_be_called_as_method() {
        let c = codes(
            "struct P { x: i32 }\n\
             impl P {\n\
                 fn new(x: i32): P { P { x: x } }\n\
             }\n\
             fn main() {\n\
                 let p = P { x: 1 }\n\
                 let q = p.new(2)\n\
             }",
        );
        assert!(c.contains(&"LX0246"), "实际：{c:?}");
    }

    #[test]
    fn vec_methods_and_iteration_are_ok() {
        let c = codes(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(1)\n\
                 let n = v.len()\n\
                 v[0] = 2\n\
                 let mut s = 0\n\
                 for x in v { s += x }\n\
             }",
        );
        assert!(c.is_empty(), "实际：{c:?}");
    }

    #[test]
    fn vec_new_without_context_reports_lx0252() {
        let c = codes(
            "fn main() {\n\
                 let v = Vec::new()\n\
             }",
        );
        assert_eq!(c, vec!["LX0252"], "实际：{c:?}");
    }

    #[test]
    fn vec_push_requires_mut_binding() {
        let c = codes(
            "fn main() {\n\
                 let v: Vec<i32> = Vec::new()\n\
                 v.push(1)\n\
             }",
        );
        assert!(c.contains(&"LX0204"), "实际：{c:?}");
    }

    #[test]
    fn slices_are_checked() {
        let src = r#"
fn sum(s: &[i32]): i32 {
    let mut t = 0
    for x in s { t += x }
    t
}
fn main() {
    let a = [1, 2, 3, 4]
    let mid = &a[1..3]
    println(mid.len())
    println(mid[0])
    println(sum(&a[..]))
    println(sum(&a[..=1]))
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn slice_borrow_blocks_vec_growth() {
        let src = r#"
fn main() {
    let mut v: Vec<i32> = Vec::new()
    v.push(1)
    let s = &v[..]
    v.push(2)
    println(s.len())
}
"#;
        assert!(codes(src).contains(&"LX0217"), "{:?}", codes(src));
    }

    #[test]
    fn mutable_slice_allows_writes() {
        let src = r#"
fn fill(s: &mut [i32], v: i32) {
    let n = s.len() as i32
    for i in 0..n { s[i] = v }
}
fn main() {
    let mut a = [1, 2, 3]
    let s = &mut a[..]
    s[0] = 9
    println(s[0])
    let mut b = [0, 0, 0]
    fill(&mut b[..], 7)
    println(b[2])
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn mutable_slice_blocks_container_write() {
        let src = r#"
fn main() {
    let mut a = [1, 2, 3]
    let s = &mut a[..]
    a[0] = 5
    println(s[0])
}
"#;
        assert!(codes(src).contains(&"LX0217"), "{:?}", codes(src));
    }

    #[test]
    fn vec_pop_and_option_match_are_ok() {
        let src = r#"
fn main() {
    let mut v: Vec<i32> = Vec::new()
    v.push(1)
    let o = v.pop()
    match o {
        Some(x) => println(x),
        None => println(0),
    }
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn slice_fill_and_swap_are_ok() {
        let src = r#"
fn main() {
    let mut a = [1, 2, 3, 4]
    let s = &mut a[..]
    s.fill(7)
    s.swap(0, 3)
    println(s[0])
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn slice_fill_rejects_non_copy_element() {
        let src = r#"
struct Point { x: i32, y: i32 }
fn main() {
    let mut a = [Point { x: 1, y: 2 }]
    let s = &mut a[..]
    s.fill(Point { x: 3, y: 4 })
}
"#;
        assert!(codes(src).contains(&"LX0250"), "{:?}", codes(src));
    }

    #[test]
    fn option_fallbacks_and_question_are_ok() {
        let src = r#"
fn first_plus_one(v: &mut Vec<i32>): i32? {
    let x = v.pop()?
    Some(x + 1)
}
fn main() {
    let mut v: Vec<i32> = Vec::new()
    v.push(1)
    v.push(2)
    let a = v.pop().unwrap_or(0)
    let b = v.pop().unwrap_or_else(() => 42)
    v.push(5)
    let c = v.pop().expect("must have one")
    println(a)
    println(b)
    println(c)
    println(v.pop().is_some())
    match first_plus_one(&mut v) {
        Some(x) => println(x),
        None => println(-1),
    }
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn bare_unwrap_is_rejected() {
        let src = r#"
fn main() {
    let mut v: Vec<i32> = Vec::new()
    v.push(1)
    println(v.pop().unwrap())
}
"#;
        assert!(codes(src).contains(&"LX0250"), "{:?}", codes(src));
    }

    #[test]
    fn question_needs_option_return() {
        let src = r#"
fn main() {
    let mut v: Vec<i32> = Vec::new()
    let x = v.pop()?
    println(x)
}
"#;
        assert!(codes(src).contains(&"LX0224"), "{:?}", codes(src));
    }

    #[test]
    fn result_question_and_constructors_are_ok() {
        let src = r#"
fn get(n: i32): Result<i32, str> {
    if n < 0 {
        return Result::Err("bad")
    }
    Result::Ok(n + 1)
}
fn plus(v: &mut Vec<i32>): Result<i32, str> {
    let a = get(v.pop().unwrap_or(0))?
    let b = get(v.pop().unwrap_or(1))?
    Result::Ok(a + b)
}
fn main() {
    let r: Result<i32, str> = Result::Ok(7)
    match r {
        Result::Ok(x) => println(x),
        Result::Err(e) => println(e),
    }
    let mut v: Vec<i32> = Vec::new()
    match plus(&mut v) {
        Result::Ok(x) => println(x),
        Result::Err(e) => println(e),
    }
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn result_question_checks_error_type() {
        let src = r#"
fn f(r: Result<i32, str>): Result<i32, i32> {
    let x = r?
    Result::Ok(x)
}
"#;
        assert!(codes(src).contains(&"LX0211"), "{:?}", codes(src));
    }

    #[test]
    fn result_question_allows_different_ok_type() {
        // `?` 只搬运 Err：成功值类型可以与函数 Ok 类型不同（Rust 语义）。
        let src = r#"
fn get(): Result<i32, str> {
    Result::Ok(3)
}
fn make(): Result<Vec<i32>, str> {
    Result::Ok(Vec::new())
}
fn main(): Result<(), str> {
    let _ = get()?
    let v = make()?
    println(v.len())
    Result::Ok(())
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn question_in_bare_main_still_rejected() {
        let src = r#"
fn get(): Result<i32, str> {
    Result::Ok(3)
}
fn main() {
    let _ = get()?
    println("no")
}
"#;
        assert!(codes(src).contains(&"LX0224"), "{:?}", codes(src));
    }

    #[test]
    fn result_methods_are_checked() {
        let src = r#"
fn get(n: i32): Result<i32, str> {
    if n < 0 { return Result::Err("bad") }
    Result::Ok(n + 1)
}
fn main() {
    let a: Result<i32, str> = Result::Ok(3)
    println(a.is_ok())
    println(a.is_err())
    println(get(2).unwrap_or(-1))
    println(get(-2).unwrap_or_else(() => -2))
    println(get(4).expect("need ok"))
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn option_ok_or_are_checked() {
        let src = r#"
fn errmsg(): str { "empty" }
fn main() {
    let mut v: Vec<i32> = Vec::new()
    v.push(1)
    match v.pop().ok_or("empty") {
        Result::Ok(x) => println(x),
        Result::Err(e) => println(e),
    }
    match v.pop().ok_or_else(errmsg) {
        Result::Ok(x) => println(x),
        Result::Err(e) => println(e),
    }
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn result_conversions_are_checked() {
        let src = r#"
fn get(n: i32): Result<i32, str> {
    if n < 0 { return Result::Err("bad") }
    Result::Ok(n + 1)
}
fn main() {
    let a: Result<i32, str> = Result::Ok(3)
    match a.ok() {
        Some(x) => println(x),
        None => println(-1),
    }
    match get(-1).err() {
        Some(e) => println(e),
        None => println("none"),
    }
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn result_bare_unwrap_is_rejected() {
        let src = r#"
fn main() {
    let a: Result<i32, str> = Result::Ok(1)
    let x = a.unwrap()
    println(x)
}
"#;
        assert!(codes(src).contains(&"LX0250"), "{:?}", codes(src));
    }

    #[test]
    fn defer_requires_unit_call() {
        let src = r#"
fn f(): i32 { 1 }
fn main() {
    defer 1
    defer f()
}
"#;
        let got = codes(src);
        assert!(got.contains(&"LX0210"), "{got:?}");
        assert_eq!(got.iter().filter(|c| **c == "LX0211").count(), 1, "{got:?}");
    }

    #[test]
    fn defer_cleanup_in_return_and_loop_is_ok() {
        let src = r#"
fn log(x: str) { println(x) }
fn f(ok: bool): i32 {
    defer log("cleanup")
    if !ok { return -1 }
    42
}
fn main() {
    defer log("outer")
    let mut i = 0
    while i < 2 {
        defer log("loop")
        i += 1
        if i == 1 { continue }
        break
    }
    println(f(true))
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    // ---- B7：字符串方法库 ----

    #[test]
    fn str_methods_typecheck_clean() {
        let src = "fn main() {\n\
            let s = \"  Hi  \"\n\
            println(s.trim().to_upper())\n\
            println(s.contains(\"Hi\"))\n\
            println(s.starts_with(\"  \"))\n\
            println(s.index_of(\"H\"))\n\
            println(s.count(\"i\"))\n\
            println(s.replace(\" \", \"-\"))\n\
            println(s.repeat(2))\n\
        }";
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn str_index_of_is_signed_count_is_usize() {
        // index_of 可为 -1，返回有符号；赋值给 i64 合法
        assert!(
            diags_of("fn main(){ let p: i64 = \"abc\".index_of(\"b\"); println(p) }").is_empty()
        );
        // count 返回 usize
        assert!(
            diags_of("fn main(){ let n: usize = \"abc\".count(\"b\"); println(n) }").is_empty()
        );
    }

    #[test]
    fn str_method_bad_arg_type_reports() {
        // 谓词参数必须是 str
        assert_eq!(
            codes("fn main(){ println(\"a\".contains(5)) }"),
            vec!["LX0211"]
        );
        // repeat 次数必须是整数
        assert!(codes("fn main(){ println(\"a\".repeat(\"x\")) }").contains(&"LX0211"));
    }

    #[test]
    fn str_method_bad_arg_count_reports() {
        // 无参方法传了参数
        assert!(codes("fn main(){ println(\"a\".trim(1)) }").contains(&"LX0210"));
        // replace 需要 2 个参数
        assert!(codes("fn main(){ println(\"a\".replace(\"b\")) }").contains(&"LX0210"));
    }

    #[test]
    fn str_unknown_method_still_errors() {
        // 不在白名单里的方法仍走未知方法错误
        assert!(codes("fn main(){ println(\"a\".nonsense()) }").contains(&"LX0220"));
    }

    // ---- S1：标量数值方法 ----

    #[test]
    fn scalar_numeric_methods_typecheck_clean() {
        let src = "fn main() {\n\
            let a: i32 = -7\n\
            println(a.abs())\n\
            println(a.min(3))\n\
            println(a.max(3))\n\
            println(a.clamp(-5, 5))\n\
            println(a.pow(2))\n\
            let f: f64 = -2.5\n\
            println(f.abs())\n\
            println(f.min(0.0))\n\
            println(f.max(0.0))\n\
            println(f.clamp(-1.0, 1.0))\n\
        }";
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn scalar_abs_on_unsigned_reports() {
        assert!(codes("fn main(){ let u: u32 = 5; println(u.abs()) }").contains(&"LX0251"));
        assert!(codes("fn main(){ let n: usize = 5; println(n.abs()) }").contains(&"LX0251"));
    }

    #[test]
    fn scalar_method_arg_type_reports() {
        // min/max/clamp 要求同类型，不做隐式提升
        assert!(codes("fn main(){ let a: i32 = 1; println(a.min(2.0)) }").contains(&"LX0211"));
        // pow 的指数必须是 u32
        assert!(codes("fn main(){ println(2_i32.pow(\"x\")) }").contains(&"LX0211"));
    }

    #[test]
    fn scalar_method_bad_arity_reports() {
        assert!(codes("fn main(){ println(1_i32.abs(1)) }").contains(&"LX0210"));
        assert!(codes("fn main(){ println(1_i32.clamp(0)) }").contains(&"LX0210"));
        assert!(codes("fn main(){ println(1_i32.pow()) }").contains(&"LX0210"));
    }

    // ---- S2：字符串解析与切分 ----

    #[test]
    fn str_parse_and_split_typecheck_clean() {
        let src = "fn main() { println(\"42\".to_i32().unwrap_or(0)); let cs = \"流星\".chars(); println(cs.collect().len()); let ls = \"a\\nb\".lines(); println(ls.collect().len()); let ps = \"a,b\".split(\",\"); println(ps.collect().len()); }";
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn str_parse_returns_option_of_expected_scalar() {
        assert!(
            diags_of("fn main(){ let v: i32? = \"1\".to_i32(); match v { Some(n) => println(n), None => println(-1), } }")
                .is_empty()
        );
        // 类型对不上要报错，不能悄悄当成 i64
        assert!(codes("fn main(){ let v: i64? = \"1\".to_i32(); println(1) }").contains(&"LX0211"));
    }

    #[test]
    fn str_split_sep_must_be_str() {
        assert!(codes("fn main(){ println(\"a\".split(1)) }").contains(&"LX0211"));
    }

    #[test]
    fn str_parse_and_split_arity_reports() {
        assert!(codes("fn main(){ println(\"a\".split()) }").contains(&"LX0210"));
        assert!(codes("fn main(){ println(\"a\".chars(1)) }").contains(&"LX0210"));
        assert!(codes("fn main(){ println(\"a\".to_i32(1)) }").contains(&"LX0210"));
    }

    // ---- B8：Map/Set ----

    #[test]
    fn map_set_typecheck_clean() {
        let src = "struct P { x: i32 }\n\
            fn main() {\n\
                let mut m: Map<i32, str> = Map::new()\n\
                println(m.insert(1, \"one\"))\n\
                println(m.contains_key(1))\n\
                println(m.get_or(1, \"x\"))\n\
                println(m.remove(1))\n\
                println(m.len())\n\
                m.clear()\n\
                let mut s: Set<char> = Set::new()\n\
                println(s.insert('a'))\n\
                println(s.contains('a'))\n\
                let mut pm: Map<i32, P> = Map::new()\n\
                pm.insert(2, P { x: 1 })\n\
                let g = pm.get_or(2, P { x: 0 })\n\
                println(g.x)\n\
            }";
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn map_new_needs_annotation() {
        // 无标注时无法推断键值类型
        assert!(codes("fn main(){ let m = Map::new(); println(m.len()) }").contains(&"LX0252"));
    }

    #[test]
    fn map_insert_get_or_type_mismatch_reports() {
        // insert 值类型不匹配 → LX0211
        assert!(
            codes("fn main(){ let mut m: Map<i32,i32> = Map::new(); m.insert(1, \"x\"); }")
                .contains(&"LX0211")
        );
        // get_or 默认值类型不匹配 → LX0211
        assert!(
            codes(
                "fn main(){ let mut m: Map<i32,i32> = Map::new(); println(m.get_or(1, \"x\")); }"
            )
            .contains(&"LX0211")
        );
        // get_or 参数个数错 → LX0210
        assert!(
            codes("fn main(){ let mut m: Map<i32,i32> = Map::new(); println(m.get_or(1)); }")
                .contains(&"LX0210")
        );
    }

    #[test]
    fn set_get_or_is_unknown_method() {
        // Set 没有 get_or，落到未知方法错误
        assert!(
            codes("fn main(){ let mut s: Set<i32> = Set::new(); println(s.get_or(1,2)); }")
                .contains(&"LX0220")
        );
    }

    #[test]
    fn map_is_unique_and_move_works() {
        // Map 是 Unique：整体 move 到另一个绑定合法，之后原绑定不可再用
        assert!(diags_of(
            "fn main(){ let mut m: Map<i32,i32> = Map::new(); m.insert(1,2); let n = m; println(n.len()); }"
        )
        .is_empty());
        // 移动后再用原变量报 LX0201
        assert!(codes(
            "fn main(){ let mut m: Map<i32,i32> = Map::new(); m.insert(1,2); let n = m; println(m.len()); }"
        )
        .contains(&"LX0201"));
        // 非 mut 绑定调用 insert（可变借用）报错
        assert!(
            codes("fn main(){ let m: Map<i32,i32> = Map::new(); m.insert(1,2); }")
                .contains(&"LX0204")
        );
    }

    #[test]
    fn use_of_unknown_name_reports_lx0272() {
        let c = codes("use geo::Nope;\nfn main() {}");
        assert!(c.contains(&"LX0272"), "实际：{c:?}");
    }

    #[test]
    fn use_alias_binds_new_name() {
        // `use @m::tri as area;` 之后 `area(...)` 可用，原名不可用
        let c = codes(
            "mod m {\n  pub fn tri(): i32 { 3 }\n}\nuse @m::tri as area;\nfn main() { println(area()) }",
        );
        assert!(c.is_empty(), "别名应可调用：{c:?}");

        let c = codes(
            "mod m {\n  pub fn tri(): i32 { 3 }\n}\nuse @m::tri as area;\nfn main() { println(tri()) }",
        );
        assert!(c.contains(&"LX0206"), "原名不应再可见：{c:?}");
    }

    #[test]
    fn use_of_private_item_is_rejected() {
        let c = codes("mod m {\n  fn f(): i32 { 1 }\n}\nuse @m::f;\nfn main() { println(f()) }");
        assert!(c.contains(&"LX0277"), "{c:?}");
    }

    #[test]
    fn use_of_known_name_is_accepted() {
        let c = codes("fn f(): i32 { 1 }\nuse f;\nfn main() { println(f()) }");
        assert!(c.is_empty(), "合法 use 不应报错：{c:?}");
    }

    fn vec_decl() -> String {
        "fn main(){ let mut v: Vec<i32> = Vec::new(); v.push(3); ".to_string()
    }

    #[test]
    fn map_iteration_entry_is_a_shared_borrow() {
        // keys/values/pairs 直接扫桶数组，等价一次不可变借用
        let c = codes(
            "fn main(){ let mut m: Map<str, i32> = Map::new(); m.insert(\"a\", 1);\
             let it = m.keys(); m.insert(\"b\", 2); println(it.count()) }",
        );
        assert!(c.contains(&"LX0217"), "迭代器存活期间写表应报冲突：{c:?}");
        // 临时链在同一语句内消费完，之后的写是合法的
        let ok = codes(
            "fn main(){ let mut m: Map<str, i32> = Map::new(); m.insert(\"a\", 1);\
             let n = m.keys().count(); m.insert(\"b\", 2); println(n) }",
        );
        assert!(ok.is_empty(), "临时链不应留借用：{ok:?}");
    }

    #[test]
    fn map_iter_name_is_reserved_for_set() {
        // Set 在代码生成里就是 Map(K, Bool)，`iter` 在两者上含义不同，
        // 因此 Map 上不给这个名字，但要给出可用的写法。
        let c = codes(
            "fn main(){ let mut m: Map<i32, i32> = Map::new(); m.insert(1, 1);\
             println(m.iter().count()) }",
        );
        assert!(c.contains(&"LX0220"), "Map 上应拒绝 iter：{c:?}");
    }

    #[test]
    fn set_iteration_entry_checks_pass() {
        let c = codes(
            "fn main(){ let mut s: Set<i32> = Set::new(); s.insert(1);\
             println(s.iter().count()); println(s.keys().count());\
             println(s.iter().fold(0, (a, b) => a + b)); }",
        );
        assert!(c.is_empty(), "Set 迭代入口不该有诊断：{c:?}");
    }

    #[test]
    fn slice_combinators_share_vec_checks() {
        let c = codes(
            "fn main(){ let mut v: Vec<i32> = Vec::new(); v.push(1);\
             let s = &v[0..1];\
             let a = s.map((x) => x > 0);\
             println(a.len());\
             println(s.fold(0, (x, y) => x + y));\
             println(s.iter().count());\
             println(s.enumerate().len()); }",
        );
        assert!(c.is_empty(), "切片组合子应通过检查：{c:?}");
        // any 要 fn(T): bool
        let bad = codes(
            "fn main(){ let mut v: Vec<i32> = Vec::new(); v.push(1); let s = &v[0..1];\
             println(s.any((x) => x)); }",
        );
        assert!(bad.contains(&"LX0211"), "闭包返回类型不符应报错：{bad:?}");
        // take 的数量参数要整数
        let bad2 = codes(
            "fn main(){ let mut v: Vec<i32> = Vec::new(); v.push(1); let s = &v[0..1];\
             println(s.take(\"x\")); }",
        );
        assert!(bad2.contains(&"LX0211"), "数量参数要整数：{bad2:?}");
    }

    #[test]
    fn combinator_wrong_argcount() {
        // fold 需要 2 个参数
        let c = codes(&format!("{} v.fold(0) }}", vec_decl()));
        assert!(c.contains(&"LX0210"), "实际：{c:?}");
        // any 需要 1 个闭包参数
        let c2 = codes(&format!("{} v.any() }}", vec_decl()));
        assert!(c2.contains(&"LX0210"), "实际：{c2:?}");
    }

    #[test]
    fn combinator_closure_ret_must_be_bool() {
        // filter 的闭包应返回 bool，这里返回 i32 → LX0211
        let c = codes(&format!("{} v.filter((x) => x) }}", vec_decl()));
        assert!(c.contains(&"LX0211"), "实际：{c:?}");
    }

    #[test]
    fn combinator_arg_must_be_fn() {
        // for_each 需要一个函数，传入整数 → LX0211
        let c = codes(&format!("{} v.for_each(1) }}", vec_decl()));
        assert!(c.contains(&"LX0211"), "实际：{c:?}");
    }

    #[test]
    fn combinator_valid_no_diag() {
        let c = codes(&format!(
            "{} println(v.filter((x) => x > 2).len()); \
               println(v.fold(0, (a, x) => a + x)); \
               println(v.any((x) => x > 1)); \
               println(v.all((x) => x >= 0)); \
               v.for_each((x) => {{ let y = x * 2; }}) }}",
            vec_decl()
        ));
        assert!(c.is_empty(), "合法组合子不应报错：{c:?}");
    }

    #[test]
    fn combinator_unknown_still_lx0220() {
        // find 仍未实现，未知方法仍落 LX0220
        let c = codes(&format!("{} v.find((x) => x) }}", vec_decl()));
        assert!(c.contains(&"LX0220"), "实际：{c:?}");
    }

    /// map 的结果元素类型由闭包体反推，不是容器元素类型
    #[test]
    fn map_infers_element_type_from_closure_body() {
        let ok = codes(&format!(
            "{} let w: Vec<bool> = v.map((x) => x > 1) }}",
            vec_decl()
        ));
        assert!(ok.is_empty(), "反推出的元素类型应可用于标注：{ok:?}");
        let bad = codes(&format!(
            "{} let w: Vec<i32> = v.map((x) => x > 1) }}",
            vec_decl()
        ));
        assert!(
            bad.contains(&"LX0211"),
            "反推类型与标注不符应报 LX0211：{bad:?}"
        );
    }

    #[test]
    fn map_closure_param_must_match_elem() {
        let c = codes(&format!("{} let w = v.map((x: str) => x) }}", vec_decl()));
        assert!(
            c.contains(&"LX0211"),
            "闭包参数标注与元素类型不符应报 LX0211：{c:?}"
        );
    }

    /// B9.2b：惰性链的类型由链上各适配器逐段决定
    #[test]
    fn iter_chain_types() {
        let ok = codes(&format!(
            "{} let it: Iter<bool> = v.iter().map((x) => x > 1) }}",
            vec_decl()
        ));
        assert!(ok.is_empty(), "实际：{ok:?}");
        // 链上元素类型换掉了，标错就报 LX0211
        let bad = codes(&format!(
            "{} let it: Iter<i32> = v.iter().map((x) => x > 1) }}",
            vec_decl()
        ));
        assert!(
            bad.contains(&"LX0211"),
            "反推元素类型与标注不符应报 LX0211：{bad:?}"
        );
        // collect 落回 Vec<T>
        let c = codes(&format!(
            "{} let w: Vec<i32> = v.iter().filter((x) => x > 1).collect() }}",
            vec_decl()
        ));
        assert!(c.is_empty(), "实际：{c:?}");
        // zip 只接受迭代器
        let z = codes(&format!("{} let w = v.iter().zip(3) }}", vec_decl()));
        assert!(z.contains(&"LX0211"), "zip 参数非 Iter 应报 LX0211：{z:?}");
        // count 是 usize，不能当 i32 用
        let n = codes(&format!(
            "{} let mut a: i32 = 0; a = v.iter().count() }}",
            vec_decl()
        ));
        assert!(n.contains(&"LX0211"), "count 返回 usize：{n:?}");
    }

    /// B9.2b：迭代器按引用遍历源向量，存活期间的写入要挡住
    #[test]
    fn iter_borrows_source_vec_until_last_use() {
        let live = codes(&format!(
            "{} let it = v.iter(); v.push(4); println(it.count()) }}",
            vec_decl()
        ));
        assert!(
            live.contains(&"LX0217"),
            "迭代器存活期间写源向量应报 LX0217：{live:?}"
        );
        // 同语句内消费完，借用随之结束，后面的写合法
        let done = codes(&format!(
            "{} let n = v.iter().count(); v.push(4); println(n) }}",
            vec_decl()
        ));
        assert!(done.is_empty(), "迭代器已耗尽，后续写入不该报错：{done:?}");
    }

    #[test]
    fn reduce_and_zip_combinator_types() {
        // reduce 返回 Option<T>，空表不报错
        let ok = codes(&format!(
            "{} let r: i32? = v.reduce((a, b) => a + b) }}",
            vec_decl()
        ));
        assert!(ok.is_empty(), "实际：{ok:?}");
        // reduce 的闭包返回值必须与元素类型一致
        let bad = codes(&format!(
            "{} let r = v.reduce((a, b) => a > b) }}",
            vec_decl()
        ));
        assert!(
            bad.contains(&"LX0211"),
            "reduce 返回值类型不符应报 LX0211：{bad:?}"
        );
        // zip 需要另一个 Vec
        let notvec = codes(&format!("{} let w = v.zip(3) }}", vec_decl()));
        assert!(
            notvec.contains(&"LX0211"),
            "zip 参数不是 Vec 应报 LX0211：{notvec:?}"
        );
        // B9.2c：另一方也可以是切片（`&a[..]` 是 `&[i32]`，需要先脱引用）
        let slice_arg = codes(&format!(
            "{} let a = [9, 8]; let r = &a[..]; let w2 = v.zip(r) }}",
            vec_decl()
        ));
        assert!(slice_arg.is_empty(), "zip 传切片不该报错：{slice_arg:?}");
        // enumerate 产出 (usize, T) 对
        let pair = codes(&format!(
            "{} let w: Vec<(usize, i32)> = v.enumerate() }}",
            vec_decl()
        ));
        assert!(pair.is_empty(), "实际：{pair:?}");
        // take 的数量参数需要整数
        let t = codes(&format!(
            "{} let w: Vec<i32> = v.take(2usize) }}",
            vec_decl()
        ));
        assert!(t.is_empty(), "实际：{t:?}");
    }

    // ---- §16 异步状态机（M6）-------------------------------------------

    #[test]
    fn async_fn_with_await_is_well_typed() {
        let src = r#"
async fn inner(n: i64): i64 { n * 2 }
async fn fetch(): i64 { inner(21).await }
fn main() { println(0) }
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn e0403_future_used_as_value_hints_await() {
        let src = r#"
async fn fetch(): i32 { 42 }
fn main() { println(fetch()) }
"#;
        let got = codes(src);
        assert!(got.contains(&"E0403"), "{got:?}");
        let ds = diags_of(src);
        let m = &ds.iter().find(|d| d.code == "E0403").unwrap().msg;
        assert!(m.contains("是否缺少 `.await`"), "{m}");
    }

    #[test]
    fn local_closure_shadows_global_async_fn_of_same_name() {
        // 参数名与全局 async fn 同名时按参数解析（名字遮蔽）：不能把闭包调用
        // 当成 async 调用，否则拿到 Future、后续 println 报 E0403。
        // 现实里就是 core/map.lx、core/vec.lx 的组合子参数 `f`。
        let src = r#"
async fn f(): i32 { 1 }
fn g(f: fn(i32): i32): i32 { f(1) }
fn main() { println(g((x) => x + 1)) }
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn e0404_future_await_outside_async() {
        let src = r#"
async fn fetch(): i32 { 42 }
fn main() {
    let v = fetch().await
    println(v)
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0404"), "{got:?}");
    }

    #[test]
    fn e0405_await_is_not_a_method() {
        let src = r#"
async fn fetch(): i32 { 42 }
async fn main2(): i32 { fetch().await() }
fn main() { println(0) }
"#;
        let got = codes(src);
        assert!(got.contains(&"E0405"), "{got:?}");
    }

    #[test]
    fn e0402_async_fn_direct_recursion() {
        let src = r#"
async fn loopForever(n: i32): i32 { loopForever(n).await }
fn main() { println(0) }
"#;
        let got = codes(src);
        assert!(got.contains(&"E0402"), "{got:?}");
    }

    #[test]
    fn e0401_future_in_container_element() {
        let src = r#"
async fn fetch(): i32 { 42 }
fn main() {
    let arr = [fetch(), fetch()]
    println(0)
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0401"), "{got:?}");
    }

    #[test]
    fn e0520_blocking_call_in_async_context() {
        let src = r#"
blocking fn read_all(n: i32): i32 { n }
async fn fetch(): i32 { read_all(3).await }
fn main() { println(0) }
"#;
        let got = codes(src);
        assert!(got.contains(&"E0520"), "{got:?}");
    }

    #[test]
    fn e0520_exempts_task_bodies() {
        // 任务体是异步执行单元：async fn 里的 `spawn_blocking { blocking_fn() }`
        // 就是「改走阻塞池」的正确写法，不能反报 E0520
        let src = r#"
blocking fn read_all(n: i32): i32 { n }
async fn fetch(): i32 {
    let b = spawn_blocking {
        let v = read_all(3)
        v
    }
    b.await
}
fn main() { println(0) }
"#;
        let got = codes(src);
        assert!(!got.contains(&"E0520"), "{got:?}");
    }

    #[test]
    fn e0406_borrow_crossing_await_point() {
        let src = r#"
async fn fetch(): i32 { 42 }
async fn work(): i32 {
    let x = 7
    let r = &x
    let v = fetch().await
    let out = *r + v
    out
}
fn main() { println(0) }
"#;
        let got = codes(src);
        assert!(got.contains(&"E0406"), "{got:?}");
    }

    #[test]
    fn e0406_borrow_ended_before_await_is_fine() {
        // 借用在挂起点之前结束：合法（NLL）
        let src = r#"
async fn fetch(): i32 { 42 }
async fn work(): i32 {
    let x = 7
    let r = &x
    let pre = *r
    let v = fetch().await
    pre + v
}
fn main() { println(0) }
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn e0407_self_field_borrow_crossing_await_in_async_method() {
        let src = r#"
struct W { v: i32 }
impl W {
    async fn work(&self): i32 {
        let r = &self.v
        let tick = yield_now().await
        *r + tick
    }
}
fn main() { println(0) }
"#;
        let got = codes(src);
        assert!(got.contains(&"E0407"), "{got:?}");
    }

    #[test]
    fn l0401_await_not_at_chain_tail() {
        let src = r#"
async fn fetch(): i32 { 42 }
struct P { v: i32 }
async fn work(): i32 {
    let r = fetch().await
    let q = fetch().await.v
    q + r.v
}
fn main() { println(0) }
"#;
        let got = codes(src);
        assert!(got.contains(&"L0401"), "{got:?}");
    }

    #[test]
    fn async_method_accepted_on_inherent_non_generic_impl() {
        let src = r#"
struct S { v: i32 }
impl S {
    async fn tick(&self): i32 {
        yield_now().await
        self.v
    }
}
fn main() { println(1) }
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn async_method_rejected_on_generic_impl() {
        let src = r#"
struct S<T> { v: T }
impl S<T> {
    async fn tick(self): i32 { 1 }
}
fn main() { println(1) }
"#;
        let got = codes(src);
        assert!(got.contains(&"LX0301"), "{got:?}");
    }

    #[test]
    fn task_handle_type_annotation_and_arity() {
        let ok = r#"
fn work(n: i32): i32 { n }
fn main() {
    let h: TaskHandle<i32> = spawn_blocking work(21)
    let j: JoinHandle<i32> = spawn_thread { work(21) }
    let a = h.await
    let b = j.await
    println(a + b)
}
"#;
        assert!(diags_of(ok).is_empty(), "{:?}", codes(ok));
        let bad = "fn main() { let h: TaskHandle = spawn_blocking 1 }";
        assert!(codes(bad).contains(&"LX0238"), "{:?}", codes(bad));
    }

    // ---- M7（§16.3 真挂起）：yield_now 内建 / E0408 / E0409 -------------

    #[test]
    fn duration_literal_folds_to_ms() {
        // M8：`5.seconds` 在语法层折算成 5000（i64），不需要运行时单位类型
        let src = "fn main() {\n    println(5.seconds)\n    println(30.ms)\n}";
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn sleep_await_in_task_body_is_fine() {
        let src = r#"
async fn tick(ms: i64): i32 {
    sleep(ms).await
    1
}
fn main() {
    task_group {
        let h = spawn tick(10.ms).await
        let v = h.await
        println(v)
    }
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn sleep_outside_async_context_e0404() {
        let src = "fn main() {\n    let v = sleep(10.ms).await\n}";
        let got = codes(src);
        assert!(got.contains(&"E0404"), "{got:?}");
    }

    #[test]
    fn sleep_wrong_args() {
        let src = "fn main() {\n    let f = sleep()\n    println(1)\n}";
        let got = codes(src);
        assert!(got.contains(&"LX0210"), "{got:?}");
    }

    #[test]
    fn with_timeout_and_race_types() {
        // M8（§16.7）：`with_timeout(d, f) -> Future<Result<T, Timeout>>`，
        // `race(a, b) -> Future<T>`；两者都能继续 await。
        let src = r#"
async fn slow(): i32 {
    sleep(20.ms).await
    1
}
async fn quick(): i32 {
    2
}
async fn pick(): i32 {
    let r = with_timeout(deadline_in(10.ms), slow()).await
    let a = race(slow(), quick()).await
    a
}
fn main() {
    task_group {
        let h = spawn pick().await
        println(h.await)
    }
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn with_timeout_rejects_bad_args() {
        // deadline 必须是 i64（LX0211），内层必须是 Future（LX0251）
        let src = r#"
async fn slow(): i32 {
    sleep(1.ms).await
    1
}
fn main() {
    let a = with_timeout(deadline_in(1.ms), 3)
    let b = with_timeout("now", slow())
}
"#;
        let got = codes(src);
        assert!(got.contains(&"LX0251"), "{got:?}");
        assert!(got.contains(&"LX0211"), "{got:?}");
    }

    #[test]
    fn race_rejects_mismatched_and_non_future() {
        let src = r#"
async fn a(): i32 {
    1
}
async fn b(): str {
    "x"
}
fn main() {
    let f = race(a(), b())
    let g = race(1, 2)
}
"#;
        let got = codes(src);
        assert!(got.contains(&"LX0211"), "{got:?}");
        assert!(got.contains(&"LX0251"), "{got:?}");
    }

    #[test]
    fn with_timeout_wrong_arity() {
        let src = r#"
async fn a(): i32 {
    1
}
fn main() {
    let f = with_timeout(deadline_in(1.ms))
    let g = race(a())
}
"#;
        let got = codes(src);
        assert!(
            got.iter().filter(|c| **c == "LX0210").count() >= 2,
            "{got:?}"
        );
    }

    #[test]
    fn yield_now_await_in_task_body_is_fine() {
        // 真挂起的最小合法形态：spawn 任务体内语句位置 await yield_now
        let src = r#"
async fn work(n: i32): i32 {
    yield_now().await
    n + 2
}
fn main() {
    task_group {
        let h = spawn work(40).await
        let v = h.await
        println(v)
    }
    println(0)
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn e0408_suspending_await_nested_in_expression() {
        // 传染：work await 了 yield_now → work 是 suspending → 深层 fetch
        // await work 也是 suspending；嵌在表达式中间报 E0408
        let src = r#"
async fn work(): i32 {
    yield_now().await
    42
}
async fn fetch(): i32 {
    let v = work().await
    v + 1
}
async fn deep(): i32 {
    let v = fetch().await + work().await
    v
}
fn main() { println(0) }
"#;
        let got = codes(src);
        assert!(got.contains(&"E0408"), "{got:?}");
    }

    #[test]
    fn e0408_nested_block_await_rejected() {
        // 嵌套块（while 体）内的语句位置 await 同样不能切分——与表达式
        // 中间同一条诊断：先提取到函数体顶层
        let src = r#"
async fn work(): i32 {
    let mut i = 0
    while i < 3 {
        yield_now().await
        i += 1
    }
    i
}
fn main() { println(0) }
"#;
        let got = codes(src);
        assert!(got.contains(&"E0408"), "{got:?}");
    }

    #[test]
    fn e0409_spawn_thread_body_suspends() {
        // spawn_thread / spawn_blocking 任务体没有执行器工作队列可回，
        // 真挂起无法被唤醒——直接拒绝
        let src = r#"
async fn work(): i32 {
    yield_now().await
    42
}
fn main() {
    let t = spawn_thread { work().await }
    println(t.await)
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0409"), "{got:?}");
    }

    #[test]
    fn spawn_blocking_body_may_suspend() {
        // M9（§17.5）：阻塞池有自己的队列，任务体真挂起后经
        // lx_task_resubmit 回到阻塞池续跑——不再报 E0409
        let src = r#"
async fn work(): i32 {
    yield_now().await
    42
}
fn main() {
    let b = spawn_blocking work().await
    println(b.await)
}
"#;
        let got = codes(src);
        assert!(!got.contains(&"E0409"), "{got:?}");
    }

    #[test]
    fn task_group_top_level_await_is_a_statement_position() {
        // M11（§16.3）：语句位置的 `task_group` 展平进外层状态机，组体顶层
        // 语句与函数体顶层同级——组内 `sleep(..).await` 与 `h.await` 都不报
        // E0408，且让该 fn 进挂起集合
        let ok = r#"
async fn nap(ms: i64): i64 {
    sleep(ms).await
    ms
}
async fn run(): i64 {
    task_group {
        let a = spawn nap(10).await
        let v: i64 = a.await
        sleep(20).await
        v
    }
}
fn main() {
    let h = spawn_blocking { run().await }
    println(h.await)
}
"#;
        assert!(diags_of(ok).is_empty(), "{:?}", codes(ok));
        // 组体里的控制流块仍是嵌套位置（展平只到组体顶层这一层）
        let bad = r#"
async fn nap(ms: i64): i64 {
    sleep(ms).await
    ms
}
async fn run(fl: bool): i64 {
    task_group {
        let a = spawn nap(10).await
        if fl {
            sleep(20).await
        }
        let v: i64 = a.await
        v
    }
}
fn main() {
    let h = spawn_blocking { run(true).await }
    println(h.await)
}
"#;
        assert_eq!(codes(bad), ["E0408"]);
    }

    #[test]
    fn handle_await_at_stmt_root_makes_boundary() {
        // M10（§16.3）：async fn 顶层语句位置 await 句柄 → 该 fn 进挂起集合。
        // 证据：下游把它的调用放在嵌套位置会被 E0408 拦住（sema 与 codegen
        // 的挂起源集合必须一致，否则 codegen 报 LX0251）
        let ok = r#"
async fn leaf(): i64 {
    sleep(1).await
    1
}
async fn outer(): i64 {
    let b = spawn_blocking { leaf().await }
    let v: i64 = b.await
    v
}
fn main() {
    let h = spawn_blocking { outer().await }
    println(h.await)
}
"#;
        assert!(diags_of(ok).is_empty(), "{:?}", codes(ok));
        let bad = r#"
async fn leaf(): i64 {
    sleep(1).await
    1
}
async fn outer(): i64 {
    let b = spawn_blocking { leaf().await }
    let v: i64 = b.await
    v
}
async fn nested(): i64 {
    println(outer().await)
    0
}
fn main() {
    println(0)
}
"#;
        let got = codes(bad);
        assert!(got.contains(&"E0408"), "{got:?}");
    }

    #[test]
    fn await_in_task_block_body_is_fine() {
        // M9：`spawn { … }` / `spawn_blocking { … }` 的块体就是闭包体本身
        //（parser 不再多包一层 Block），块内顶层语句位置可以切挂起点
        let src = r#"
async fn work(): i32 {
    yield_now().await
    42
}
fn main() {
    let b = spawn_blocking {
        let v = work().await
        v + 1
    }
    task_group {
        let s = spawn {
            let w = work().await
            w
        }
        println(s.await)
    }
    println(b.await)
}
"#;
        assert!(diags_of(src).is_empty(), "{:?}", codes(src));
    }

    #[test]
    fn yield_now_wrong_args() {
        let src = r#"
fn main() {
    let x = yield_now(1)
    println(0)
}
"#;
        let got = codes(src);
        assert!(got.contains(&"LX0210"), "{got:?}");
    }

    #[test]
    fn yield_now_outside_async_context_e0404() {
        // yield_now 产出 Future——非 async 上下文 await 仍被 E0404 拦
        //（M6 诊断族对内建挂起源照常工作）
        let src = r#"
fn main() {
    let v = yield_now().await
    println(v)
}
"#;
        let got = codes(src);
        assert!(got.contains(&"E0404"), "{got:?}");
    }

    // ---- §6 close 契约与 W0101 ----------------------------------------

    /// 声明了 `close(&mut self): Result<(), E>` 的类型即 `MustClose`
    const CONN: &str = "struct Conn { fd: i32 }\n\
         impl Conn {\n\
             fn close(&mut self): Result<(), str> { Result::Ok(()) }\n\
         }\n";

    #[test]
    fn must_close_without_close_warns() {
        let c = codes(&format!(
            "{CONN} fn main() {{ let a = Conn {{ fd: 1 }}; println(\"body\") }}"
        ));
        assert_eq!(c, vec!["W0101"], "未 close 应只给告警");
        // 箭头落在绑定名 `a` 上，而不是整条 `let` 关键字
        let src = format!("{CONN} fn main() {{ let a = Conn {{ fd: 1 }}; println(\"body\") }}");
        let d = diags_of(&src)
            .into_iter()
            .find(|d| d.code == "W0101")
            .unwrap();
        assert_eq!(&src[d.span.start..d.span.end], "a");
    }

    #[test]
    fn close_via_defer_or_explicit_is_quiet() {
        // `defer conn.close()`（§6.5 标准形式）与显式 close 都不应告警
        let defer_src =
            format!("{CONN} fn main() {{ let mut a = Conn {{ fd: 1 }}; defer a.close() }}");
        assert!(codes(&defer_src).is_empty(), "{:?}", codes(&defer_src));

        let explicit_src = format!(
            "{CONN} fn run(): Result<(), str> {{\n\
                 let mut a = Conn {{ fd: 1 }}\n\
                 a.close()?\n\
                 Result::Ok(())\n\
             }}\n\
             fn main() {{ match run() {{ Result::Ok(_) => println(1), Result::Err(e) => println(e) }} }}"
        );
        assert!(
            codes(&explicit_src).is_empty(),
            "{:?}",
            codes(&explicit_src)
        );
    }

    #[test]
    fn close_handover_does_not_warn() {
        // 移交给其它持有者不算「忘记 close」
        let src = format!(
            "{CONN} fn take(x: Conn) {{ println(\"took\") }}\n\
             fn main() {{ let a = Conn {{ fd: 1 }}; take(a) }}"
        );
        let c = codes(&src);
        // 只剩 `take` 的形参未收尾这一条
        assert_eq!(c, vec!["W0101"], "{c:?}");
    }

    // ---- §17.7 闭包捕获与确定析构（W0111）---------------------------

    /// 用户声明了 `drop()` 的类型：捕获后存储归 GC、析构不再发生
    const RES: &str = "struct Res { id: i32 }\n\
         impl Res {\n\
             fn drop() { println(self.id) }\n\
         }\n";

    #[test]
    fn captured_binding_with_drop_warns_w0111() {
        let c = codes(&format!(
            "{RES} fn main() {{\n                 let r = Res {{ id: 1 }}\n\
                 let g = () => r.id\n\
                 println(g())\n\
             }}"
        ));
        assert_eq!(c, vec!["W0111"], "{c:?}");
    }

    #[test]
    fn w0111_span_points_at_binding_and_param_names() {
        let src = format!(
            "{RES} fn main() {{\n    let r = Res {{ id: 1 }}\n    let g = () => r.id\n    println(g())\n}}"
        );
        let d = diags_of(&src)
            .into_iter()
            .find(|d| d.code == "W0111")
            .unwrap();
        assert_eq!(&src[d.span.start..d.span.end], "r");

        let src = format!(
            "{RES} fn take(r: Res) {{\n    let g = () => r.id\n    println(g())\n}}\nfn main() {{ take(Res {{ id: 2 }}) }}"
        );
        let d = diags_of(&src)
            .into_iter()
            .find(|d| d.code == "W0111")
            .unwrap();
        assert_eq!(&src[d.span.start..d.span.end], "r");
    }

    #[test]
    fn uncaptured_binding_does_not_warn() {
        let c = codes(&format!(
            "{RES} fn main() {{ let r = Res {{ id: 1 }}; println(r.id) }}"
        ));
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn capturing_only_the_field_keeps_deterministic_drop() {
        let c = codes(&format!(
            "{RES} fn main() {{\n                 let r = Res {{ id: 1 }}\n\
                 let id = r.id\n\
                 let g = () => id\n\
                 println(g())\n\
             }}"
        ));
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn captured_parameter_with_drop_warns_w0111() {
        let c = codes(&format!(
            "{RES} fn take(r: Res) {{\n                 let g = () => r.id\n\
                 println(g())\n\
             }}\n\
             fn main() {{ take(Res {{ id: 2 }}) }}"
        ));
        assert_eq!(c, vec!["W0111"], "{c:?}");
    }

    #[test]
    fn captured_value_without_drop_is_quiet() {
        let c = codes(
            "fn main() {\n    let msg = \"hi\"\n    let n = 1\n    let g = () => n\n    println(msg)\n    println(g())\n}",
        );
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn captured_must_close_reports_w0101_only() {
        let src = format!(
            "{CONN} fn main() {{\n                 let a = Conn {{ fd: 1 }}\n\
                 let g = () => a.fd\n\
                 println(g())\n\
             }}"
        );
        let c = codes(&src);
        assert_eq!(c, vec!["W0101"], "{c:?}");
    }

    #[test]
    fn defer_capture_then_move_is_e0310() {
        let c = codes(&format!(
            "{CONN} fn main() {{\n\
                 let mut a = Conn {{ fd: 1 }}\n\
                 defer a.close()\n\
                 let b = a\n\
                 println(b.fd)\n\
             }}"
        ));
        assert!(c.contains(&"E0310"), "{c:?}");
    }

    #[test]
    fn defer_accepts_result_returning_call() {
        // §6.5：脱糖为 `if let Err(e) = … { record_cleanup_error(e) }`
        let c = codes(&format!(
            "{CONN} fn main() {{ let mut a = Conn {{ fd: 1 }}; defer a.close() }}"
        ));
        assert!(!c.contains(&"LX0211"), "{c:?}");
    }

    #[test]
    fn close_must_not_call_own_drop() {
        // §6.1：close 内调用自身 drop 会让 drop 再跑一次
        let c = codes(
            "struct C { n: i32 }\n\
             impl C {\n\
                 fn close(&mut self): Result<(), str> {\n\
                     self.drop()\n\
                     Result::Ok(())\n\
                 }\n\
                 fn drop() { println(1) }\n\
             }\n\
             fn main() { println(1) }",
        );
        assert!(c.contains(&"LX0215"), "{c:?}");
    }

    #[test]
    fn close_signature_is_checked() {
        // 取 `&self` 无法推进状态机
        let by_ref = codes(
            "struct C { n: i32 }\n\
             impl C { fn close(&self): Result<(), str> { Result::Ok(()) } }\n\
             fn main() { println(1) }",
        );
        assert!(by_ref.contains(&"LX0215"), "{by_ref:?}");

        // 不返回 Result 就无法上报可重试失败
        let no_result = codes(
            "struct C { n: i32 }\n\
             impl C { fn close(&mut self): i32 { 0 } }\n\
             fn main() { println(1) }",
        );
        assert!(no_result.contains(&"LX0215"), "{no_result:?}");

        // 合规签名不报 LX0215
        let ok = codes(&format!("{CONN} fn main() {{ println(1) }}"));
        assert!(!ok.contains(&"LX0215"), "{ok:?}");
    }

    #[test]
    fn drop_body_rejects_borrow_escape() {
        // §7.4：从 self 派生的借用不得作为返回值逃逸
        let ret = codes(
            "struct L { n: i32 }\n\
             struct S { l: L }\n\
             impl S { fn drop() { return &self.l } }\n\
             fn main() { }",
        );
        assert!(ret.contains(&"E0302"), "{ret:?}");

        // 存进自身字段：等于自引用
        let into_field = codes(
            "struct L { n: i32 }\n\
             struct S { l: L, cached: &L }\n\
             impl S { fn drop() { self.cached = &self.l } }\n\
             fn main() { }",
        );
        assert!(into_field.contains(&"E0302"), "{into_field:?}");

        // 交给容器：寿命会超出本次调用
        let into_vec = codes(
            "struct L { n: i32 }\n\
             struct S { l: L, refs: Vec<&L> }\n\
             impl S { fn drop() { self.refs.push(&self.l) } }\n\
             fn main() { }",
        );
        assert!(into_vec.contains(&"E0302"), "{into_vec:?}");
    }

    #[test]
    fn drop_body_allows_stack_local_borrow() {
        // §7.4 允许：本调用栈内传递、构造临时值
        let c = codes(
            "struct L { n: i32 }\n\
             struct S { l: L }\n\
             fn use_ref(l: &L) { println(l.n) }\n\
             impl S { fn drop() { let r = &self.l; use_ref(r); println(r.n) } }\n\
             fn main() { }",
        );
        assert!(!c.contains(&"E0302"), "{c:?}");
    }

    // ---- §8 分析与代码生成 ----------------------------------------------

    #[test]
    fn drop_body_use_after_move_reports_e0301() {
        // §7.2 / §8.5：`self.inner` 已 move 成局部量，再读字段报 E0301
        let c = codes(
            "struct Inner { v: i32 }\n\
             struct Outer { inner: Inner, id: i32 }\n\
             impl Inner { fn drop() { println(self.v) } }\n\
             impl Outer { fn drop() { let i = self.inner; println(self.inner.v); println(i.v) } }\n\
             fn main() { let o = Outer { inner: Inner { v: 1 }, id: 2 }; println(o.id) }",
        );
        assert!(c.contains(&"E0301"), "{c:?}");
        // 同一个位置不该同时报核心语言的 LX0201
        assert!(!c.contains(&"LX0201"), "{c:?}");
    }

    #[test]
    fn drop_body_double_move_reports_e0301() {
        let c = codes(
            "struct Inner { v: i32 }\n\
             struct Outer { inner: Inner }\n\
             impl Inner { fn drop() { println(self.v) } }\n\
             impl Outer { fn drop() { let i = self.inner; let j = self.inner; println(i.v); println(j.v) } }\n\
             fn main() { }",
        );
        assert_eq!(c, vec!["E0301"], "{c:?}");
    }

    #[test]
    fn drop_body_move_field_is_allowed() {
        // §7.1：move 出字段本身是合法通道，不能报「从借用移出」
        let c = codes(
            "struct Inner { v: i32 }\n\
             struct Outer { inner: Inner }\n\
             impl Inner { fn drop() { println(self.v) } }\n\
             impl Outer { fn drop() { let i = self.inner; println(i.v) } }\n\
             fn main() { }",
        );
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn method_field_read_does_not_move_self() {
        // `self.x` 只是字段读，不能把 `&mut self` 记成整体 move
        let c = codes(
            "struct P { x: f64 }\n\
             impl P { fn bump(&mut self) { self.x += 1.0 } }\n\
             fn main() { let mut p = P { x: 0.0 }; p.bump(); print(p.x) }",
        );
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn manual_drop_call_reports_e0212() {
        // §3.3：手动析构会与作用域退出的自动释放撞车
        let c = codes(
            "struct R { n: i32 }\n\
             impl R { fn drop() { println(self.n) } }\n\
             fn main() { let mut r = R { n: 1 }; r.drop() }",
        );
        assert_eq!(c, vec!["E0212"], "{c:?}");
    }

    #[test]
    fn builtin_arg_reads_moved_field() {
        // 内建 println 的实参只读不移动，但仍是「使用」，移出后要报
        let c = codes(
            "struct Inner { v: i32 }\n\
             struct Outer { inner: Inner, id: i32 }\n\
             fn main() {\n\
                 let o = Outer { inner: Inner { v: 1 }, id: 2 }\n\
                 let i = o.inner\n\
                 println(o.inner.v)\n\
                 println(i.v)\n\
             }",
        );
        assert_eq!(c, vec!["LX0201"], "{c:?}");
    }

    // ---- Impl 键设计 v1：三态键判据单测 ----

    fn named_inst(name: &str, args: Vec<Ty>) -> Ty {
        Ty::Named {
            name: name.into(),
            args,
        }
    }

    #[test]
    fn impl_key_three_states() {
        use super::{FloatTy, IntTy, impl_key};
        // 内建 / 无实参具名 → 裸名
        assert_eq!(impl_key(&Ty::Str).as_deref(), Some("str"));
        assert_eq!(
            impl_key(&named_inst("Pair", vec![])).as_deref(),
            Some("Pair")
        );
        // 具体实例 → 指纹（isize 与 i64 同 mangle，v1 既有口径）
        assert_eq!(
            impl_key(&named_inst("Pair", vec![Ty::Int(IntTy::I64)])).as_deref(),
            Some("Pair__i64")
        );
        assert_eq!(
            impl_key(&named_inst("Pair", vec![Ty::Float(FloatTy::F64)])).as_deref(),
            Some("Pair__f64")
        );
        assert_eq!(
            impl_key(&named_inst("Pair", vec![Ty::Int(IntTy::Isize)])).as_deref(),
            Some("Pair__i64")
        );
        // 内建容器具体实例 → 指纹（Vec__s / Map__i64__b）
        assert_eq!(
            impl_key(&named_inst("Vec", vec![Ty::Str])).as_deref(),
            Some("Vec__s")
        );
        assert_eq!(
            impl_key(&named_inst("Map", vec![Ty::Int(IntTy::I64), Ty::Bool])).as_deref(),
            Some("Map__i64__b")
        );
        // open-args（`Vec<T>` / `Map<K, V>`）→ 裸名
        assert_eq!(
            impl_key(&named_inst("Vec", vec![Ty::Param("T".into())])).as_deref(),
            Some("Vec")
        );
        assert_eq!(
            impl_key(&named_inst(
                "Map",
                vec![Ty::Param("K".into()), Ty::Param("V".into())]
            ))
            .as_deref(),
            Some("Map")
        );
        // 嵌套具体实例 → 指纹递归（Pair<Vec<i32>> → Pair__vci64）
        assert_eq!(
            impl_key(&named_inst(
                "Pair",
                vec![named_inst("Vec", vec![Ty::Int(IntTy::I32)])]
            ))
            .as_deref(),
            Some("Pair__vci32")
        );
    }
}

/// FFI 符号名合法性：非空、首字符字母/下划线、其余字母数字/下划线。
fn is_c_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// FFI 借用字符串视图：`str` 值或 `&str` 引用。
fn is_str_view(t: &Ty) -> bool {
    matches!(t, Ty::Str) || matches!(t, Ty::Ref { inner, .. } if matches!(**inner, Ty::Str))
}

/// P12 白名单字段类型：标量或标量的定长数组（不允许嵌套 struct/引用/容器）。

/// 诊断里给人看的形参名（没写名字就报序号）。
fn type_name_hint(params: &[Param], i: usize) -> String {
    params
        .iter()
        .filter(|p| p.self_kind.is_none())
        .nth(i)
        .and_then(|p| p.name.clone())
        .unwrap_or_else(|| format!("#{}", i + 1))
}

/// 校验去掉下划线后的数字文本是否是合法 JSON number（RFC 8259）。
fn json_number_syntax(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && b[i] == b'-' {
        i += 1;
    }
    if i >= b.len() {
        return false;
    }
    if b[i] == b'0' {
        i += 1;
        if i < b.len() && b[i].is_ascii_digit() {
            return false;
        }
    } else if b[i].is_ascii_digit() {
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    } else {
        return false;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        if i >= b.len() || !b[i].is_ascii_digit() {
            return false;
        }
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < b.len() && matches!(b[i], b'e' | b'E') {
        i += 1;
        if i < b.len() && matches!(b[i], b'+' | b'-') {
            i += 1;
        }
        if i >= b.len() || !b[i].is_ascii_digit() {
            return false;
        }
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    i == b.len()
}
