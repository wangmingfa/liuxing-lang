//! M3.4：从 AST 直接生成 C99。
//!
//! 覆盖（第一阶段 + 第二阶段）：
//! - 顶层 `fn`；参数/返回类型：标量、`str`、struct、`&T`（含 `&self`）、定长数组
//! - struct 定义、结构体字面量、字段读写（含通过 `&T` 的 `->` 访问）
//! - `impl Type` 的固有方法（`self` / `&self` / `&mut self`），`x.m()` 转 `Type_m(&v_x, …)`
//! - 数组字面量、下标、`len`；`for i in a..b`
//! - 语句：let / 赋值与复合赋值 / return / if / while / loop / break / continue / 块 / for-range
//! - 表达式：字面量、算术比较逻辑位运算、一元 `-`/`!`、`&`/`&mut`/`*`、`as` 数值转换、调用
//! - 内建：`print` / `panic` / `assert`
//!
//! M3.5：泛型函数在调用点推断具体类型并单态化；泛型 struct 按实参生成独立 typedef（M3.6）；trait impl 方法体生成，`print` 走 Display 的 to_string。
//! v0 其余未覆盖项（`Result` 方法族等）报 LX0250/LX0251。

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

use crate::ast::*;
use crate::diagnostics::{Diag, Span};

/// M10：句柄 `.await` 的伪挂起源标记（不是合法标识符，不会和函数名撞）。
/// 只用来把「顶层语句位置 await 了句柄」这件事带进传染不动点。
const HANDLE_AWAIT_ORIGIN: &str = "lx@handle-await";

/// M8：内建挂起源名单（与 sema、手册一致）。
fn is_suspend_origin(name: &str) -> bool {
    matches!(name, "yield_now" | "sleep" | "with_timeout" | "race") || name == HANDLE_AWAIT_ORIGIN
}

#[derive(Clone, PartialEq, Debug)]
enum CTy {
    /// 8 位有符号：`i8` 落地成真正的 `int8_t`
    I8,
    /// 16 位有符号：`i16` 落地成真正的 `int16_t`
    I16,
    I32,
    /// 8 位无符号：`u8` 落地成真正的 `uint8_t`
    U8,
    /// 16 位无符号：`u16` 落地成真正的 `uint16_t`
    U16,
    /// 32 位无符号：`u32` 落地成真正的 `uint32_t`
    U32,
    I64,
    /// 64 位有符号与 64 位无符号的落地类型
    ///
    /// `usize`/`isize` 的逻辑变体：C 侧与 `I64` 同型（`int64_t`，v0 只支持 64 位目标）。
    /// 它们单独存在，只为给 `impl isize` / `impl usize` 一个独立的表键；
    /// C 类型映射、算术提升、格式化、溢出口径全部跟 `I64` 一致（见 `wide_int_union`），
    /// 所以带它们生成的 C 与改前逐字相同。
    Isize,
    Usize,
    U64,
    F64,
    Bool,
    Char,
    Str,
    Unit,
    Named(String),
    Ref(Box<CTy>, bool), // (inner, mutable)
    /// FFI 不透明指针/句柄（FFI 稿 P8）：C 侧统一 `void*`；内参只用于 mangling/显示
    Ptr(Box<CTy>),
    Array(Box<CTy>, Option<usize>), // elem, len
    Closure {
        params: Vec<CTy>,
        ret: Box<CTy>,
    },
    /// 动态数组句柄：`lx_vec_<elem>`
    Vec(Box<CTy>),
    /// 切片胖指针：`lx_slice_<elem>`
    Slice(Box<CTy>),
    /// 哈希表句柄：`lx_map_<key>_<val>`（Set 复用同一句柄，值恒为 bool）
    Map(Box<CTy>, Box<CTy>),
    /// 元组：按元素类型单态化成 `lx_tup_<mangle...>`
    Tuple(Vec<CTy>),
    /// §17.4 spawn_thread 的句柄：`lx_thread_handle *`，内参是结果类型
    ThreadHandle(Box<CTy>),
    /// §17.3 spawn 的句柄：`lx_task_handle *`（malloc 的纯 C 结构，不进 GC 堆；
    /// 工作池任务可被 work stealing 搬移），内参是结果类型
    TaskHandle(Box<CTy>),
    /// §16.2 匿名 Future：GC 对象 `lx_future`（fn + env + 内联结果槽），
    /// 内参是 Output 类型。构造不执行，await 同步跑完（决定 B 偏差），
    /// 不 await 丢弃 = GC 直接回收（不执行函数体）
    Future(Box<CTy>),
}

/// C11：GC 作用域标记的清理条目。它借 defer 机制在每条出口上还原根栈，
/// 但不算"用户写了 defer"，否则所有 return 都会被迫走临时值路径。
const GC_POP: &str = "lx_gc_scope_pop()";

/// Unicode 简单大小写映射表（1:1 的压缩区间），`to_upper` / `to_lower` 用。
/// 数据文件由 UnicodeData 生成，单独存放便于 diff；未被引用时编译器会整段丢掉。
const CASE_TABLES: &str = include_str!("unicode_case_tbl.c.in");

/// typedef 输出项（按依赖排序）
#[derive(Clone, Debug)]
enum TdItem {
    Struct(String),
    Tuple(Vec<CTy>),
    Enum(String),
}

impl CTy {
    /// 作为类型名（标量、struct、指针）
    fn c(&self) -> String {
        match self {
            CTy::I8 => "int8_t".into(),
            CTy::I16 => "int16_t".into(),
            CTy::I32 => "int32_t".into(),
            CTy::U8 => "uint8_t".into(),
            CTy::U16 => "uint16_t".into(),
            CTy::U32 => "uint32_t".into(),
            CTy::I64 => "int64_t".into(),
            CTy::U64 => "uint64_t".into(),
            // `usize` 真无符号（uint64_t）；`isize` 仍与 `i64` 同 C 类型
            CTy::Isize => "int64_t".into(),
            CTy::Usize => "uint64_t".into(),
            CTy::F64 => "double".into(),
            CTy::Bool => "bool".into(),
            // `char` 是 Unicode 标量值：落 `uint32_t`，不再是 C 的 8 位 `char`
            CTy::Char => "uint32_t".into(),
            CTy::Str => "lx_str".into(),
            CTy::Unit => "void".into(),
            CTy::Named(n) => n.clone(),
            CTy::Ref(inner, mutable) => {
                let q = if *mutable { "" } else { "const " };
                format!("{q}{} *", inner.c())
            }
            CTy::Ptr(_) => "void *".into(),
            CTy::Array(elem, _) => elem.c(),
            CTy::Closure { .. } => "lx_closure".into(),
            CTy::Vec(elem) => format!("lx_vec_{}", mangle_ty(elem)),
            CTy::Slice(elem) => format!("lx_slice_{}", mangle_ty(elem)),
            CTy::Map(k, v) => format!("lx_map_{}_{}", mangle_ty(k), mangle_ty(v)),
            CTy::Tuple(items) => tuple_name(items),
            CTy::ThreadHandle(_) => "lx_thread_handle *".into(),
            CTy::TaskHandle(_) => "lx_task_handle *".into(),
            CTy::Future(_) => "lx_future *".into(),
        }
    }

    /// 作为「存储位置」的类型名：C 里没有 `void` 变量/字段，`()` 统一落成
    /// 1 字节占位。`Result<(), CloseError>`（§6.1 的 `close` 签名）依赖它。
    fn c_slot(&self) -> String {
        if *self == CTy::Unit {
            "unsigned char".into()
        } else {
            self.c()
        }
    }

    fn is_num(&self) -> bool {
        matches!(
            self,
            CTy::I8
                | CTy::I16
                | CTy::I32
                | CTy::I64
                | CTy::U8
                | CTy::U16
                | CTy::U32
                | CTy::U64
                | CTy::Isize
                | CTy::Usize
                | CTy::F64
        )
    }

    fn is_int(&self) -> bool {
        matches!(
            self,
            CTy::I8
                | CTy::I16
                | CTy::I32
                | CTy::I64
                | CTy::Isize
                | CTy::Usize
                | CTy::U8
                | CTy::U16
                | CTy::U32
                | CTy::U64
        )
    }

    /// 窄整数（宽度 < 32 位）：C 里参与算术会被整型提升成 `int`，
    /// 所以「结果回落到本类型」的每个位置都要显式截断，否则宽度是假的。
    fn is_narrow_int(&self) -> bool {
        matches!(self, CTy::I8 | CTy::I16 | CTy::U8 | CTy::U16)
    }

    fn deref(&self) -> CTy {
        match self {
            CTy::Ref(inner, _) => (**inner).clone(),
            other => other.clone(),
        }
    }

    fn named(&self) -> Option<&str> {
        match self {
            CTy::Named(n) => Some(n),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct EnumDef {
    variants: Vec<VariantDef>,
}

#[derive(Clone)]
struct VariantDef {
    name: String,
    tuple: Vec<CTy>,
    named: Vec<(String, CTy)>,
}

#[derive(Clone)]
struct FnSig {
    params: Vec<CTy>,
    ret: CTy,
}

/// `extern fn` 的形参 ABI 方式（与 sema 的 FfiKind 对应；从 `#[ffi(...)]` 重算）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExternKind {
    /// 标量 / 纯标量 struct：按值直接传
    Value,
    /// `borrow` 的 `str`/`&str`：展开为 `const char*, int64_t` + 调用前 `lx_gc_keep`
    BorrowStr,
    /// `borrow` 的 `Ptr<T>`：按值传，不移动
    BorrowPtr,
    /// `owned` 的 `Ptr<T>`：按值传，所有权移交 C 侧
    OwnedPtr,
}

/// 一条 `extern fn` 的代码生成元数据。
#[derive(Clone, Debug)]
struct ExternSig {
    symbol: String,
    kinds: Vec<ExternKind>,
    params: Vec<CTy>,
    ret: CTy,
}

/// M7：状态机生成上下文。`sm` 为 Some 时，`declare_slot` 把局部量提升进
/// env 结构（`e->v_*` 字段），语句级挂起点切成 `switch(e->_state)` 的 case。
struct SmCtx {
    /// env 结构名（typedef 在 poll 函数前输出）
    env_name: String,
    /// 提升字段（slot C 名 → 类型）；参数打包与 `_state`、`_pK` 槽也在其中
    fields: Vec<(String, CTy)>,
    /// 已分配的内层 future 引用槽数
    p_slots: usize,
}

/// M7：收集 expr 里全部 `await` 的内层 callee 名（直接 `Path` 调用才认；
/// fn 值调用拿不到名字，保守按非挂起处理——与 sema 的口径一致）。
fn collect_suspend_edges(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Await { base } => {
            if let ExprKind::Call { callee, .. } = &base.kind {
                if let ExprKind::Path(p) = &callee.kind {
                    if p.len() == 1 {
                        out.push(p[0].clone());
                    }
                }
            }
            collect_suspend_edges(base, out);
        }
        ExprKind::Unary { expr, .. } => collect_suspend_edges(expr, out),
        ExprKind::Binary { lhs, rhs, .. } => {
            collect_suspend_edges(lhs, out);
            collect_suspend_edges(rhs, out);
        }
        ExprKind::Call { callee, args } => {
            collect_suspend_edges(callee, out);
            for a in args {
                collect_suspend_edges(a, out);
            }
        }
        ExprKind::Index { base, index } => {
            collect_suspend_edges(base, out);
            collect_suspend_edges(index, out);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            collect_suspend_edges(base, out);
            if let Some(x) = lo {
                collect_suspend_edges(x, out);
            }
            if let Some(x) = hi {
                collect_suspend_edges(x, out);
            }
        }
        ExprKind::Field { base, .. } => collect_suspend_edges(base, out),
        ExprKind::Try(x) | ExprKind::Group(x) => collect_suspend_edges(x, out),
        ExprKind::Cast { expr, .. } => collect_suspend_edges(expr, out),
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for x in items {
                collect_suspend_edges(x, out);
            }
        }
        ExprKind::ArrayRepeat { elem, count } => {
            collect_suspend_edges(elem, out);
            collect_suspend_edges(count, out);
        }
        ExprKind::Block(b) | ExprKind::Loop(b) => collect_suspend_block(b, out),
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            collect_suspend_edges(cond, out);
            collect_suspend_block(then_block, out);
            if let Some(x) = else_ {
                collect_suspend_edges(x, out);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            collect_suspend_edges(scrutinee, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_suspend_edges(g, out);
                }
                collect_suspend_edges(&arm.body, out);
            }
        }
        ExprKind::Closure { body, .. } => match body {
            ClosureBody::Expr(x) => collect_suspend_edges(x, out),
            ClosureBody::Block(b) => collect_suspend_block(b, out),
        },
        ExprKind::SpawnThread { body }
        | ExprKind::Spawn { body }
        | ExprKind::SpawnBlocking { body } => {
            collect_suspend_edges(body, out);
        }
        ExprKind::TaskGroup { body } => collect_suspend_block(body, out),
        ExprKind::StructLit { fields, rest, .. } => {
            for f in fields {
                if let Some(v) = &f.value {
                    collect_suspend_edges(v, out);
                }
            }
            if let Some(r) = rest {
                collect_suspend_edges(r, out);
            }
        }
        ExprKind::Range { lo, hi, .. } => {
            if let Some(x) = lo {
                collect_suspend_edges(x, out);
            }
            if let Some(x) = hi {
                collect_suspend_edges(x, out);
            }
        }
        _ => {}
    }
}

fn collect_suspend_block(b: &Block, out: &mut Vec<String>) {
    collect_suspend_stmts(&b.stmts, out);
}

fn collect_suspend_stmts(stmts: &[Stmt], out: &mut Vec<String>) {
    for st in stmts {
        match &st.kind {
            StmtKind::Let { init, .. } => collect_suspend_edges(init, out),
            StmtKind::Defer(e) | StmtKind::ErrDefer(e) => collect_suspend_edges(e, out),
            StmtKind::Assign { place, value, .. } => {
                collect_suspend_edges(place, out);
                collect_suspend_edges(value, out);
            }
            StmtKind::Return(Some(e)) | StmtKind::Break(Some(e)) => collect_suspend_edges(e, out),
            StmtKind::While { cond, body } => {
                collect_suspend_edges(cond, out);
                collect_suspend_block(body, out);
            }
            StmtKind::Loop(body) => collect_suspend_block(body, out),
            StmtKind::For {
                pat: _, iter, body, ..
            } => {
                collect_suspend_edges(iter, out);
                collect_suspend_block(body, out);
            }
            StmtKind::Expr { expr, .. } => collect_suspend_edges(expr, out),
            _ => {}
        }
    }
}

/// M10（§16.3）：顶层语句里的句柄 `.await`。形态判据：base 不是「单段 Path
/// 的直接调用」——那一定是 async fn 调用 / 挂起源内建 / 组合子，剩下的
/// `h.await`（局部句柄）与「局部 Future 的 await」都落到这里；后者在状态机体
/// 里仍走同步等待，不影响语义（详见 gen_sm_boundary）。
fn is_handle_await_init(init: &Expr) -> bool {
    let ExprKind::Await { base } = &init.kind else {
        return false;
    };
    !matches!(&base.kind, ExprKind::Call { callee, .. }
        if matches!(&callee.kind, ExprKind::Path(p) if p.len() == 1))
}

/// M10：把句柄挂起源记进 async fn 的 await 边（只看函数体顶层语句）。
/// 嵌套块里的句柄 await 仍是同步阻塞等待（v0 边界，手册 §17.16），不传染。
fn collect_handle_await_stmts(stmts: &[Stmt], out: &mut Vec<String>) {
    for st in stmts {
        // 语句位置的 `task_group` 会展平进外层状态机，组体顶层语句与函数体
        // 顶层同级（`let` 绑定的组不展平，仍按嵌套处理）
        if let StmtKind::Expr { expr, .. } = &st.kind
            && let ExprKind::TaskGroup { body } = &expr.kind
        {
            collect_handle_await_stmts(&body.stmts, out);
            continue;
        }
        let init = match &st.kind {
            StmtKind::Let { init, .. } => init,
            StmtKind::Expr { expr, .. } => expr,
            _ => continue,
        };
        if is_handle_await_init(init) {
            out.push(HANDLE_AWAIT_ORIGIN.to_string());
        }
    }
}

#[derive(Clone)]
struct MethodSig {
    /// `self` 的 C 类型名（用户类型是类型名，内建类型是 `lx_str` 这类）
    self_ty: String,
    /// C 符号前缀：普通方法 `{sym}_{name}`；内建 impl 是 `lx_impl_{内建名}`，
    /// 避免和运行期 helper（`lx_str_len` 之类）撞名。
    sym: String,
    /// 声明位置（拼接后源码偏移）。core 的方法被用户同名 impl 覆盖后，
    /// 只有后者该生成函数体，否则两份同名 C 函数会重复定义。
    decl: usize,
    self_kind: SelfKind,
    params: Vec<CTy>,
    ret: CTy,
}

/// 能写 `impl` 的内建类型。窄整数（`i8`/`i16`/`u8`/`u16`）各有独立的 `CTy`，
/// 注册键与调用点反推出来的键一一对应，可以直接放开。
///
/// `isize`/`usize` 走的是「逻辑变体」路线（见 `CTy::Isize`）：它们在 `CTy` 里有独立
/// 身份，但 `c()` / `mangle_ty` / 算术提升 / 格式化全部落回 `int64_t`，与 `i64` 的
/// C 文本逐字相同；独立身份只用来当 impl 表键，所以 `impl isize` 与 `impl i64`
/// 各登记各的，不会互抢。
fn builtin_impl_cty(name: &str) -> Option<CTy> {
    match name {
        "str" => Some(CTy::Str),
        "char" => Some(CTy::Char),
        "bool" => Some(CTy::Bool),
        "i32" => Some(CTy::I32),
        "i64" => Some(CTy::I64),
        "u64" => Some(CTy::U64),
        // 逻辑变体：C 侧同 `i64`，表键不同
        "isize" => Some(CTy::Isize),
        "usize" => Some(CTy::Usize),
        "u32" => Some(CTy::U32),
        "i8" => Some(CTy::I8),
        "i16" => Some(CTy::I16),
        "u8" => Some(CTy::U8),
        "u16" => Some(CTy::U16),
        "f64" => Some(CTy::F64),
        _ => None,
    }
}

/// 调用点用：从接收者的 C 类型反推 `impl` 表键，必须和 `builtin_impl_cty` 对称。
fn builtin_impl_key_cty(c: &CTy) -> Option<&'static str> {
    match c {
        CTy::Str => Some("str"),
        CTy::Char => Some("char"),
        CTy::Bool => Some("bool"),
        CTy::I32 => Some("i32"),
        CTy::I64 => Some("i64"),
        CTy::Isize => Some("isize"),
        CTy::Usize => Some("usize"),
        CTy::U64 => Some("u64"),
        CTy::U32 => Some("u32"),
        CTy::I8 => Some("i8"),
        CTy::I16 => Some("i16"),
        CTy::U8 => Some("u8"),
        CTy::U16 => Some("u16"),
        CTy::F64 => Some("f64"),
        _ => None,
    }
}

/// 一个待析构的局部量（规范 §4.2：形参与局部量共用同一条逆序链）。
#[derive(Clone)]
struct LocalDrop {
    /// 源码名，供 moved-out 标记定位
    name: String,
    /// C 侧左值表达式（捕获提升的变量是 `(*_cell_x)`）
    slot: String,
    ty: CTy,
    /// 已移出的字段路径（`[]` 视为整体移出）
    moved: Vec<Vec<String>>,
    whole: bool,
    /// ② §5.4：状态机里局部量落在 env 上，各 case 共用一条清理计划，
    /// 所以要靠 `_state` 判定“这个 case 真的跑过了”，否则展开会跑未初始化的析构。
    guard: Option<String>,
}

/// §9.3 站点表的一项：静态分配、可 `memcpy`，运行时只存编号。
///
/// `path` 是字段路径（`""` 表示整个值，其余形如 `a.b`、`[0]`、`a[2].b`），
/// `note` 记录这条站点是哪类清理动作（release / drop / defer / close / arm）。
#[derive(Clone)]
struct Site {
    /// 源码字节偏移，渲染成 `文件:行` 才算完（见 `render_site_table`）
    span: usize,
    ty: String,
    path: String,
    note: &'static str,
}

/// 一条 defer 清理动作：待发射的 C 语句 + 登记时的站点编号（§6.5、§9.3）。
#[derive(Clone)]
struct DeferItem {
    site: u16,
    text: String,
    /// `errdefer`（错误路径设计稿 §5）：只在 `?` 早退与 panic 展开时执行，
    /// 正常块尾 / `return` / `break` / `continue` 一律跳过
    is_error: bool,
}

/// 一条已带站点编号的清理语句：编号由发射点决定，外层只负责套保护边界
struct DropLine {
    site: u16,
    text: String,
}

pub struct Codegen {
    structs: HashMap<String, Vec<(String, CTy)>>,
    enums: HashMap<String, EnumDef>,
    struct_order: Vec<String>,
    /// `impl Ord for P {}` 的目标（C 类型名）。比较函数按字段字典序生成，
    /// `<`/`<=`/`>`/`>=`/`==`/`!=` 在 Named 类型上落到 `lx_ord_<P>`。
    ord_types: std::collections::HashSet<String>,
    fns: HashMap<String, FnSig>,
    fn_order: Vec<String>,
    /// `extern fn`（扁平化后的 lx 名 → ABI 元数据）；不进 lx 原型/定义发射
    externs: HashMap<String, ExternSig>,
    /// 已发射的 C 声明（按符号名去重，P13）：符号 → 声明文本
    extern_decls: BTreeMap<String, String>,
    /// §16.2：async fn 名单——调用产出匿名 Future（构造不执行）
    async_fns: std::collections::HashSet<String>,
    /// M7：真挂起 async fn 名单——await 链可达 `yield_now` 的 fn，按 poll
    /// 状态机形态编译（`lx_{name}_poll`）；其余 async fn 保持 M6 形态
    suspending_fns: std::collections::HashSet<String>,
    /// M7：状态机生成上下文（Some = 当前函数按 poll 状态机编译，let 提升
    /// 进 env 结构；None = 普通栈形态）
    sm: Option<SmCtx>,
    /// M7：已生成的 poll 信息（fn 名 → 源码 + p 槽数），调用点构造 env 用。
    /// BTreeMap：发射顺序按键字典序，保证同一份源码两次生成的 C 产物逐字节一致
    /// （HashMap 迭代序随随机种子变化，是此前产物 md5 不稳定的根因）。
    poll_cache: BTreeMap<String, (String, usize)>,
    /// M8：`with_timeout` / `race` 的站点级 poll 函数——每个调用点一份（结果
    /// 类型不同，不能共用），生成后攒在这里，与 poll_cache 同一段发射。
    timer_polls: Vec<String>,
    /// `with_timeout` 站点的自增序号（`lx_wtpoll_N` / `lx_racepoll_N`）
    wt_seq: u32,
    /// 函数式更新 `T { ..base, f: v }` 的临时变量序号（`_r{n}` / `_b{n}`）
    rest_seq: usize,
    /// M7：gen_async_poll 过程中记录的 p 槽数（生成完毕后并入 poll_cache）
    poll_slots: HashMap<String, usize>,
    methods: HashMap<(String, String), MethodSig>,
    generic_fns: HashMap<String, FnDecl>,
    generic_structs: HashMap<String, StructDecl>,
    generic_enums: HashMap<String, EnumDecl>,
    generic_methods: HashMap<(String, String), (Vec<String>, FnDecl)>,
    /// 普通 impl 目标（`impl Holder` / `impl str`）上自带泛型参数的方法。
    /// 目标没有类型参数，方法自己的泛型只能等调用点推断，再单态化成
    /// `Holder__i32_wrap` 这样的名字（键 + 接收者 C 类型）。
    generic_methods_plain: HashMap<(String, String), (CTy, FnDecl)>,
    /// trait 默认方法：trait 名 -> 方法名 -> 由默认体合成的 FnDecl。
    /// impl 缺省该方法时，按本类型回落一份方法体。
    trait_defaults: HashMap<String, HashMap<String, FnDecl>>,
    /// 回落方法的发射清单：(impl 键, C 符号, 接收者类型, 合成声明, 本 impl 的关联类型绑定)，
    /// 供函数体段统一生成。绑定随条目携带：回落体延后发射时 `assoc_cty` 已恢复，
    /// 发射体方法前要按这条绑定重新挂回，`Self::Item` 投影才能回落。
    fallback_methods: Vec<(String, String, CTy, FnDecl, HashMap<String, CTy>)>,
    inst_base: HashMap<String, String>,
    inst_args: HashMap<String, Vec<CTy>>,
    enum_order: Vec<String>,
    /// 已声明的非泛型枚举名字（struct 字段可能在枚举实体收集前引用它们）
    enum_decls: std::collections::HashSet<String>,
    /// 已声明的非泛型 struct 名字（同理，也支持 `Vec<Node>` 这种自引用字段）
    struct_decls: std::collections::HashSet<String>,
    instantiated: std::collections::HashSet<String>,
    mono_bodies: Vec<String>,
    subst: HashMap<String, CTy>,
    /// 当前 impl 块的关联类型绑定：关联类型名 -> 具体 CTy。`Self::Item` 按此回落。
    assoc_cty: HashMap<String, CTy>,
    /// trait 关联类型默认绑定：trait 名 -> 关联类型名 -> 默认类型。impl 省略绑定时回落。
    trait_assoc_defaults: HashMap<String, HashMap<String, Type>>,
    out: String,
    lambdas: Vec<(String, String, String)>,
    closure_types: Vec<String>,
    /// C11：根区间标记的编号，避免嵌套作用域变量名冲突
    gc_id: usize,
    vec_order: Vec<CTy>,
    vecs: std::collections::HashSet<String>,
    slice_order: Vec<CTy>,
    slices: std::collections::HashSet<String>,
    /// B9.2b：惰性迭代器句柄 lx_iter_<T> 的注册表（typedef 顺序 + 句柄名 -> 元素类型）
    iter_order: Vec<CTy>,
    /// 每个适配器调用点的状态 typedef + next 前置声明（需先于函数体出现）
    iter_states: Vec<String>,
    iters: std::collections::HashSet<String>,
    iter_elem: HashMap<String, CTy>,
    map_order: Vec<(CTy, CTy)>,
    maps: std::collections::HashSet<String>,
    key_helpers: std::collections::HashSet<String>,
    tuple_order: Vec<Vec<CTy>>,
    tuples: std::collections::HashSet<String>,
    cap_map: HashMap<String, (String, CTy)>,
    /// 当前函数/闭包中“被捕获”的局部变量；这些变量的存储提升为堆单元
    captured_now: HashSet<String>,
    /// 变量名 -> 引用表达式（通常是 `(*_cell_x)`）
    var_expr: HashMap<String, String>,
    /// 变量名 -> 堆单元指针表达式，供闭包环境保存
    var_cell: HashMap<String, String>,
    /// 捕获分析模式：遇到闭包时把 bound 重置为闭包参数，以便收集闭包捕获
    capture_scan: bool,
    /// 捕获分析中当前嵌套闭包深度；只有深度 > 0 才把路径加入捕获集合
    capture_depth: usize,
    cell_id: usize,
    lambda_id: usize,
    block_id: usize,
    diags: Vec<Diag>,
    env: HashMap<String, CTy>,
    ret: CTy,
    /// 当前函数/方法/闭包的真实返回类型；循环体会把 `ret` 临时降为 ()
    fn_ret: CTy,
    /// 按词法作用域收集的 defer 清理表达式，后进先出
    defers: Vec<Vec<DeferItem>>,
    /// 与 defers 平行的待析构局部量栈（初始化顺序，释放时逆序，§4.2）
    cleanups: Vec<Vec<LocalDrop>>,
    /// 类型名 -> 用户 drop() 声明，供 glue 分析 moved-out 字段（§8.1 P5）
    drop_bodies: HashMap<String, FnDecl>,
    /// 进入循环体时的 defer 栈深度；break/continue 只清理循环体内的作用域
    loop_defers: Vec<usize>,
    /// 进入循环体时的析构栈深度。必须独立记录：函数体入口会先压一层只含形参的
    /// cleanups 作用域，因此 `cleanups` 与 `defers` 的层号并不相等（§4.2、§8.4）
    loop_cleanups: Vec<usize>,
    /// 循环栈：`Some((结果变量名, 类型))` 表示 `loop` 表达式，带值 `break` 写入该
    /// 结果变量；`None` 表示 while / for / 语句式 loop 等无值循环
    break_lvals: Vec<Option<(String, CTy)>>,
    /// 循环栈：当前循环的 `goto` 标签号。`break` / `continue` 发成
    /// `goto lx_brk_<id>` / `goto lx_cont_<id>`，不用 C 的 `break` / `continue`——
    /// `match` 发射成 `switch` 时，臂里的 `break` 会被 C 绑到 switch 上（§13.x）
    loop_labels: Vec<usize>,
    /// `lx_brk_*` / `lx_cont_*` 标签的全局序号
    label_seq: usize,
    /// §16.6：当前打开的 task_group 的 C 变量名栈；`spawn` 提交给栈顶组
    task_groups: Vec<String>,
    /// 已展平进状态机的 `task_group` 组指针表达式（`e->_gK`）。挂起出口要把
    /// TLS 组上下文退回父组、恢复时再进回来，所以只记展平的那些。
    flat_groups: Vec<String>,
    /// 展平组的 env 字段序号（`_g0`、`_g1`…）
    flat_group_seq: usize,
    /// `match` 分支绑定是否接管载荷所有权（§7.2）：为真时 `Pat::Binding` 会登记析构，
    /// 由分支作用域负责释放；`let` 解构仍保持「拷贝视图、不参与析构」
    bind_owns: bool,
    /// §7.3：`drop()` 体顶层需释放的局部量已 hoist 到函数顶部。
    /// 键是 C 侧槽位名，值是初始化标志的下标（`_lx_hN`）
    drop_hoist: Option<HashMap<String, usize>>,
    /// §7.3：`drop()` 体内 `return` 改为跳到统一出口（顶层清理在出口执行）
    drop_ret_label: Option<String>,
    /// ② §5.1：当前嵌套着的作用域降落垫层数（每层一个 `lx_unwind_frame`）。
    /// `return`/`break` 靠它决定要还原几层 `lx_unwind_top`。
    unwind_depth: usize,
    /// ③ §9 阶段 1：当前嵌套的帧值槽区栈（每块一个 `_fr{fid}`）
    fr_stack: Vec<FrCtx>,
    /// 值槽占位符的序号（只用来给每块发一个唯一 token）
    fr_seq: usize,
    /// ③ §9 阶段 5：当前 C 函数的函数级单帧上下文（`switch (_lx_st)` 分派）
    fn_frame: FnFrame,
    /// ③ §5.1：本函数里「defer 体里按值读」的源码名（进入函数体时的预扫描结果）
    unwind_byval: HashSet<String>,
    /// ③ §5.1：本函数里任何位置取过地址（`&x` / `&mut x`）的源码名。
    /// 取过地址就不加 `volatile`：`volatile T *` 传不进 `T *` 形参，
    /// 强转丢掉限定符本身就是 C11 6.7.3p6 的未定义行为。
    unwind_addr: HashSet<String>,
    /// ③ §5.1：实际声明成 `volatile` 的 C 槽位名（收尾核对用）
    unwind_vol: RefCell<HashSet<String>>,
    /// ③ §5.1 发射期校验：正处在 defer 体的生成过程中
    in_defer_body: bool,
    /// ③ §5.1 发射期校验：当前 defer 体里真正按值读到的名字
    seen_byval: HashSet<String>,
    /// 正在生成 `&x` / `&mut x` 的立即操作数：这是取址，不是按值读，
    /// 与 `unwind_reads` 的判定保持一致（否则发射期校验会误报）。
    taking_addr: bool,
    /// 进入循环体时的 `unwind_depth`，`break`/`continue` 只还原循环体内那几层
    loop_unwind: Vec<usize>,
    /// ② §5.1：局部量「已初始化」标志的编号（`_lx_iN`）。展开时只释放真的
    /// 初始化过的槽位，否则会拿未初始化的结构体去跑用户 `drop()`（未定义行为）。
    init_id: usize,
    /// 普通函数的标志是 C 块顶声明的 `unsigned char`，按块作用域压栈
    block_flags: Vec<Vec<String>>,
    /// 状态机的标志必须是 env 字段（跨 poll 存活），按 poll 函数名登记，
    /// 构造端要逐个清槽
    poll_flags: HashMap<String, Vec<String>>,
    /// 当前正在生成的 poll 函数里新建的标志字段
    sm_flags: Vec<String>,
    depth: usize,
    /// C14：切分模式（每个模块一个编译单元）。此时用户函数/方法定义不带 `static`，
    /// 并且在每段函数体前打 `/*@u 模块键*/` 标记，供 `csplit` 切出各模块的 `.c`。
    split: bool,
    /// C14：`--split` 时闭包 / 任务体 / trampoline 的定义不能进头文件——头里那条
    /// 跨单元原型是非 `static` 的，后面再跟一条 `static` 定义就是
    /// `static declaration follows non-static declaration`。定义按所属模块攒在
    /// 这里，由 `generate_split` 追加进各自的 `.c`（§6.19.6）。
    split_unit_defs: Vec<(String, String)>,
    /// 当前正在生成的函数体属于哪个切分单元（`unit_key` 的结果；单态化实例
    /// 统一 `*inst`）。闭包 / 任务体 / trampoline 落段看它，而不是看名字。
    cur_unit: String,
    /// 与 `lambdas` 同下标：每条定义所属的切分单元
    lambda_units: Vec<String>,
    /// `Some(测试函数名列表)` 时生成测试驱动 `main`（`lx test`）；`None` 走普通入口
    tests: Option<Vec<String>>,
    /// §9.3 站点表：编号 0 固定是「未知」，其余按发射顺序递增
    sites: RefCell<Vec<Site>>,
    /// 站点去重键（位置 + 类型 + 路径 + 动作）→ 编号，避免同一处重复占格
    site_keys: RefCell<HashMap<String, u16>>,
    /// 当前发射点所在源码偏移，站点表靠它还原文件与行号
    site_span: Cell<usize>,
    /// 类型声明位置：glue 里的释放站点归到类型声明那一行
    type_span: HashMap<String, usize>,
}

/// ③ §5.1 预扫描结果：函数体里「defer 体按值读」与「任何位置取过地址」的名字。
///
/// 这两类名字决定一个槽位要不要声明成 C 的 `volatile`：`longjmp` 回到
/// `lx_setjmp` 的 else 分支之后，编译器有权认为「只在展开路径之外写过」的值
/// 还在寄存器里，于是清理路径读到的是残值（`d2` 用例在 `-O1` 就复现）。
#[derive(Default)]
struct UnwindReads {
    /// defer 体里按值读到的名字（含 defer 体里取地址的名字：地址逃逸也不能加限定符）
    byval: HashSet<String>,
    /// 任何位置取过地址的名字
    addr: HashSet<String>,
}

/// 预扫描走查：`&x` / `&mut x` 的立即操作数是取址，不算按值读。
///
/// 必须穷举 `ExprKind`：漏一个变体就等于给这类表达式开了天窗。这里故意不写
/// `_` 兜底，新增变体时编译期就会报错，逼着在这里表态。
fn unwind_reads(e: &Expr, in_defer: bool, out: &mut UnwindReads) {
    match &e.kind {
        ExprKind::Path(p) if p.len() == 1 => {
            if in_defer {
                out.byval.insert(p[0].clone());
            }
        }
        ExprKind::Path(_)
        | ExprKind::Int { .. }
        | ExprKind::Float(_)
        | ExprKind::Str(_)
        | ExprKind::Char(_)
        | ExprKind::Byte(_)
        | ExprKind::Bool(_)
        | ExprKind::SelfExpr => {}
        ExprKind::Unary { op, expr } => match op {
            UnOp::Ref | UnOp::RefMut => {
                if let ExprKind::Path(p) = &expr.kind
                    && p.len() == 1
                {
                    out.addr.insert(p[0].clone());
                    return;
                }
                // `&foo()`：取址对象不是变量，操作数照旧按值求值
                unwind_reads(expr, in_defer, out);
            }
            _ => unwind_reads(expr, in_defer, out),
        },
        ExprKind::Group(expr) | ExprKind::Try(expr) => unwind_reads(expr, in_defer, out),
        ExprKind::Await { base } => unwind_reads(base, in_defer, out),
        ExprKind::Cast { expr, .. } => unwind_reads(expr, in_defer, out),
        ExprKind::Binary { lhs, rhs, .. } => {
            unwind_reads(lhs, in_defer, out);
            unwind_reads(rhs, in_defer, out);
        }
        ExprKind::Call { callee, args } => {
            unwind_reads(callee, in_defer, out);
            for a in args {
                unwind_reads(a, in_defer, out);
            }
        }
        ExprKind::Index { base, index } => {
            unwind_reads(base, in_defer, out);
            unwind_reads(index, in_defer, out);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            unwind_reads(base, in_defer, out);
            for b in [lo, hi].into_iter().flatten() {
                unwind_reads(b, in_defer, out);
            }
        }
        ExprKind::Field { base, .. } => unwind_reads(base, in_defer, out),
        ExprKind::Tuple(xs) | ExprKind::Array(xs) => {
            for x in xs {
                unwind_reads(x, in_defer, out);
            }
        }
        ExprKind::ArrayRepeat { elem, count } => {
            unwind_reads(elem, in_defer, out);
            unwind_reads(count, in_defer, out);
        }
        ExprKind::Range { lo, hi, .. } => {
            for b in [lo, hi].into_iter().flatten() {
                unwind_reads(b, in_defer, out);
            }
        }
        ExprKind::StructLit { fields, rest, .. } => {
            for f in fields {
                if let Some(v) = &f.value {
                    unwind_reads(v, in_defer, out);
                }
            }
            if let Some(r) = rest {
                unwind_reads(r, in_defer, out);
            }
        }
        ExprKind::Block(b) | ExprKind::Loop(b) | ExprKind::TaskGroup { body: b } => {
            unwind_block(b, in_defer, out)
        }
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            unwind_reads(cond, in_defer, out);
            unwind_block(then_block, in_defer, out);
            if let Some(e) = else_ {
                unwind_reads(e, in_defer, out);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            unwind_reads(scrutinee, in_defer, out);
            for a in arms {
                unwind_reads(&a.body, in_defer, out);
            }
        }
        ExprKind::OrElse { operand, block } => {
            unwind_reads(operand, in_defer, out);
            unwind_block(block, in_defer, out);
        }
        // `catch` 的 catch 分支本身在展开路径上跑（接住 panic 之后），
        // 但它的求值不是 defer 体，按普通表达式走即可；左侧同理。
        ExprKind::Catch { operand, block, .. } => {
            unwind_reads(operand, in_defer, out);
            unwind_block(block, in_defer, out);
        }
        // 闭包体是另一个函数的代码：里面的外层名字走的是捕获堆单元，
        // 那条路长的限定符只在单元指针上（见 `cell_decl`）。
        // 关键是 `in_defer` 要传下去：在 defer 体里建、在 defer 体里调的闭包
        // 就是在展开路径上跑的，它的外层捕获为此必须拿到 `*volatile` 指针。
        // 传下去只可能多标记（多给一个 volatile / 一个没被捕获的名字），
        // 不会少——漏掉的后果是 `-O1` 下拿着陈旧的单元指针当野指针用。
        ExprKind::Closure { body, .. } => match body {
            ClosureBody::Expr(e) => unwind_reads(e, in_defer, out),
            ClosureBody::Block(b) => unwind_block(b, in_defer, out),
        },
        ExprKind::SpawnThread { body }
        | ExprKind::Spawn { body }
        | ExprKind::SpawnBlocking { body } => unwind_reads(body, false, out),
    }
}

fn unwind_block(b: &Block, in_defer: bool, out: &mut UnwindReads) {
    for st in &b.stmts {
        match &st.kind {
            StmtKind::Let { init, .. } => unwind_reads(init, in_defer, out),
            StmtKind::Defer(e) | StmtKind::ErrDefer(e) => unwind_reads(e, true, out),
            StmtKind::Assign { place, value, .. } => {
                unwind_reads(place, in_defer, out);
                unwind_reads(value, in_defer, out);
            }
            StmtKind::Return(Some(e)) | StmtKind::Break(Some(e)) => unwind_reads(e, in_defer, out),
            StmtKind::Return(None) | StmtKind::Break(None) | StmtKind::Continue => {}
            StmtKind::While { cond, body } => {
                unwind_reads(cond, in_defer, out);
                unwind_block(body, in_defer, out);
            }
            StmtKind::Loop(body) => unwind_block(body, in_defer, out),
            StmtKind::For { iter, body, .. } => {
                unwind_reads(iter, in_defer, out);
                unwind_block(body, in_defer, out);
            }
            StmtKind::Expr { expr, .. } => unwind_reads(expr, in_defer, out),
        }
    }
}

/// ③ §5.1：`volatile` 只给标量——聚合量一旦加限定符，GC 根的
/// `lx_gc_push(&slot, …)` 与 `lx_drop_X(&slot)` 就会把 `volatile T *` 传进
/// `T *` 形参（丢限定符是 C11 6.7.3p6 的 UB）。实测那些量在 `-O2` 下本来
/// 就是对的：地址逃逸已经足够让编译器不在寄存器里缓存它们。
///
/// ③ §9 阶段 2 起，这条只剩「残留路径」一个消费者：形参（函数/方法/闭包）与
/// `drop` hoist 槽位在块帧 `enter` 之前发射，那时帧还不存在，只能继续加限定符；
/// 块里的局部量全部走帧值槽，不再看这个函数。
fn is_unwind_scalar(t: &CTy) -> bool {
    matches!(
        t,
        CTy::Bool
            | CTy::Char
            | CTy::I8
            | CTy::I16
            | CTy::I32
            | CTy::I64
            | CTy::Isize
            | CTy::Usize
            | CTy::U8
            | CTy::U16
            | CTy::U32
            | CTy::F64
    )
}

/// ③ §9 阶段 1/2：一块的帧值槽区（`lx_frg_{fid}` / `_fr{fid}`）。
/// 值槽按**块**布局，跟着块降落垫一起回收：一个函数体里可能叠着多层块，
/// 按函数合并会让某块的 `release` 把别块还在用的槽位一起收掉。
struct FrCtx {
    /// 块内唯一占位符（真编号要到块体生成完才分配，见 gen_block_impl）
    token: String,
    /// 本块已登记的字段（槽位名, 类型），按声明顺序
    fields: Vec<(String, CTy)>,
    /// ③ §9 阶段 4：本块是「空帧」——不压帧、不发 `setjmp`、不登记 GC 作用域
    /// （判据见 `block_needs_frame`）
    frameless: bool,
    /// ③ §9 阶段 5：本层是否真的往 `lx_unwind_top` 链上压过帧。
    /// 函数级单帧里只有函数入口那一条在链上，块层一律 `false`；被排除的语句
    /// 表达式区（`match` 分支体 / `__extension__` 值块）仍是旧形态 `true`。
    chained: bool,
    /// ③ §9 阶段 5：本层在函数展开分派表里的号（0 = 不占号）
    st: u32,
}

/// ③ §9 阶段 5：当前正在生成的这个 C 函数走不走「函数级单帧 + `switch (_lx_st)`
/// 分派」（见设计稿 §9.3）。每个 C 函数一份上下文：
///
/// - `single`：本函数要不要（能）走新形态；
/// - `region`：嵌套层数——正处在被排除的 GNU 语句表达式里（`goto` 不能跳进
///   表达式内部，那里仍按旧形态逐块压栈）；
/// - `cases`：函数入口分派表要登记的块编号（块体生成完才知道，见 `fn_frame_finish`）。
#[derive(Default, Clone)]
struct FnFrame {
    /// 本函数走不走函数级单帧
    single: bool,
    /// 被排除的生成区嵌套层数（>0 时 `gen_block` 退回旧形态）
    region: u32,
    /// 下一个展开分派号（函数内从 1 递增；`0` = 不在任何块帧里）
    next_st: u32,
    /// 已登记的分派表：(分派号, 块编号, 本块带不带 `errdefer`)
    cases: Vec<(u32, usize, bool)>,
}

/// ③ §9 阶段 5：函数出口「弹出函数级帧」的占位符。生成函数体时还定不下来本函数
/// 到底有没有帧（要看整函数有没有块需要帧），先埋占位符，装配时回填。
const POP_FN_TOKEN: &str = "\u{3}popfn\u{3}";

/// ③ §9 阶段 5：函数级单帧的 `_lx_st` 赋值占位符。函数里到底有没有块真的需要
/// 降落垫，要等函数体生成完才知道；所以先埋占位符，装配时再决定换成真语句
/// 还是整段抹掉（函数里可能根本没有 `_lx_st` 这个变量）。
const ST_SET_OPEN: &str = "\u{3}st\u{3}";
const ST_SET_CLOSE: &str = "\u{3}endst\u{3}";

/// ③ §9 阶段 1/2：值槽字段的 C 声明片段。数组必须带维长，
/// 且落值只能 `memcpy`（C 里数组不能整体赋值）。
fn payload_field_decl(t: &CTy, name: &str) -> String {
    match t {
        CTy::Array(elem, Some(n)) => format!("{} {}[{}]", elem.c(), name, n),
        _ => format!("{} {}", t.c_slot(), name),
    }
}

/// ③ §9 阶段 4：这个块**要不要**帧装置（`lx_unwind_frame` + `setjmp` + GC 作用域）？
///
/// 设计稿 §1.3 事实 3：`while` 体这类块没有任何清理可跑，那套降落垫对它没有语义
/// 贡献。判据必须同时保证两件事，缺一不可：
///
/// 1. **本块不会登记任何清理动作**——`defer`、局部量释放、「已初始化」标志，长的
///    都是展开时要跑的东西；没有它，降落垫只剩 `lx_cleanup_flush` + rethrow，
///    而这两条对空报告就是空操作。
/// 2. **本块不会做任何 GC 登记**——`lx_gc_scope_push/pop` 现在是每个块一对，裁掉
///    `setjmp` 之后展开路径不会再回到本块执行 pop，留着 push 就会在 `lx_gc_t.mstack`
///    上白留一格（每展开一次长一格）；判据保证块内不登记根，于是「连 push 一起省」
///    与原来完全等价。
///
/// 判据取**语法白名单**而不是看生成结果：`restore_unwind_to`（`return` / `break` /
/// `continue` / `?`）在块体生成途中就要知道本层压没压栈，决策必须提前定下来。
/// 判宽了只是少省几个 `setjmp`；判窄了会漏清理，所以白名单只收「求值不分配、
/// 不调用、不登记根、不绑定局部量」的形状（`if` / `while` 的分支体是嵌套块，
/// 各自判各自，不在这里递归）。
fn block_needs_frame(b: &Block) -> bool {
    !b.stmts.iter().all(stmt_is_cleanup_free)
}

fn stmt_is_cleanup_free(st: &Stmt) -> bool {
    match &st.kind {
        // 绑定必登记局部量释放（哪怕槽位最后搬进了帧，释放仍是块尾的事）
        StmtKind::Let { .. }
        | StmtKind::Defer(_)
        | StmtKind::ErrDefer(_)
        | StmtKind::For { .. } => false,
        // 赋值不注销旧值：两边都是「不分配、不调用」的表达式才算干净
        StmtKind::Assign { place, value, .. } => {
            expr_is_cleanup_free(place) && expr_is_cleanup_free(value)
        }
        StmtKind::Return(e) | StmtKind::Break(e) => e.as_ref().is_none_or(expr_is_cleanup_free),
        StmtKind::Continue => true,
        StmtKind::While { cond, .. } => expr_is_cleanup_free(cond),
        StmtKind::Loop(_) => true,
        StmtKind::Expr { expr, .. } => expr_is_cleanup_free(expr),
    }
}

fn expr_is_cleanup_free(e: &Expr) -> bool {
    match &e.kind {
        // 字面量里只有 `Str` 要分配（堆上的字符串），其余是纯值
        ExprKind::Int { .. }
        | ExprKind::Float(_)
        | ExprKind::Char(_)
        | ExprKind::Byte(_)
        | ExprKind::Bool(_) => true,
        // 单段路径 = 读一个局部量或形参：不分配、不登记根
        ExprKind::Path(p) => p.len() == 1,
        // 取址会生成指向槽位的指针，借用语义先不碰
        ExprKind::Unary { op, expr } => {
            matches!(op, UnOp::Neg | UnOp::Not) && expr_is_cleanup_free(expr)
        }
        ExprKind::Binary { lhs, rhs, .. } => expr_is_cleanup_free(lhs) && expr_is_cleanup_free(rhs),
        ExprKind::Cast { expr, .. } | ExprKind::Group(expr) => expr_is_cleanup_free(expr),
        // 读字段不分配；下标 / 切片可能越界（要 `lx_panic_raise`），不收
        ExprKind::Field { base, .. } => expr_is_cleanup_free(base),
        _ => false,
    }
}

/// 槽位名 → 源码名：`v_k` 和遮蔽重命名后的 `v_k_r37` 都还原成 `k`。
fn slot_source_name(slot: &str) -> Option<&str> {
    let rest = slot.strip_prefix("v_")?;
    if rest.is_empty() {
        return None;
    }
    if let Some(i) = rest.find("_r") {
        let tail = &rest[i + 2..];
        if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
            return Some(&rest[..i]);
        }
    }
    Some(rest)
}

fn is_place_expr(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Path(_)
        | ExprKind::Field { .. }
        | ExprKind::Index { .. }
        | ExprKind::Unary {
            op: UnOp::Deref, ..
        }
        | ExprKind::Slice { .. }
        | ExprKind::SelfExpr => true,
        // 括号要穿过去看：`&(3)` 同样不是左值
        ExprKind::Group(inner) => is_place_expr(inner),
        _ => false,
    }
}

fn impl_target_generics(t: &Type) -> Vec<String> {
    match t {
        Type::Path { args, .. } if !args.is_empty() => args
            .iter()
            .filter_map(|a| match a {
                Type::Path { path, args } if args.is_empty() && path.len() == 1 => {
                    Some(path[0].clone())
                }
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// 拼字段路径：顶层字段前不带点，往下是 `a.b`、`a[0].b`
fn field_path(path: &str, f: &str) -> String {
    if path.is_empty() {
        f.to_string()
    } else {
        format!("{path}.{f}")
    }
}

/// C11.3：GC 阈值初值的编译期口径（DESIGN §24.7 说 G/M 允许按分配速率调整，
/// CLI 参数要动 `main.rs`，那批文件正被另一处改动占着，先走环境变量）。
/// 非法、为 0、小于 4096 或大到不像话都退回默认值，不做诊断。
fn parse_gc_threshold(raw: Option<&str>) -> usize {
    const DEFAULT: usize = 1 << 18;
    let Some(text) = raw else { return DEFAULT };
    match text.trim().parse::<usize>() {
        Ok(v) if (4096..=(1usize << 40)).contains(&v) => v,
        _ => DEFAULT,
    }
}

pub fn generate(prog: &Program) -> (String, Vec<Diag>) {
    generate_impl(prog, None, &default_loc)
}

/// 带「站点定位」的入口：`loc` 把源码字节偏移还原成（文件、行号），
/// 供 §9.3 站点表使用；不传就用 `<?>:0` 占位。
pub fn generate_located(
    prog: &Program,
    loc: &dyn Fn(usize) -> (String, usize),
) -> (String, Vec<Diag>) {
    generate_impl(prog, None, loc)
}

fn default_loc(_off: usize) -> (String, usize) {
    ("<?>".to_string(), 0)
}

/// `lx test` 专用入口：把 `#[test]` 函数一起编进产物，并生成按名字分发的 `main`。
///
/// 测试驱动器（`lx test`）对每个测试各起一个进程，所以这里不需要 fork：
/// `assert` / `panic` 失败会 `exit(1)`，进程边界天然隔离，也顺带隔离了 GC 状态。
pub fn generate_tests(prog: &Program, tests: &[String]) -> (String, Vec<Diag>) {
    generate_impl(prog, Some(tests.to_vec()), &default_loc)
}

pub fn generate_tests_located(
    prog: &Program,
    tests: &[String],
    loc: &dyn Fn(usize) -> (String, usize),
) -> (String, Vec<Diag>) {
    generate_impl(prog, Some(tests.to_vec()), loc)
}

/// 测试驱动的 C 入口：`--list` 列出名字，`argv[1]` 指定跑单个测试，无参数时顺序全跑。
fn test_main(tests: &[String]) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let mut s = String::new();
    s.push_str("static int lx_test_dispatch(const char *name) {\n");
    for t in tests {
        // 测试名按模块路径写（`m::ok`），C 符号按 mangle 规则拼（`lx_m__ok`）
        let _ = writeln!(
            s,
            "    if (strcmp(name, \"{}\") == 0) {{ lx_{}(); return 1; }}",
            esc(t),
            crate::modnames::mangle(t)
        );
    }
    s.push_str("    return 0;\n}\n\n");
    s.push_str("int main(int argc, char **argv) {\n");
    s.push_str("    if (argc > 1 && strcmp(argv[1], \"--list\") == 0) {\n");
    for t in tests {
        let _ = writeln!(s, "        puts(\"{}\");", esc(t));
    }
    s.push_str("        return 0;\n    }\n");
    s.push_str(
        "    if (argc > 1) {\n        if (!lx_test_dispatch(argv[1])) {\n            fprintf(stderr, \"error: 未知测试 `%s`\\n\", argv[1]);\n            return 2;\n        }\n        lx_gc_report();\n        return 0;\n    }\n",
    );
    for t in tests {
        let _ = writeln!(s, "    lx_{}();", crate::modnames::mangle(t));
    }
    s.push_str("    lx_gc_report();\n    lx_gc_free_all();\n    return 0;\n}\n");
    s
}

/// C14：mangle 名 → 所属模块键（`a__b__f` → `a__b`，包根 → 空串）
fn unit_key(mangled: &str) -> &str {
    match mangled.rfind("__") {
        Some(i) => &mangled[..i],
        None => "",
    }
}

fn generate_impl(
    prog: &Program,
    tests: Option<Vec<String>>,
    loc: &dyn Fn(usize) -> (String, usize),
) -> (String, Vec<Diag>) {
    generate_inner(prog, tests, false, loc).into_pair()
}

/// C14：切分模式。每个模块一个编译单元，所以用户函数的定义不能带 `static`。
fn generate_inner(
    prog: &Program,
    tests: Option<Vec<String>>,
    split: bool,
    loc: &dyn Fn(usize) -> (String, usize),
) -> SplitOut {
    // C13.3：进 codegen 之前把模块摊平并把每个项改名成包内唯一名
    // （`@a::b::f` → `a__b__f`），引用同步改写，之后按普通顶层项注册 / 生成。
    let flat_prog = crate::modnames::rename_program(prog);
    let prog = &flat_prog;
    let mut g = Codegen {
        unwind_byval: HashSet::new(),
        unwind_addr: HashSet::new(),
        unwind_vol: RefCell::new(HashSet::new()),
        in_defer_body: false,
        seen_byval: HashSet::new(),
        taking_addr: false,
        structs: HashMap::new(),
        enums: HashMap::new(),
        struct_order: Vec::new(),
        ord_types: std::collections::HashSet::new(),
        fns: HashMap::new(),
        fn_order: Vec::new(),
        externs: HashMap::new(),
        extern_decls: BTreeMap::new(),
        async_fns: std::collections::HashSet::new(),
        suspending_fns: std::collections::HashSet::new(),
        sm: None,
        poll_cache: BTreeMap::new(),
        timer_polls: Vec::new(),
        wt_seq: 0,
        rest_seq: 0,
        poll_slots: HashMap::new(),
        methods: HashMap::new(),
        generic_fns: HashMap::new(),
        generic_structs: HashMap::new(),
        generic_enums: HashMap::new(),
        generic_methods: HashMap::new(),
        generic_methods_plain: HashMap::new(),
        trait_defaults: HashMap::new(),
        fallback_methods: Vec::new(),
        inst_base: HashMap::new(),
        inst_args: HashMap::new(),
        enum_order: Vec::new(),
        enum_decls: std::collections::HashSet::new(),
        struct_decls: std::collections::HashSet::new(),
        instantiated: std::collections::HashSet::new(),
        mono_bodies: Vec::new(),
        subst: HashMap::new(),
        assoc_cty: HashMap::new(),
        trait_assoc_defaults: HashMap::new(),
        out: String::new(),
        lambdas: Vec::new(),
        closure_types: Vec::new(),
        gc_id: 0,
        vec_order: Vec::new(),
        vecs: std::collections::HashSet::new(),
        slice_order: Vec::new(),
        slices: std::collections::HashSet::new(),
        iter_order: Vec::new(),
        iter_states: Vec::new(),
        iters: std::collections::HashSet::new(),
        iter_elem: HashMap::new(),
        map_order: Vec::new(),
        maps: std::collections::HashSet::new(),
        key_helpers: std::collections::HashSet::new(),
        tuple_order: Vec::new(),
        tuples: std::collections::HashSet::new(),
        cap_map: HashMap::new(),
        captured_now: HashSet::new(),
        var_expr: HashMap::new(),
        var_cell: HashMap::new(),
        capture_scan: false,
        capture_depth: 0,
        cell_id: 0,
        lambda_id: 0,
        block_id: 0,
        diags: Vec::new(),
        env: HashMap::new(),
        ret: CTy::Unit,
        fn_ret: CTy::Unit,
        defers: Vec::new(),
        cleanups: Vec::new(),
        drop_bodies: HashMap::new(),
        loop_defers: Vec::new(),
        loop_cleanups: Vec::new(),
        break_lvals: Vec::new(),
        loop_labels: Vec::new(),
        label_seq: 0,
        task_groups: Vec::new(),
        flat_groups: Vec::new(),
        flat_group_seq: 0,
        bind_owns: false,
        drop_hoist: None,
        drop_ret_label: None,
        unwind_depth: 0,
        fr_stack: Vec::new(),
        fr_seq: 0,
        fn_frame: FnFrame::default(),
        loop_unwind: Vec::new(),
        init_id: 0,
        block_flags: Vec::new(),
        poll_flags: HashMap::new(),
        sm_flags: Vec::new(),
        depth: 1,
        split,
        split_unit_defs: Vec::new(),
        cur_unit: String::new(),
        lambda_units: Vec::new(),
        tests,
        sites: RefCell::new(vec![Site {
            span: 0,
            ty: "-".into(),
            path: String::new(),
            note: "unknown",
        }]),
        site_keys: RefCell::new(HashMap::new()),
        site_span: Cell::new(0),
        type_span: HashMap::new(),
    };
    // 内建 Option/Result 必须在收集签名前可见，Vec::pop 与 `?` 的返回类型依赖它们
    g.generic_enums
        .insert("Option".into(), builtin_option_enum());
    g.generic_enums
        .insert("Result".into(), builtin_result_enum());
    g.generic_enums
        .insert("Timeout".into(), builtin_timeout_enum());
    g.collect(prog);
    g.emit(prog);
    // §9.3：所有站点登记完毕后，把静态站点表填进运行时占位
    let table = g.render_site_table(loc);
    g.out = g.out.replace("/*__LX_SITES__*/", &table);
    SplitOut {
        text: g.out,
        diags: g.diags,
        unit_defs: std::mem::take(&mut g.split_unit_defs),
    }
}

/// C14：切分模式的产物——一个运行库 + 一个程序头 + 每个模块一个 `.c`。
pub struct SplitFiles {
    pub rt_header: String,
    pub rt_source: String,
    pub prog_header: String,
    /// 单元名（模块键，`*inst` = 泛型实例，`*entry` = `main`）与 `.c` 内容
    pub units: Vec<(String, String)>,
}

/// C14：把一个程序切成多个编译单元。
pub fn generate_split(
    prog: &Program,
    tests: Option<Vec<String>>,
    loc: &dyn Fn(usize) -> (String, usize),
) -> (SplitFiles, Vec<Diag>) {
    let SplitOut {
        text,
        mut diags,
        unit_defs,
    } = generate_inner(prog, tests, true, loc);
    let (rt, rest) = match text.find("/*@runtime-end*/") {
        Some(i) => (&text[..i], &text[i + "/*@runtime-end*/".len()..]),
        None => ("", text.as_str()),
    };
    let rt = crate::csplit::externalize_runtime(rt);
    let prog = crate::csplit::split_program(rest);
    let mut units: Vec<(String, String)> = prog
        .units
        .into_iter()
        .map(|(k, body)| {
            let mut src = String::from("#include \"lx_prog.h\"\n\n");
            src.push_str(&body);
            (k, src)
        })
        .collect();
    // 闭包 / 任务体 / trampoline 的定义：落进所属模块的 `.c`，头文件里只留原型。
    // 单元不存在（空模块、泛型实例）就新建一个，否则定义没地方放。
    for (unit, defs) in unit_defs {
        match units.iter_mut().find(|(k, _)| *k == unit) {
            Some((_, src)) => src.push_str(&defs),
            None => {
                let mut src = String::from("#include \"lx_prog.h\"\n\n");
                src.push_str(&defs);
                units.push((unit, src));
            }
        }
    }
    // 自检：头文件里不该出现跨单元函数（非 `static`）的定义。出现了就是某个
    // 函数体被错放进了头文件——同类问题在生成阶段就报，不留给 C 编译器。
    let stray = crate::csplit::external_definitions(&prog.header);
    if !stray.is_empty() {
        diags.push(Diag::new(
            "LX0251",
            format!(
                "切分自检：头文件里出现了函数定义 `{}`（应落在所属模块的 .c 单元里，头文件只放原型）",
                stray.join("`、`")
            ),
            Span::default(),
        ));
    }
    (
        SplitFiles {
            rt_header: rt.header,
            rt_source: format!("#include \"lx_rt.h\"\n\n{}", rt.body),
            prog_header: prog.header,
            units,
        },
        diags,
    )
}

/// `generate_impl` 的产物：整段 C 文本（切分用）。
pub struct SplitOut {
    pub text: String,
    pub diags: Vec<Diag>,
    /// `--split` 下不进头文件的函数定义：单元键 → 要追加到该单元 `.c` 的内容
    /// （闭包 / 任务体 / trampoline，见 `Codegen::split_unit_defs`）
    pub unit_defs: Vec<(String, String)>,
}

impl SplitOut {
    fn into_pair(self) -> (String, Vec<Diag>) {
        (self.text, self.diags)
    }
}

/// 内建 `Option<T>`：`Some(T)` 在前、`None` 在后，和语义层的预置定义一致
fn builtin_option_enum() -> EnumDecl {
    EnumDecl {
        span: Span::default(),
        attrs: Vec::new(),
        is_pub: false,
        is_copy: false,
        is_unsafe_share: false,
        name: "Option".into(),
        generics: vec![GenericParam {
            name: "T".into(),
            bounds: Vec::new(),
        }],
        variants: vec![
            VariantDecl {
                name: "Some".into(),
                fields: VariantFields::Tuple(vec![Type::Path {
                    path: vec!["T".into()],
                    args: Vec::new(),
                }]),
            },
            VariantDecl {
                name: "None".into(),
                fields: VariantFields::Unit,
            },
        ],
    }
}

/// 内建 `Result<T, E>`：`Ok(T)` 在前、`Err(E)` 在后，和语义层的预置定义一致
fn builtin_result_enum() -> EnumDecl {
    EnumDecl {
        span: Span::default(),
        attrs: Vec::new(),
        is_pub: false,
        is_copy: false,
        is_unsafe_share: false,
        name: "Result".into(),
        generics: vec![
            GenericParam {
                name: "T".into(),
                bounds: Vec::new(),
            },
            GenericParam {
                name: "E".into(),
                bounds: Vec::new(),
            },
        ],
        variants: vec![
            VariantDecl {
                name: "Ok".into(),
                fields: VariantFields::Tuple(vec![Type::Path {
                    path: vec!["T".into()],
                    args: Vec::new(),
                }]),
            },
            VariantDecl {
                name: "Err".into(),
                fields: VariantFields::Tuple(vec![Type::Path {
                    path: vec!["E".into()],
                    args: Vec::new(),
                }]),
            },
        ],
    }
}

/// 内建 `Timeout`：v1 的 `Future<T>` 只有一个类型参数，规范里的 `Timeout<E>`
/// 无处安放内层错误类型，故只留单变体 `Expired`（用户拍板的方案 a）。
/// 非泛型，`instantiate_enum("Timeout", &[])` 直接得到 C 名 `Timeout`。
fn builtin_timeout_enum() -> EnumDecl {
    EnumDecl {
        span: Span::default(),
        attrs: Vec::new(),
        is_pub: false,
        is_copy: false,
        is_unsafe_share: false,
        name: "Timeout".into(),
        generics: Vec::new(),
        variants: vec![VariantDecl {
            name: "Expired".into(),
            fields: VariantFields::Unit,
        }],
    }
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// Impl 键设计 v1：具体实例的指纹键，与 `instantiate_struct` 的 `cname`
/// 逐字同源（sema 侧 `impl_key` 必须算出同样的结果）。
/// `base` 是类型名（模块前缀由调用方经 `qualified_type_name` 补齐）。
fn impl_key_fingerprint(base: &str, args: &[CTy]) -> String {
    let mut out = sanitize(base);
    for a in args {
        out.push_str("__");
        out.push_str(&mangle_ty(a));
    }
    out
}

fn mangle_ty(t: &CTy) -> String {
    match t {
        CTy::I8 => "i8".into(),
        CTy::I16 => "i16".into(),
        CTy::I32 => "i32".into(),
        CTy::I64 => "i64".into(),
        // `usize` 的 C 表示是 `uint64_t`，typedef 名必须独立——否则
        // `typedef uint64_t i64` 与先前的 `typedef int64_t i64` 重定义冲突。
        // `isize` 仍与 `i64` 共用名（两者 C 侧同型）。
        CTy::Isize => "i64".into(),
        CTy::Usize => "usize".into(),
        CTy::U64 => "u64".into(),
        CTy::U8 => "u8".into(),
        CTy::U16 => "u16".into(),
        CTy::U32 => "u32".into(),
        CTy::F64 => "f64".into(),
        CTy::Bool => "b".into(),
        CTy::Char => "c".into(),
        CTy::Str => "s".into(),
        CTy::Unit => "u".into(),
        CTy::Named(n) => format!("T{}", sanitize(n)),
        CTy::Ref(inner, m) => format!("{}r{}", if *m { "m" } else { "c" }, mangle_ty(inner)),
        CTy::Ptr(inner) => format!("p{}", mangle_ty(inner)),
        CTy::Array(e, n) => format!("a{}_{}", n.unwrap_or(0), mangle_ty(e)),
        CTy::Closure { .. } => "fn".into(),
        CTy::Vec(e) => format!("vc{}", mangle_ty(e)),
        CTy::Slice(e) => format!("sl{}", mangle_ty(e)),
        CTy::Map(k, v) => format!("mp{}_{}", mangle_ty(k), mangle_ty(v)),
        CTy::Tuple(items) => format!(
            "t{}",
            items.iter().map(mangle_ty).collect::<Vec<_>>().join("_")
        ),
        CTy::ThreadHandle(_) => "th".into(),
        CTy::TaskHandle(_) => "tk".into(),
        CTy::Future(_) => "fu".into(),
    }
}

/// 元组类型名：`lx_tup_<元素 mangled 名>`
fn tuple_name(items: &[CTy]) -> String {
    format!(
        "lx_tup_{}",
        items.iter().map(mangle_ty).collect::<Vec<_>>().join("_")
    )
}

/// 元组里嵌套元组的最深层数，用来保证 typedef 先定义内层
fn tuple_depth(items: &[CTy]) -> usize {
    items
        .iter()
        .map(|t| match t {
            CTy::Tuple(inner) => 1 + tuple_depth(inner),
            CTy::Array(e, _) | CTy::Vec(e) | CTy::Slice(e) => tuple_depth(std::slice::from_ref(e)),
            CTy::Map(k, v) => tuple_depth(&[(**k).clone(), (**v).clone()]),
            CTy::Ref(e, _) => tuple_depth(std::slice::from_ref(e)),
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

fn scalar_of(name: &str) -> Option<CTy> {
    Some(match name {
        "i8" => CTy::I8,
        "i16" => CTy::I16,
        "i32" => CTy::I32,
        "u8" => CTy::U8,
        "u16" => CTy::U16,
        "u32" => CTy::U32,
        "i64" => CTy::I64,
        "u64" => CTy::U64,
        // v0 只支持 64 位目标，所以 `isize`/`usize` 的 C 表示都是 `int64_t`；
        // 它们在 `CTy` 里是独立变体（只为 impl 表键），落地仍是 `int64_t`。
        // `usize` 暂且保持有符号（core 里有 47 处在当 i64 用），见 README 类型表。
        "isize" => CTy::Isize,
        "usize" => CTy::Usize,
        "f32" | "f64" => CTy::F64,
        "bool" => CTy::Bool,
        "char" => CTy::Char,
        "str" => CTy::Str,
        _ => return None,
    })
}

fn array_len(e: &Expr) -> Option<usize> {
    match &e.kind {
        ExprKind::Int { raw, .. } => raw.replace('_', "").parse().ok(),
        _ => None,
    }
}

impl Codegen {
    fn err(&mut self, code: &'static str, msg: impl Into<String>, span: Span) {
        self.diags.push(Diag::new(code, msg, span));
    }

    /// 短名 → 全名兜底。C13.3 进 codegen 前会把模块里的项改名成 `a__b__Name`，
    /// 预置库的公开类型（`Ordering`）在用户代码里只写短名，这里按 `__短名`
    /// 后缀唯一匹配，避免用户被迫写 `core__ord__Ordering`。
    fn qualified_type_name(&self, name: &str) -> Option<String> {
        if self.structs.contains_key(name)
            || self.struct_decls.contains(name)
            || self.enums.contains_key(name)
            || self.enum_decls.contains(name)
        {
            return Some(name.to_string());
        }
        let suffix = format!("__{name}");
        let mut hits = self
            .struct_decls
            .iter()
            .chain(self.enum_decls.iter())
            .filter(|k| k.ends_with(&suffix));
        let first = hits.next()?.clone();
        if hits.next().is_some() {
            return None;
        }
        Some(first)
    }

    fn cty_of(&mut self, t: &Type) -> Option<CTy> {
        // 关联类型投影 `Self::Item`：按当前 impl 绑定回落。
        if let Type::Path { path, args } = t {
            if args.is_empty() && path.len() == 2 && path[0] == "Self" {
                return self.assoc_cty.get(&path[1]).cloned();
            }
        }
        // 泛型实例化期间，`T` 直接解析成已经推断好的具体类型
        if let Type::Path { path, args } = t {
            if args.is_empty() && path.len() == 1 {
                if let Some(c) = self.subst.get(&path[0]) {
                    return Some(c.clone());
                }
            }
        }
        match t {
            Type::Path { path, args } if !args.is_empty() => {
                let name = path.last()?;
                if name == "Ptr" && args.len() == 1 {
                    let inner = self.cty_of(&args[0])?;
                    return Some(CTy::Ptr(Box::new(inner)));
                }
                if name == "Vec" {
                    let elem = self.cty_of(args.first()?)?;
                    self.ensure_vec(&elem);
                    return Some(CTy::Vec(Box::new(elem)));
                }
                if name == "Iter" && args.len() == 1 {
                    let elem = self.cty_of(args.first()?)?;
                    return Some(CTy::Named(self.ensure_iter(&elem)));
                }
                if name == "Map" && args.len() == 2 {
                    let k = self.cty_of(&args[0])?;
                    let v = self.cty_of(&args[1])?;
                    self.ensure_map(&k, &v);
                    return Some(CTy::Map(Box::new(k), Box::new(v)));
                }
                if name == "Set" && args.len() == 1 {
                    // Set<T> 复用 Map<T, bool> 句柄，值恒为 true
                    let k = self.cty_of(args.first()?)?;
                    self.ensure_map(&k, &CTy::Bool);
                    return Some(CTy::Map(Box::new(k), Box::new(CTy::Bool)));
                }
                if self.generic_structs.contains_key(name) {
                    let mut ats = Vec::new();
                    for a in args {
                        ats.push(self.cty_of(a)?);
                    }
                    return self.instantiate_struct(name, &ats).map(CTy::Named);
                }
                if self.generic_enums.contains_key(name) {
                    let mut ats = Vec::new();
                    for a in args {
                        ats.push(self.cty_of(a)?);
                    }
                    return self.instantiate_enum(name, &ats).map(CTy::Named);
                }
                None
            }
            Type::Path { path, args } if args.is_empty() => {
                let name = path.last()?;
                if let Some(s) = scalar_of(name) {
                    Some(s)
                } else {
                    self.qualified_type_name(name).map(CTy::Named)
                }
            }
            Type::Ref { mutable, inner } if matches!(**inner, Type::Slice(_)) => {
                let _ = mutable;
                self.cty_of(inner)
            }
            Type::Ref { mutable, inner } => Some(CTy::Ref(Box::new(self.cty_of(inner)?), *mutable)),
            Type::Slice(inner) => {
                let elem = self.cty_of(inner)?;
                self.ensure_slice(&elem);
                Some(CTy::Slice(Box::new(elem)))
            }
            Type::Tuple(items) => {
                if items.is_empty() {
                    return Some(CTy::Unit);
                }
                let mut ts = Vec::new();
                for item in items {
                    ts.push(self.cty_of(item)?);
                }
                self.ensure_tuple(&ts);
                Some(CTy::Tuple(ts))
            }
            Type::Array { elem, len } => {
                let e = self.cty_of(elem)?;
                Some(CTy::Array(Box::new(e), array_len(len)))
            }
            Type::Fn { params, ret, .. } => {
                let mut ps = Vec::new();
                for p in params {
                    ps.push(self.cty_of(p)?);
                }
                Some(CTy::Closure {
                    params: ps,
                    ret: Box::new(match ret {
                        Some(r) => self.cty_of(r)?,
                        None => CTy::Unit,
                    }),
                })
            }
            _ => None,
        }
    }

    // ---- 收集 -------------------------------------------------------------

    /// struct / 枚举字段若构成同尺寸引用环，C 里就是无限大的类型；
    /// 在生成前先明确报 LX0250，而不是吐一份编译不过的 C
    fn check_field_cycles(&mut self, prog: &Program) {
        fn named_deps(t: &CTy, out: &mut Vec<String>) {
            match t {
                CTy::Named(n) => out.push(n.clone()),
                CTy::Tuple(ts) => {
                    for x in ts {
                        named_deps(x, out);
                    }
                }
                CTy::Array(e, _) => named_deps(e, out),
                // Vec / Slice / Ref 都是指针间接引用，可以成环
                _ => {}
            }
        }
        let mut adj: HashMap<String, Vec<String>> = HashMap::new();
        for (n, fields) in &self.structs {
            let e = adj.entry(n.clone()).or_default();
            for (_, t) in fields {
                named_deps(t, e);
            }
        }
        for (n, def) in &self.enums {
            let e = adj.entry(n.clone()).or_default();
            for v in &def.variants {
                for t in v.tuple.iter().chain(v.named.iter().map(|(_, t)| t)) {
                    named_deps(t, e);
                }
            }
        }
        let mut spans: HashMap<String, Span> = HashMap::new();
        for item in &prog.items {
            match item {
                Item::Struct(st) => {
                    spans.insert(st.name.clone(), st.span);
                    self.type_span.insert(st.name.clone(), st.span.start);
                }
                Item::Enum(en) => {
                    spans.insert(en.name.clone(), en.span);
                    self.type_span.insert(en.name.clone(), en.span.start);
                }
                _ => {}
            }
        }
        fn walk(
            cur: &str,
            adj: &HashMap<String, Vec<String>>,
            state: &mut HashMap<String, usize>,
            path: &mut Vec<String>,
            found: &mut Vec<Vec<String>>,
        ) {
            state.insert(cur.to_string(), 0);
            path.push(cur.to_string());
            for k in adj.get(cur).cloned().unwrap_or_default() {
                match state.get(k.as_str()).copied() {
                    Some(0) => {
                        if let Some(pos) = path.iter().position(|x| *x == k) {
                            let mut cyc = path[pos..].to_vec();
                            cyc.push(k.clone());
                            found.push(cyc);
                        }
                    }
                    None => walk(&k, adj, state, path, found),
                    _ => {}
                }
            }
            path.pop();
            state.insert(cur.to_string(), 1);
        }
        let mut state: HashMap<String, usize> = HashMap::new();
        let nodes: Vec<String> = adj.keys().cloned().collect();
        for n in nodes {
            if !state.contains_key(&n) {
                let mut path = Vec::new();
                let mut found = Vec::new();
                walk(&n, &adj, &mut state, &mut path, &mut found);
                let mut reported: std::collections::HashSet<String> =
                    std::collections::HashSet::new();
                for cyc in found {
                    let mut key = cyc.clone();
                    key.sort();
                    key.dedup();
                    let key = key.join("->");
                    if !reported.insert(key) {
                        continue;
                    }
                    let span = spans.get(&cyc[0]).copied().unwrap_or_default();
                    self.err(
                        "LX0250",
                        format!("字段类型形成循环（内存大小无限）：{}", cyc.join(" -> ")),
                        span,
                    );
                }
            }
        }
    }

    fn collect(&mut self, prog: &Program) {
        // 先把泛型定义和枚举名字登记齐：struct 字段可以引用同程序里声明在后
        // 面的枚举，`cty_of` 判定“这是个已知类型名”只需要名字在册
        for item in &prog.items {
            match item {
                Item::Struct(st) => {
                    if !st.generics.is_empty() {
                        self.generic_structs.insert(st.name.clone(), st.clone());
                    } else {
                        self.struct_decls.insert(st.name.clone());
                    }
                }
                Item::Enum(en) => {
                    if !en.generics.is_empty() {
                        self.generic_enums.insert(en.name.clone(), en.clone());
                    } else {
                        self.enum_decls.insert(en.name.clone());
                    }
                }
                _ => {}
            }
        }
        for item in &prog.items {
            let Item::Struct(s) = item else { continue };
            if !s.generics.is_empty() {
                // 泛型 struct 等用到某个具体实参组合再生成 typedef
                continue;
            }
            let mut fields = Vec::new();
            let mut ok = true;
            for f in &s.fields {
                match self.cty_of(&f.ty) {
                    Some(t) => fields.push((f.name.clone(), t)),
                    None => {
                        self.err(
                            "LX0250",
                            format!(
                                "代码生成暂不支持字段 `{}.{}: {}`",
                                s.name,
                                f.name,
                                f.ty.render()
                            ),
                            s.span,
                        );
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                self.structs.insert(s.name.clone(), fields);
                self.struct_order.push(s.name.clone());
            }
        }

        for item in &prog.items {
            let Item::Enum(e) = item else { continue };
            if !e.generics.is_empty() {
                // 泛型 enum 等具体实参组合出现时再实例化
                continue;
            }
            let mut variants = Vec::new();
            let mut ok = true;
            for v in &e.variants {
                match &v.fields {
                    VariantFields::Unit => variants.push(VariantDef {
                        name: v.name.clone(),
                        tuple: Vec::new(),
                        named: Vec::new(),
                    }),
                    VariantFields::Tuple(ts) => {
                        let mut tuple = Vec::new();
                        for t in ts {
                            match self.cty_of(t) {
                                Some(c) => tuple.push(c),
                                None => {
                                    self.err(
                                        "LX0250",
                                        format!(
                                            "代码生成暂不支持变体 `{}::{}` 的字段类型 `{}`",
                                            e.name,
                                            v.name,
                                            t.render()
                                        ),
                                        e.span,
                                    );
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        if !ok {
                            break;
                        }
                        variants.push(VariantDef {
                            name: v.name.clone(),
                            tuple,
                            named: Vec::new(),
                        })
                    }
                    VariantFields::Struct(fs) => {
                        let mut named = Vec::new();
                        for f in fs {
                            match self.cty_of(&f.ty) {
                                Some(c) => named.push((f.name.clone(), c)),
                                None => {
                                    self.err(
                                        "LX0250",
                                        format!(
                                            "代码生成暂不支持变体 `{}::{}` 的字段 `{}`",
                                            e.name, v.name, f.name
                                        ),
                                        e.span,
                                    );
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        if !ok {
                            break;
                        }
                        variants.push(VariantDef {
                            name: v.name.clone(),
                            tuple: Vec::new(),
                            named,
                        })
                    }
                }
            }
            if ok {
                self.enums.insert(e.name.clone(), EnumDef { variants });
                self.enum_order.push(e.name.clone());
            }
        }

        self.check_field_cycles(prog);

        for item in &prog.items {
            let Item::Fn(f) = item else { continue };
            if self.collect_fn(f) {
                let sig = self.fn_sig(f);
                self.fns.insert(f.name.clone(), sig.clone());
                self.fn_order.push(f.name.clone());
                if f.is_async {
                    self.async_fns.insert(f.name.clone());
                }
                if f.is_extern {
                    self.collect_extern(f, &sig);
                }
            }
        }

        for item in &prog.items {
            let Item::Trait(t) = item else { continue };
            let mut defaults = HashMap::new();
            for m in &t.methods {
                let Some(body) = m.body.clone() else { continue };
                let decl = FnDecl {
                    span: Span::default(),
                    is_pub: t.is_pub,
                    is_async: false,
                    is_blocking: false,
                    attrs: Vec::new(),
                    name: m.name.clone(),
                    generics: Vec::new(),
                    params: m.params.clone(),
                    ret: m.ret.clone(),
                    is_extern: false,
                    body: Some(body),
                };
                defaults.insert(m.name.clone(), decl);
            }
            self.trait_defaults.insert(t.name.clone(), defaults);
            let mut assoc_defaults = HashMap::new();
            for a in &t.assocs {
                if let Some(d) = &a.default {
                    assoc_defaults.insert(a.name.clone(), d.clone());
                }
            }
            self.trait_assoc_defaults
                .insert(t.name.clone(), assoc_defaults);
        }

        for item in &prog.items {
            let Item::Impl(b) = item else { continue };
            // 关联类型绑定：降低成 CTy，供本 impl 方法签名里的 `Self::Item` 回落。
            let mut assoc_map: HashMap<String, CTy> = HashMap::new();
            for ab in &b.assocs {
                if let Some(c) = self.cty_of(&ab.ty) {
                    assoc_map.insert(ab.name.clone(), c);
                }
            }
            // trait 上有默认绑定时，impl 省略的关联类型回落默认类型。
            let assoc_defs: Vec<(String, Type)> = b
                .trait_path
                .as_ref()
                .and_then(|p| p.last())
                .and_then(|tr| self.trait_assoc_defaults.get(tr))
                .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default();
            for (name, d) in assoc_defs {
                if assoc_map.contains_key(&name) {
                    continue;
                }
                if let Some(c) = self.cty_of(&d) {
                    assoc_map.insert(name, c);
                }
            }
            let saved_assoc = std::mem::replace(&mut self.assoc_cty, assoc_map.clone());
            // `impl Ord for P {}` 是空体标记：先登记，函数体等 typedef 齐了统一生成
            if b.trait_path
                .as_ref()
                .and_then(|p| p.last())
                .is_some_and(|s| s == "Ord")
            {
                if let Type::Path { path, args } = &b.target {
                    if args.is_empty() {
                        if let Some(n) = path.last() {
                            self.ord_types.insert(n.clone());
                        }
                    }
                }
            }
            if let Type::Path { path, args } = &b.target {
                if !args.is_empty() {
                    let base = path.last().cloned().unwrap_or_default();
                    // Impl 键设计 v1 §5.2：带实参的 impl 分两态——
                    // - 实参全可解析成具体 CTy（`impl Pair<i32>` / `impl Vec<str>`）：
                    //   指纹键 `Pair__i64`，gens 置空（§7.2①：`i32` 别当泛型参数）；
                    // - 实参含类型参数（core 的 `impl Vec<T>` / `impl Map<K,V>`）：
                    //   裸名键 + 单态化参数，走调用点替换。
                    let concrete = args
                        .iter()
                        .map(|a| self.cty_of(a))
                        .collect::<Option<Vec<_>>>();
                    let (key, gens) = match concrete {
                        Some(ats) => (impl_key_fingerprint(&base, &ats), Vec::new()),
                        None => (base, impl_target_generics(&b.target)),
                    };
                    for m in &b.methods {
                        self.generic_methods
                            .insert((key.clone(), m.name.clone()), (gens.clone(), m.clone()));
                    }
                    // trait 默认方法回落：泛型/带实参目标上未被提供的默认体，同样登记进
                    // generic_methods，走与提供方法一致的单态化发射路径；否则调用点查不到
                    // 方法签名，会落到「代码生成只支持直接函数调用」（LX0250）。
                    if let Some(tr_path) = &b.trait_path {
                        let tr_name = tr_path.last().cloned().unwrap_or_default();
                        if let Some(defaults) = self.trait_defaults.get(&tr_name) {
                            let provided: HashSet<&str> =
                                b.methods.iter().map(|m| m.name.as_str()).collect();
                            for (dname, ddecl) in defaults {
                                if provided.contains(dname.as_str())
                                    || self
                                        .generic_methods
                                        .contains_key(&(key.clone(), dname.clone()))
                                {
                                    continue;
                                }
                                self.generic_methods.insert(
                                    (key.clone(), dname.clone()),
                                    (gens.clone(), ddecl.clone()),
                                );
                            }
                        }
                    }
                    continue;
                }
            }
            // trait impl 的方法体也生成（`print` 通过 Display 的 to_string 生效）
            let Some((key, sym, self_cty)) = self.impl_target_parts(&b.target) else {
                self.err(
                    "LX0251",
                    "代码生成暂不支持该 impl 目标类型（内建类型支持 str/char/bool/i8/i16/i32/i64/isize/usize/u8/u16/u32/u64/f64）",
                    Span::default(),
                );
                continue;
            };
            let is_builtin = !matches!(self_cty, CTy::Named(_));
            for m in &b.methods {
                if !m.generics.is_empty() {
                    // 方法自带泛型参数（`impl Holder { fn wrap<U>(x: U): Option<U> }`）：
                    // 参数/返回类型里有 `U`，只有调用点推断出具体类型后才能落 C 类型，
                    // 这里只登记，签名与函数体都交给单态化生成。
                    self.generic_methods_plain
                        .insert((key.clone(), m.name.clone()), (self_cty.clone(), m.clone()));
                    continue;
                }
                if m.name == "drop" && !is_builtin {
                    // glue 需要 drop 体来算出 moved-out 字段集合（§7.2）
                    self.drop_bodies.insert(key.clone(), m.clone());
                }
                let self_kind = if is_builtin && m.params.iter().any(|p| p.self_kind.is_some()) {
                    // `str` 这类是 16 字节可复制视图，C 里不能对右值取地址，统一按值传。
                    // 关联函数（没有 self）保持 Static。
                    SelfKind::Value
                } else {
                    m.params
                        .iter()
                        .find_map(|p| p.self_kind)
                        .unwrap_or(SelfKind::Static)
                };
                let mut params = Vec::new();
                let mut ok = true;
                for p in &m.params {
                    if p.self_kind.is_some() {
                        continue;
                    }
                    match p.ty.as_ref().and_then(|t| self.cty_of(t)) {
                        Some(t) => params.push(t),
                        None => {
                            self.err(
                                "LX0250",
                                format!("代码生成暂不支持方法 `{}.{}` 的参数类型", key, m.name),
                                m.span,
                            );
                            ok = false;
                            break;
                        }
                    }
                }
                let ret = match &m.ret {
                    Some(t) => match self.cty_of(t) {
                        Some(c) => c,
                        None => {
                            self.err(
                                "LX0250",
                                format!("代码生成暂不支持方法 `{}.{}` 的返回类型", key, m.name),
                                m.span,
                            );
                            ok = false;
                            CTy::Unit
                        }
                    },
                    None => CTy::Unit,
                };
                if ok {
                    self.methods.insert(
                        (key.clone(), m.name.clone()),
                        MethodSig {
                            self_ty: self_cty.c(),
                            sym: sym.clone(),
                            decl: m.span.start,
                            self_kind,
                            params,
                            ret,
                        },
                    );
                }
            }
            // trait 默认方法回落：impl 未提供、且 trait 带默认体的方法，合成一份本类型方法。
            if let Some(tr_path) = &b.trait_path {
                let tr_name = tr_path.last().cloned().unwrap_or_default();
                let defaults: Vec<(String, FnDecl)> = self
                    .trait_defaults
                    .get(&tr_name)
                    .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                    .unwrap_or_default();
                {
                    let provided: HashSet<&str> =
                        b.methods.iter().map(|m| m.name.as_str()).collect();
                    for (dname, ddecl) in &defaults {
                        if provided.contains(dname.as_str())
                            || self.methods.contains_key(&(key.clone(), dname.clone()))
                        {
                            continue;
                        }
                        let self_kind = ddecl
                            .params
                            .iter()
                            .find_map(|p| p.self_kind)
                            .unwrap_or(SelfKind::Static);
                        let mut params = Vec::new();
                        let mut ok = true;
                        for p in &ddecl.params {
                            if p.self_kind.is_some() {
                                continue;
                            }
                            match p.ty.as_ref().and_then(|t| self.cty_of(t)) {
                                Some(t) => params.push(t),
                                None => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        let ret = match &ddecl.ret {
                            Some(t) => match self.cty_of(t) {
                                Some(c) => c,
                                None => {
                                    ok = false;
                                    CTy::Unit
                                }
                            },
                            None => CTy::Unit,
                        };
                        if ok {
                            self.methods.insert(
                                (key.clone(), dname.clone()),
                                MethodSig {
                                    self_ty: self_cty.c(),
                                    sym: sym.clone(),
                                    decl: ddecl.span.start,
                                    self_kind,
                                    params,
                                    ret,
                                },
                            );
                            self.fallback_methods.push((
                                key.clone(),
                                sym.clone(),
                                self_cty.clone(),
                                ddecl.clone(),
                                assoc_map.clone(),
                            ));
                        }
                    }
                }
            }
            self.assoc_cty = saved_assoc;
        }

        // `impl Ord for P` 的 `cmp` 签名在 impl 收集完之后补：函数体生成发生在 typedef 段之前，
        // 签名晚一步注册，调用点会直接解析失败（只会报“只支持直接函数调用”）。
        // decl == 0 是“编译器生成的 cmp”的标记，ord 段据此决定要不要发函数体。
        if let Some(ord_name) = self.qualified_type_name("Ordering")
            && self.enums.contains_key(&ord_name)
        {
            let names: Vec<String> = self
                .ord_types
                .iter()
                .filter(|n| self.structs.contains_key(*n))
                .cloned()
                .collect();
            for n in names {
                if self.methods.contains_key(&(n.clone(), "cmp".to_string())) {
                    continue;
                }
                self.methods.insert(
                    (n.clone(), "cmp".to_string()),
                    MethodSig {
                        self_ty: n.clone(),
                        sym: n.clone(),
                        decl: 0,
                        self_kind: SelfKind::Ref,
                        params: vec![CTy::Ref(Box::new(CTy::Named(n.clone())), false)],
                        ret: CTy::Named(ord_name.clone()),
                    },
                );
            }
        }
    }

    fn collect_fn(&mut self, f: &FnDecl) -> bool {
        if !f.generics.is_empty() {
            // 泛型函数先存着，调用点推断出具体类型后再单态化生成
            for p in &f.params {
                if p.self_kind.is_some() {
                    self.err("LX0250", "代码生成暂不支持泛型方法（self 参数）", f.span);
                    return false;
                }
            }
            self.generic_fns.insert(f.name.clone(), f.clone());
            return false;
        }
        for p in &f.params {
            if p.self_kind.is_some() {
                self.err("LX0250", "代码生成暂不支持方法（self 参数）", f.span);
                return false;
            }
            if p.ty.as_ref().and_then(|t| self.cty_of(t)).is_none() {
                self.err("LX0250", "代码生成暂不支持该参数类型", f.span);
                return false;
            }
        }
        if let Some(t) = &f.ret {
            if self.cty_of(t).is_none() {
                self.err(
                    "LX0250",
                    format!("代码生成暂不支持返回类型 `{}`", t.render()),
                    f.span,
                );
                return false;
            }
        }
        true
    }

    fn fn_sig(&mut self, f: &FnDecl) -> FnSig {
        FnSig {
            params: f
                .params
                .iter()
                .map(|p| self.cty_of(p.ty.as_ref().unwrap()).unwrap())
                .collect(),
            ret: f
                .ret
                .as_ref()
                .and_then(|t| self.cty_of(t))
                .unwrap_or(CTy::Unit),
        }
    }

    /// 从 `#[ffi(...)]` 与签名重建一条 `extern fn` 的 ABI 元数据，并登记 C 声明。
    fn collect_extern(&mut self, f: &FnDecl, sig: &FnSig) {
        let attr = f.attrs.iter().find(|a| a.name == "ffi");
        let leaf = f.name.rsplit("__").next().unwrap_or(&f.name).to_string();
        let symbol = attr
            .and_then(|a| a.kv_str("symbol"))
            .map(str::to_string)
            .unwrap_or(leaf);
        let borrow: Vec<&str> = attr
            .and_then(|a| a.kv_list("borrow"))
            .map(|v| v.iter().map(|s| s.as_str()).collect())
            .unwrap_or_default();
        let owned: Vec<&str> = attr
            .and_then(|a| a.kv_list("owned"))
            .map(|v| v.iter().map(|s| s.as_str()).collect())
            .unwrap_or_default();
        let mut kinds = Vec::with_capacity(f.params.len());
        for (i, p) in f.params.iter().enumerate() {
            let name = p.name.as_deref().unwrap_or("");
            let is_borrow = borrow.contains(&name);
            let is_owned = owned.contains(&name);
            let ty = sig.params.get(i).cloned().unwrap_or(CTy::I32);
            let is_str = ty == CTy::Str || matches!(&ty, CTy::Ref(inner, _) if **inner == CTy::Str);
            let kind = if is_str && is_borrow {
                ExternKind::BorrowStr
            } else if matches!(ty, CTy::Ptr(_)) && is_owned {
                ExternKind::OwnedPtr
            } else if matches!(ty, CTy::Ptr(_)) && is_borrow {
                ExternKind::BorrowPtr
            } else {
                ExternKind::Value
            };
            kinds.push(kind);
        }
        let ext = ExternSig {
            symbol: symbol.clone(),
            kinds,
            params: sig.params.clone(),
            ret: sig.ret.clone(),
        };
        // P13：同符号只生成一份 C 声明（sema 已保证异签名会报错）
        if !self.extern_decls.contains_key(&symbol) {
            let decl = extern_c_decl(&ext);
            self.extern_decls.insert(symbol, decl);
        }
        self.externs.insert(f.name.clone(), ext);
    }

    // ---- 输出 -------------------------------------------------------------

    fn emit(&mut self, prog: &Program) {
        self.out.push_str(
            "/* 由 lx 生成（M4.4） */\n\
             /* glibc 在 -std=c99 下默认隐藏 POSIX 声明，clock_gettime / nanosleep\n\
                会变成隐式声明（Linux 上整份产物编不过）；macOS 的 libc 不要求。\n\
                必须写在所有 #include 之前。 */\n\
             #if defined(__linux__) && !defined(_POSIX_C_SOURCE)\n\
             #define _POSIX_C_SOURCE 200809L\n\
             #endif\n\
             #include <stdint.h>\n\
             #include <stdbool.h>\n\
             #include <stdio.h>\n\
             #include <stdlib.h>\n\
             #include <string.h>\n\
             #include <errno.h>\n\
             #include <setjmp.h>\n\
             #include <pthread.h>\n\
             #include <unistd.h>\n\
             #include <time.h>\n\
             /* 浮点方法 sqrt/pow/floor/ceil 走 libm；-lm 在链接期补 */\n\
             #include <math.h>\n\
             /* Windows：MinGW 没有 sysconf/_SC_NPROCESSORS_ONLN，核数改用 Win32 */\n\
             #ifdef _WIN32\n\
             #define WIN32_LEAN_AND_MEAN\n\
             #define NOMINMAX\n\
             #include <windows.h>\n\
             #endif\n\n\
             typedef struct lx_closure { void *fn; void *env; } lx_closure;\n\
             typedef struct lx_str { const char *data; int64_t len; } lx_str;\n\
             /* §9 清理报告：定长、不分配、槽位满后只计数 */\n\
             enum { LX_CK_RELEASE = 1, LX_CK_CLOSE = 2, LX_CK_PANIC = 3, LX_CK_STALL = 4 };\n\
             typedef struct lx_cleanup_rec { uint16_t site; uint8_t kind; int32_t code; } lx_cleanup_rec;\n\
             #define LX_CLEANUP_SLOTS 8\n\
             typedef struct lx_cleanup_report {\n\
                 lx_cleanup_rec slot[LX_CLEANUP_SLOTS];\n\
                 uint8_t len;\n\
                 uint32_t overflow;\n\
                 lx_str panic_msg;   /* §9.2 first_panic：首个清理期 Panic 的载荷 */\n\
                 uint8_t has_panic;\n\
                 uint8_t cancelled;  /* §10.1/§10.4：取消不是失败，不计入 total() */\n\
             } lx_cleanup_report;\n\
             static void lx_cleanup_push(lx_cleanup_report *r, uint16_t site, uint8_t kind, int32_t code) {\n\
                 if (r->len < LX_CLEANUP_SLOTS) {\n\
                     r->slot[r->len].site = site;\n\
                     r->slot[r->len].kind = kind;\n\
                     r->slot[r->len].code = code;\n\
                     r->len += 1;\n\
                 } else { r->overflow += 1; }\n\
             }\n\
             static uint32_t lx_cleanup_total(const lx_cleanup_report *r) {\n\
                 return (uint32_t)r->len + r->overflow;\n\
             }\n\
             /* §9.3 站点表项：记录里只存编号，字符串都指向静态存储 */\n\
             typedef struct lx_site { const char *file; uint32_t line; const char *ty; const char *path; const char *note; } lx_site;\n\
             /*__LX_SITES__*/\n\
             /* §9.3 读取接口：明细只遍历 inline[0..len]，total = len + overflow。\n\
                渲染在读取路径上做（允许分配），清理路径本身永远不格式化字符串。 */\n\
             static uint32_t lx_cleanup_failures(const lx_cleanup_report *r) {\n\
                 return (uint32_t)r->len;\n\
             }\n\
             static uint32_t lx_cleanup_overflow(const lx_cleanup_report *r) {\n\
                 return r->overflow;\n\
             }\n\
             static const char *lx_cleanup_kind_name(uint8_t k) {\n\
                 switch (k) {\n\
                     case LX_CK_RELEASE: return \"release\";\n\
                     case LX_CK_CLOSE: return \"close\";\n\
                     case LX_CK_PANIC: return \"panic\";\n\
                     case LX_CK_STALL: return \"stall\";\n\
                     default: return \"?\";\n\
                 }\n\
             }\n\
             static void lx_gc_root_add(void *p);
static void *lx_gc_new(size_t n);\n\
             /* §9.3 站点表项：记录里只存编号，字符串都指向静态存储 */\n\
             /* 第 i 条明细渲染成一行：`<kind> <file>:<line> <type>.<path> code=<c>`。\n\
                越界返回空串；site 编号越界（表满退化）落到 0 号「未知」条目。 */\n\
             static int lx_cleanup_fmt_rec(const lx_cleanup_rec *rec, char *buf, int cap) {\n\
                 const lx_site *st = (rec->site < LX_SITE_COUNT) ? &lx_sites[rec->site] : &lx_sites[0];\n\
                 int n;\n\
                 if (st->ty[0] && st->path[0]) {\n\
                     n = snprintf(buf, (size_t)cap, \"%s %s:%u %s.%s code=%d\",\n\
                                  lx_cleanup_kind_name(rec->kind), st->file, (unsigned)st->line,\n\
                                  st->ty, st->path, (int)rec->code);\n\
                 } else if (st->ty[0]) {\n\
                     n = snprintf(buf, (size_t)cap, \"%s %s:%u %s code=%d\",\n\
                                  lx_cleanup_kind_name(rec->kind), st->file, (unsigned)st->line,\n\
                                  st->ty, (int)rec->code);\n\
                 } else {\n\
                     n = snprintf(buf, (size_t)cap, \"%s %s:%u code=%d\",\n\
                                  lx_cleanup_kind_name(rec->kind), st->file, (unsigned)st->line,\n\
                                  (int)rec->code);\n\
                 }\n\
                 if (n < 0) { n = 0; }\n\
                 if (n > cap - 1) { n = cap - 1; }\n\
                 return n;\n\
             }\n\
             static lx_str lx_cleanup_detail(const lx_cleanup_report *r, int32_t i) {\n\
                 if (i < 0 || (uint32_t)i >= (uint32_t)r->len) { return (lx_str){ \"\", INT64_C(0) }; }\n\
                 char buf[256];\n\
                 int n = lx_cleanup_fmt_rec(&r->slot[i], buf, (int)sizeof buf);\n\
                 char *p = lx_gc_new((size_t)n + 1);\n\
                 if (!p) { fprintf(stderr, \"panic: out of memory\\n\"); exit(1); }\n\
                 memcpy(p, buf, (size_t)n + 1);\n\
                 return (lx_str){ p, n };\n\
             }\n\
             static lx_str lx_cleanup_panic_msg(const lx_cleanup_report *r) {\n\
                 return r->has_panic ? r->panic_msg : (lx_str){ \"\", INT64_C(0) };\n\
             }\n\
             /* 报告的使用方（进程退出钩子、测试）统一渲染：结构化事实在这里变成日志 */\n\
             static void lx_cleanup_render(const lx_cleanup_report *r, FILE *f) {\n\
                 for (uint32_t i = 0; i < (uint32_t)r->len; i += 1) {\n\
                     lx_str d = lx_cleanup_detail(r, (int32_t)i);\n\
                     fprintf(f, \"cleanup: %.*s\\n\", (int)d.len, d.data);\n\
                 }\n\
                 if (r->overflow > 0) {\n\
                     fprintf(f, \"cleanup: %u more failures (details dropped)\\n\", r->overflow);\n\
                 }\n\
                 if (r->has_panic) {\n\
                     fprintf(f, \"cleanup: panic: %.*s\\n\", (int)r->panic_msg.len, r->panic_msg.data);\n\
                 }\n\
             }\n\
             /* §9.4 spill：调用方在**清理之外**显式开启的堆收集——把当前函数的报告\n\
                整体并入进程级存储（每份报告各自的明细全保留）并清空源报告。malloc\n\
                只发生在这条路径上，清理路径本身仍然不分配；分配失败退化为只计数。 */\n\
             static lx_cleanup_report *lx_spill_reports = NULL;\n\
             static uint32_t lx_spill_count = 0, lx_spill_cap = 0;\n\
             static uint32_t lx_spill_overflow = 0;\n\
             /* 多线程（§17.1）：工作线程的函数收尾都可能 spill，表与计数加锁 */\n\
             static pthread_mutex_t lx_spill_mtx = PTHREAD_MUTEX_INITIALIZER;\n\
             static int32_t lx_cleanup_spill(lx_cleanup_report *r) {\n\
                 int32_t total = (int32_t)lx_cleanup_total(r);\n\
                 if (total == 0) { return 0; }\n\
                 pthread_mutex_lock(&lx_spill_mtx);\n\
                 if (lx_spill_count == lx_spill_cap) {\n\
                     uint32_t nc = lx_spill_cap ? lx_spill_cap * 2 : 8;\n\
                     lx_cleanup_report *np = (lx_cleanup_report *)malloc((size_t)nc * sizeof(lx_cleanup_report));\n\
                     if (!np) {\n\
                         lx_spill_overflow += (uint32_t)total;\n\
                         r->len = 0; r->overflow = 0; r->has_panic = 0;\n\
                         pthread_mutex_unlock(&lx_spill_mtx);\n\
                         return total;\n\
                     }\n\
                     if (lx_spill_reports) {\n\
                         memcpy(np, lx_spill_reports, (size_t)lx_spill_count * sizeof(lx_cleanup_report));\n\
                         free(lx_spill_reports);\n\
                     }\n\
                     lx_spill_reports = np;\n\
                     lx_spill_cap = nc;\n\
                 }\n\
                 lx_cleanup_report *dst = &lx_spill_reports[lx_spill_count];\n\
                 *dst = *r;\n\
                 /* ② §5.4：载荷借用 `lx_panic_msg`（GC 根持有），不复制、不接管所有权\n\
                    ——spill 记录只持一份切片，谁都不释放它。 */\n\
                 lx_spill_count += 1;\n\
                 r->len = 0; r->overflow = 0; r->has_panic = 0;\n\
                 r->panic_msg = (lx_str){ \"\", INT64_C(0) };\n\
                 pthread_mutex_unlock(&lx_spill_mtx);\n\
                 return total;\n\
             }\n\
             static uint32_t lx_cleanup_spilled_total(void) {\n\
                 uint32_t n = lx_spill_overflow;\n\
                 for (uint32_t j = 0; j < lx_spill_count; j += 1) {\n\
                     n += lx_cleanup_total(&lx_spill_reports[j]);\n\
                 }\n\
                 return n;\n\
             }\n\
             static const lx_cleanup_rec *lx_spill_find(int32_t i) {\n\
                 if (i < 0) { return NULL; }\n\
                 uint32_t idx = (uint32_t)i;\n\
                 uint32_t n = 0;\n\
                 for (uint32_t j = 0; j < lx_spill_count; j += 1) {\n\
                     const lx_cleanup_report *cur = &lx_spill_reports[j];\n\
                     if (idx < n + (uint32_t)cur->len) { return &cur->slot[idx - n]; }\n\
                     n += cur->len;\n\
                 }\n\
                 return NULL;\n\
             }\n\
             static lx_str lx_cleanup_spilled_detail(int32_t i) {\n\
                 const lx_cleanup_rec *rec = lx_spill_find(i);\n\
                 if (!rec) { return (lx_str){ \"\", INT64_C(0) }; }\n\
                 char buf[256];\n\
                 int n = lx_cleanup_fmt_rec(rec, buf, (int)sizeof buf);\n\
                 char *p = lx_gc_new((size_t)n + 1);\n\
                 if (!p) { fprintf(stderr, \"panic: out of memory\\n\"); exit(1); }\n\
                 memcpy(p, buf, (size_t)n + 1);\n\
                 return (lx_str){ p, n };\n\
             }\n\
             /* §9.5 进程退出钩子：main 正常返回后把堆收集渲染到 stderr，每份并入的\n\
                报告各走一遍 lx_cleanup_render。panic 退出（exit 101）不经过这里——\n\
                panic 消息自身已经打印，且报告还挂在各自函数的栈帧里。 */\n\
             static void lx_cleanup_exit_hook(void) {\n\
                 if (lx_spill_count == 0 && lx_spill_overflow == 0) { return; }\n\
                 for (uint32_t j = 0; j < lx_spill_count; j += 1) {\n\
                     lx_cleanup_render(&lx_spill_reports[j], stderr);\n\
                 }\n\
                 if (lx_spill_overflow > 0) {\n\
                     fprintf(stderr, \"cleanup: %u more failures (details dropped)\\n\", lx_spill_overflow);\n\
                 }\n\
             }\n\
             static void lx_cleanup_spill_free(void) {\n\
                 /* ② §5.4：spill 记录里的载荷只是借用，不归它释放 */\n\
                 free(lx_spill_reports);\n\
                 lx_spill_reports = NULL;\n\
                 lx_spill_count = 0;\n\
                 lx_spill_cap = 0;\n\
             }\n\
             /* §5 Panic：清理期的 Panic 被延迟——记录后继续释放，全部处理完再重抛。\n\
                `lx_panicking` 为真表示已有 Panic 在传播（尚未到顶层），此时再 Panic\n\
                即 §5.3 的双重 Panic，直接 abort，不再尝试展开。 */\n\
             typedef struct lx_unwind_frame {\n\
                 struct lx_unwind_frame *prev;\n\
                 jmp_buf jb;\n\
                 void *payload;         /* §9 阶段 1：本帧值槽区起点（无值槽时为 NULL） */\n\
                 uint32_t water;        /* 进帧时的 arena 水位（回收用） */\n\
                 unsigned char on_heap; /* 值槽区退化走 malloc 时为 1 */\n\
             } lx_unwind_frame;\n\
             static __thread lx_unwind_frame *lx_unwind_top;\n\
             /* §9 阶段 1：帧值槽 arena。值槽是静态存储期：C11 7.13.2.1 规定\n\
                setjmp/longjmp 之间被修改过的自动存储期变量值不定，arena 不走这条，\n\
                longjmp 回来后读到的必定是最后写进去的值——-O1/-O2 下聚合量\n\
                打垃圾值的老缺陷就这么止血。 */\n\
             #define LX_FRAME_ARENA (64u * 1024u)\n\
             static __thread unsigned char lx_frame_arena[LX_FRAME_ARENA];\n\
             static __thread uint32_t lx_frame_used;\n\
             /* 早退路径（return/break/continue）的待回收帧：先出链，清理序列还要读值槽 */\n\
             #define LX_FRAME_RETIRE_MAX 64\n\
             static __thread lx_unwind_frame *lx_frame_retire[LX_FRAME_RETIRE_MAX];\n\
             static __thread int lx_frame_retire_n;\n\
             /* ③ §9 阶段 5：帧结构体的读写必须走 volatile 指针。它是在 setjmp\n\
             之后被写、longjmp 之后被读的自动变量，C11 7.13.2.1p3 规定这种\n\
             变量的值不确定；clang -O1 会把「读到不确定值」当 UB 优化，把\n\
             `lx_frame_release` 之后的清理序列整段删成 `ud2`（实测：函数级单帧\n\
             形态下 -O1/-O2 直接 SIGILL，而 -O0 与 -fsanitize=undefined 反而\n\
             能跑）。读写落在内存里，longjmp 回来后看到的就是最后写进去的值。 */\n\
             static void *lx_frame_enter(lx_unwind_frame *f, size_t n) {\n\
                volatile lx_unwind_frame *vf = f;\n\
                 vf->prev = lx_unwind_top;\n\
                 vf->water = lx_frame_used;\n\
                 vf->on_heap = 0;\n\
                 vf->payload = (void *)0;\n\
                 if (n) {\n\
             uint32_t need = (uint32_t)n;\n\
             if (lx_frame_used + need <= LX_FRAME_ARENA) {\n\
                         vf->payload = lx_frame_arena + lx_frame_used;\n\
                         lx_frame_used += (uint32_t)n;\n\
                     } else {\n\
                         vf->payload = malloc(n);\n\
                         vf->on_heap = 1;\n\
                     }\n\
                 }\n\
                 lx_unwind_top = f;\n\
                 return vf->payload;\n\
             }\n\
             /* stage5: value-slot alloc, never touches lx_unwind_top */\n\
static void *lx_slot_enter(lx_unwind_frame *f, size_t n) {\n\
volatile lx_unwind_frame *vf = f;\n\
                 /* 不写 `vf->prev`：调用方可能是函数级帧（`_lx_fn`，prev 是\n\
                  * 外层链接，形参值槽进来一趟就把 prev 覆盖成自己，函数出口退链\n\
                  * 退到自己 → longjmp 死循环）。单帧块帧的 prev 也没人读——\n\
                  * `restore_unwind_to` 的单帧层只 `lx_slot_exit`，chained 层走\n\
                  * `lx_frame_enter` 自己写 prev。 */\n\
                 vf->water = lx_frame_used;\n\
                 vf->on_heap = 0;\n\
                 vf->payload = (void *)0;\n\
                 if (n) {\n\
             uint32_t need = (uint32_t)n;\n\
             if (lx_frame_used + need <= LX_FRAME_ARENA) {\n\
                         vf->payload = lx_frame_arena + lx_frame_used;\n\
                         lx_frame_used += (uint32_t)n;\n\
                     } else {\n\
                         vf->payload = malloc(n);\n\
                         vf->on_heap = 1;\n\
                     }\n\
                 }\n\
                 return vf->payload;\n\
             }\n\
             /* 出链：只动控制流链，值槽留到清理跑完再回收（§9 阶段 1 的不变式） */\n\
             static void lx_frame_pop(void) { volatile lx_unwind_frame *vf = lx_unwind_top; lx_unwind_top = vf->prev; }\n\
             static void lx_frame_release(lx_unwind_frame *f) {\n\
                volatile lx_unwind_frame *vf = f;\n\
                 if (vf->on_heap && vf->payload) {\n\
                     free(vf->payload);\n\
                     vf->payload = (void *)0;\n\
                     vf->on_heap = 0;\n\
                 } else if (vf->water < lx_frame_used) {\n\
                     lx_frame_used = vf->water;\n\
                 }\n\
             }\n\
             /* 早退：先出链（控制流不再回本块），值槽挂进 retire 列表 */\n\
                          /* stage5: early block exit only retires the slot frame */\n\
static void lx_slot_exit(lx_unwind_frame *f) {\n\
                 if (lx_frame_retire_n < LX_FRAME_RETIRE_MAX) {\n\
                     lx_frame_retire[lx_frame_retire_n++] = f;\n\
                 } else {\n\
                     lx_frame_release(f);\n\
                 }\n\
             }\n\
             static void lx_frame_exit(void) {\n\
                 volatile lx_unwind_frame *vf = lx_unwind_top;\n\
                 lx_unwind_top = vf->prev;\n\
                 lx_slot_exit((lx_unwind_frame *)vf);\n\
             }\n\
             static void lx_frame_retire_flush(void) {\n\
                 while (lx_frame_retire_n > 0) {\n\
                     lx_frame_release(lx_frame_retire[--lx_frame_retire_n]);\n\
                 }\n\
             }\n\
             static __thread int lx_panicking;\n\
             static __thread lx_str lx_panic_msg;\n\
             static void lx_panic_rethrow(void) {\n\
                 if (lx_unwind_top) longjmp(lx_unwind_top->jb, 1);\n\
                 fflush(stderr);\n\
                 fprintf(stderr, \"panic: %.*s\\n\", (int)lx_panic_msg.len, lx_panic_msg.data);\n\
                 exit(101);\n\
             }\n\
             static void lx_panic_raise(lx_str msg) {\n\
                 if (lx_panicking) {\n\
                     fflush(stderr);\n\
                     fprintf(stderr, \"panic during cleanup: %.*s\\n\", (int)msg.len, msg.data);\n\
                     abort();\n\
                 }\n\
                 lx_panicking = 1;\n\
                 lx_panic_msg = msg;\n\
                 if (msg.data) lx_gc_root_add((void *)msg.data);\n\
                 lx_panic_rethrow();\n\
             }\n\
             /* 保护边界捕获到 Panic：写一条 DropPanicked，首个载荷存进报告（§5.2、§9.2） */\n\
             static void lx_cleanup_caught(lx_cleanup_report *r, uint16_t site) {\n\
                 if (!r->has_panic) {\n\
                     lx_cleanup_push(r, site, LX_CK_PANIC, 0);\n\
                     r->has_panic = 1;\n\
                     r->panic_msg = lx_panic_msg;\n\
                 }\n\
             }\n\
             /* §5.1 / §8.3 单次释放的保护边界：失败或 Panic 都不得中断同一计划中的其它释放 */\n\
             #define LX_GUARD(rep, site, call) \\\n\
                 do { \\\n\
                     lx_unwind_frame _lx_g; \\\n\
                     _lx_g.prev = lx_unwind_top; \\\n\
                     lx_unwind_top = &_lx_g; \\\n\
                     if (lx_setjmp(_lx_g.jb) == 0) { call; lx_unwind_top = _lx_g.prev; } \\\n\
                     else { lx_unwind_top = _lx_g.prev; lx_cleanup_caught(&(rep), (site)); } \\\n\
                 } while (0)\n\
             /* 清理计划跑完后，把延迟的 Panic 继续向上抛（§5.2） */\n\
             #define LX_RETHROW_IF_PANICKING() do { if (lx_panicking) lx_panic_rethrow(); } while (0)\n\
             /* ② §5.1：非 void 函数体的正常出口是块尾的 `return`，展开出口必
\
                走 rethrow——函数末尾永远到不了。包成宏，以后换实现只改一处。 */\n\
             #define lx_unreachable_end() __builtin_unreachable()\n\n             /* ② 块级降落垫每次进块都要 `setjmp`。glibc/macOS 的 `setjmp` 会
\n                额外保存信号屏蔽字（两次系统调用），热循环里把它变成 10 倍以上
\n                开销；`_setjmp` 只存寄存器，与 `longjmp` 配对使用完全等价。 */
\n             #if defined(_WIN32)\n\
             /* MinGW 的 `_setjmp` 是两参内建（`__intrinsic_setjmpex`），一参写法编不过；\n\
                Windows 上退回标准 `setjmp`（它本来就只存寄存器，没有 glibc 的信号屏蔽字开销）。 */\n\
             #define lx_setjmp(b) setjmp(b)\n\
             #else\n\
             #define lx_setjmp(b) _setjmp(b)\n\
             #endif\n\
             /* §5.1：清理路径读局部量必须走 volatile 重载。longjmp 回来后，\n\
                被赋值过的非 volatile 自动变量的值按 C 标准是不确定的：clang\n\
                -O2 会把「只在一侧赋值」的局部量留在寄存器里，展开回来读到\n\
                的就是野指针（② 实测：任务句柄变成栈地址，释放时 UAF）。\n\
                这些局部量的地址已经被析构调用取走（落栈），volatile 重载\n\
                保证从内存里取。 */\n\
             #define LX_RELOAD(v) (*(__typeof__(v) volatile *)&(v))\n\
             /* 后面的字符串/切片 helper 要用托管分配口，而 GC 运行时更靠后输出，\n\
                这里先行声明。 */\n\
             static void *lx_gc_new(size_t n);\n\
             static int64_t lx_str_len(lx_str s) { return s.len; }\n\
             static bool lx_str_eq(lx_str a, lx_str b) {\n\
                 if (a.len != b.len) return false;\n\
                 return a.len == 0 || memcmp(a.data, b.data, (size_t)a.len) == 0;\n\
             }\n\
             /* Map/Set 键设计 v1 §4.2：哈希混合。标量哈希的核心是 lx_mix64；\n\
                内建 hash 方法与运行时的 lx_hash_<K> 用同一套，保证\n\
                「同一份值算出的哈希一致」。种子固定（v1 不做随机化，设计稿 §11）。 */\n\
             #define LX_HASH_SEED 0x9E3779B97F4A7C15ULL\n\
             static uint64_t lx_mix64(uint64_t x) {\n\
                 x ^= x >> 33; x *= 0xff51afd7ed558ccdULL; x ^= x >> 33;\n\
                 return x;\n\
             }\n\
             /* 浮点键按位混合（设计稿 §12-3）：截断成整数会让 1.5 与 1.0 同桶。\n\
                -0.0 与 0.0 相等，位模式先归一，否则相等的键哈希不同。 */\n\
             static uint64_t lx_f64_bits(double v) {\n\
                 uint64_t u; if (v == 0.0) v = 0.0; memcpy(&u, &v, sizeof u); return u;\n\
             }\n\
             /* 字符串哈希：FNV-1a，初始值取 seed */\n\
             static uint64_t lx_str_hash_seeded(lx_str s, uint64_t seed) {\n\
                 uint64_t h = seed;\n\
                 for (int64_t i = 0; i < s.len; i += 1) { h ^= (unsigned char)s.data[i]; h *= 1099511628211ULL; }\n\
                 return h;\n\
             }\n\
             static int32_t lx_str_cmp(lx_str a, lx_str b) {\n\
                 int64_t n = a.len < b.len ? a.len : b.len;\n\
                 for (int64_t i = 0; i < n; i += 1) {\n\
                     unsigned char x = (unsigned char)a.data[i];\n\
                     unsigned char y = (unsigned char)b.data[i];\n\
                     if (x != y) return x < y ? -1 : 1;\n\
                 }\n\
                 if (a.len < b.len) return -1;\n\
                 if (a.len > b.len) return 1;\n\
                 return 0;\n\
             }\n\
             static lx_str lx_str_concat(lx_str a, lx_str b) {\n\
                 int64_t n = a.len + b.len;\n\
                 char *p = lx_gc_new((size_t)n + 1);\n\
                 if (!p) { fprintf(stderr, \"panic: out of memory\\n\"); exit(1); }\n\
                 memcpy(p, a.data, (size_t)a.len);\n\
                 memcpy(p + a.len, b.data, (size_t)b.len);\n\
                 p[n] = '\\0';\n\
                 return (lx_str){ p, n };\n\
             }\n\
             static lx_str lx_str_slice(lx_str s, int64_t lo, int64_t hi) {\n\
                 if (lo < 0 || hi < lo || hi > s.len) { fprintf(stderr, \"panic: string slice out of bounds\\n\"); exit(1); }\n\
                 return (lx_str){ s.data + lo, hi - lo };\n\
             }\n\
             static lx_str lx_str_from_i64(int64_t v) {\n\
                 char buf[32];\n\
                 int n = snprintf(buf, sizeof buf, \"%lld\", (long long)v);\n\
                 char *p = lx_gc_new((size_t)n + 1);\n\
                 if (!p) { fprintf(stderr, \"panic: out of memory\\n\"); exit(1); }\n\
                 memcpy(p, buf, (size_t)n + 1);\n\
                 return (lx_str){ p, n };\n\
             }\n\
             static lx_str lx_str_from_u64(uint64_t v) {\n\
                 char buf[32];\n\
                 int n = snprintf(buf, sizeof buf, \"%llu\", (unsigned long long)v);\n\
                 char *p = lx_gc_new((size_t)n + 1);\n\
                 if (!p) { fprintf(stderr, \"panic: out of memory\\n\"); exit(1); }\n\
                 memcpy(p, buf, (size_t)n + 1);\n\
                 return (lx_str){ p, n };\n\
             }\n\
             static lx_str lx_str_from_f64(double v) {\n\
                 char buf[32];\n\
                 int n = snprintf(buf, sizeof buf, \"%g\", v);\n\
                 char *p = lx_gc_new((size_t)n + 1);\n\
                 if (!p) { fprintf(stderr, \"panic: out of memory\\n\"); exit(1); }\n\
                 memcpy(p, buf, (size_t)n + 1);\n\
                 return (lx_str){ p, n };\n\
             }\n\
             /* 码点 → UTF-8 字符串。非法码点（代理区 / > 0x10FFFF）落成 U+FFFD。 */\n\
             static lx_str lx_str_from_cp(uint32_t cp) {\n\
                 char buf[4];\n\
                 int n;\n\
                 if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) cp = 0xFFFD;\n\
                 if (cp < 0x80) {\n\
                     buf[0] = (char)cp; n = 1;\n\
                 } else if (cp < 0x800) {\n\
                     buf[0] = (char)(0xC0 | (cp >> 6));\n\
                     buf[1] = (char)(0x80 | (cp & 0x3F));\n\
                     n = 2;\n\
                 } else if (cp < 0x10000) {\n\
                     buf[0] = (char)(0xE0 | (cp >> 12));\n\
                     buf[1] = (char)(0x80 | ((cp >> 6) & 0x3F));\n\
                     buf[2] = (char)(0x80 | (cp & 0x3F));\n\
                     n = 3;\n\
                 } else {\n\
                     buf[0] = (char)(0xF0 | (cp >> 18));\n\
                     buf[1] = (char)(0x80 | ((cp >> 12) & 0x3F));\n\
                     buf[2] = (char)(0x80 | ((cp >> 6) & 0x3F));\n\
                     buf[3] = (char)(0x80 | (cp & 0x3F));\n\
                     n = 4;\n\
                 }\n\
                 char *p = lx_gc_new((size_t)n + 1);\n\
                 if (!p) { fprintf(stderr, \"panic: out of memory\\n\"); exit(1); }\n\
                 memcpy(p, buf, (size_t)n);\n\
                 p[n] = '\\0';\n\
                 return (lx_str){ p, n };\n\
             }\n\
             /* 码点数组 → UTF-8 字符串（`str::from_chars`）。一次分配：先算总字节数。 */\n\
             static lx_str lx_str_from_cps(const void *data, int64_t n) {\n\
                 const uint32_t *cs = (const uint32_t *)data;\n\
                 int64_t total = 0, k = 0, i;\n\
                 for (i = 0; i < n; i++) {\n\
                     uint32_t cp = cs[i];\n\
                     if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) cp = 0xFFFD;\n\
                     total += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;\n\
                 }\n\
                 char *p = lx_gc_new((size_t)total + 1);\n\
                 if (!p) { fprintf(stderr, \"panic: out of memory\\n\"); exit(1); }\n\
                 for (i = 0; i < n; i++) {\n\
                     uint32_t cp = cs[i];\n\
                     if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) cp = 0xFFFD;\n\
                     if (cp < 0x80) {\n\
                         p[k++] = (char)cp;\n\
                     } else if (cp < 0x800) {\n\
                         p[k++] = (char)(0xC0 | (cp >> 6));\n\
                         p[k++] = (char)(0x80 | (cp & 0x3F));\n\
                     } else if (cp < 0x10000) {\n\
                         p[k++] = (char)(0xE0 | (cp >> 12));\n\
                         p[k++] = (char)(0x80 | ((cp >> 6) & 0x3F));\n\
                         p[k++] = (char)(0x80 | (cp & 0x3F));\n\
                     } else {\n\
                         p[k++] = (char)(0xF0 | (cp >> 18));\n\
                         p[k++] = (char)(0x80 | ((cp >> 12) & 0x3F));\n\
                         p[k++] = (char)(0x80 | ((cp >> 6) & 0x3F));\n\
                         p[k++] = (char)(0x80 | (cp & 0x3F));\n\
                     }\n\
                 }\n\
                 p[k] = '\\0';\n\
                 return (lx_str){ p, total };\n\
             }\n\
             static uint8_t lx_str_at(lx_str s, int64_t i) {\n\
                 if (i < 0 || i >= s.len) { fprintf(stderr, \"panic: string index out of bounds\\n\"); exit(1); }\n\
                 return (uint8_t)s.data[i];\n\
             }\n\n",
        );
        /* 一次性文件读写 / 标准输入（§17.x）：只做「打开 → 读写 → 关闭」，
        不暴露长生命周期句柄，因此不接入 MustClose / drop 体系。
        返回 0 = 成功；1 = EOF（`read_line` 专用）；非 0 = 失败，消息写进 *msg。 */
        self.out.push_str(
            r#"
/* 路径拷成 C 字符串：lx_str 允许来自切片（不保证 NUL 结尾） */
static char *lx_io_cstr(lx_str s) {
    char *p = lx_gc_new((size_t)s.len + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    if (s.len > 0) memcpy(p, s.data, (size_t)s.len);
    p[s.len] = '\0';
    return p;
}

/* errno → 分类码：1 文件不存在 / 2 无权限 / 3 其它 */
static int32_t lx_io_class(int32_t e) {
    if (e == ENOENT) return 1;
    if (e == EACCES || e == EPERM) return 2;
    return 3;
}

/* 失败消息 `<动作>: <strerror>: <路径>`：lx 侧当 Err 载荷直接打印 */
static lx_str lx_io_msg(const char *what, lx_str path, int32_t e) {
    const char *d = strerror(e);
    int64_t wn = (int64_t)strlen(what);
    int64_t dn = (int64_t)strlen(d);
    int64_t n = wn + 2 + dn + 2 + path.len;
    char *p = lx_gc_new((size_t)n + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memcpy(p, what, (size_t)wn);
    memcpy(p + wn + 2, d, (size_t)dn);
    if (path.len > 0) memcpy(p + wn + 2 + dn + 2, path.data, (size_t)path.len);
    p[wn] = ':'; p[wn + 1] = ' ';
    p[wn + 2 + dn] = ':'; p[wn + 2 + dn + 1] = ' ';
    p[n] = '\0';
    return (lx_str){ p, n };
}

static int32_t lx_io_read_file(lx_str path, lx_str *out, lx_str *msg) {
    int32_t e = 0;
    size_t cap = 4096, len = 0, got = 0;
    char *buf = (char *)malloc(cap);
    FILE *f = fopen(lx_io_cstr(path), "rb");
    if (!f) { free(buf); e = errno; *msg = lx_io_msg("read", path, e); return lx_io_class(e); }
    if (!buf) { fclose(f); *msg = lx_io_msg("read", path, ENOMEM); return 3; }
    for (;;) {
        if (len == cap) {
            size_t nc = cap * 2;
            char *nb = (char *)realloc(buf, nc);
            if (!nb) { free(buf); fclose(f); *msg = lx_io_msg("read", path, ENOMEM); return 3; }
            buf = nb; cap = nc;
        }
        got = fread(buf + len, 1, cap - len, f);
        len += got;
        if (got == 0) break;
    }
    if (ferror(f)) e = errno;
    fclose(f);
    if (e != 0) { free(buf); *msg = lx_io_msg("read", path, e); return lx_io_class(e); }
    {
        char *p = lx_gc_new(len + 1);
        if (!p) { free(buf); fprintf(stderr, "panic: out of memory\n"); exit(1); }
        if (len > 0) memcpy(p, buf, len);
        p[len] = '\0';
        free(buf);
        *out = (lx_str){ p, (int64_t)len };
    }
    return 0;
}

static int32_t lx_io_write_file(lx_str path, lx_str data, int32_t append, int64_t *nb, lx_str *msg) {
    int32_t e = 0;
    const char *what = append ? "append" : "write";
    FILE *f = fopen(lx_io_cstr(path), append ? "ab" : "wb");
    if (!f) { e = errno; *msg = lx_io_msg(what, path, e); return lx_io_class(e); }
    if (data.len > 0) {
        size_t w = fwrite(data.data, 1, (size_t)data.len, f);
        if (w < (size_t)data.len) e = errno;
    }
    if (fclose(f) != 0 && e == 0) e = errno;
    if (e != 0) { *msg = lx_io_msg(what, path, e); return lx_io_class(e); }
    *nb = data.len;
    return 0;
}

/* 从 stdin 读一行（不含换行符；CRLF 的 `\r` 也去掉）。
   返回 0 = 读到内容；1 = 已经没有内容（EOF）；3 = 读失败 */
static int32_t lx_io_read_line(lx_str *out, lx_str *msg) {
    size_t cap = 128, len = 0;
    int c = 0;
    int32_t e = 0;
    char *buf = (char *)malloc(cap);
    if (!buf) { *msg = lx_io_msg("read", (lx_str){ "stdin", 5 }, ENOMEM); return 3; }
    fflush(stdout);
    while ((c = fgetc(stdin)) != EOF) {
        if (c == '\n') break;
        if (len == cap) {
            size_t nc = cap * 2;
            char *nb = (char *)realloc(buf, nc);
            if (!nb) { free(buf); *msg = lx_io_msg("read", (lx_str){ "stdin", 5 }, ENOMEM); return 3; }
            buf = nb; cap = nc;
        }
        buf[len++] = (char)c;
    }
    if (c == EOF && ferror(stdin)) e = errno;
    if (e != 0) { free(buf); *msg = lx_io_msg("read", (lx_str){ "stdin", 5 }, e); return 3; }
    if (c == EOF && len == 0) { free(buf); return 1; }
    if (len > 0 && buf[len - 1] == '\r') len -= 1;
    {
        char *p = lx_gc_new(len + 1);
        if (!p) { free(buf); fprintf(stderr, "panic: out of memory\n"); exit(1); }
        if (len > 0) memcpy(p, buf, len);
        p[len] = '\0';
        free(buf);
        *out = (lx_str){ p, (int64_t)len };
    }
    return 0;
}

"#,
        );
        /* §9.4 归并 / §10.4 边界汇聚：不分配、O(1)、Panic 只搬引用 */
        self.out.push_str(
            r#"
/* §9.4 归并：子报告并入父报告。明细上界是常数（LX_CLEANUP_SLOTS），
   超出只累加计数，因此整体 O(1)、不分配、不重排；Panic 载荷只搬引用
   （归 GC 根持有，不拷贝也不释放）。最早发生的失败优先保留。 */
static void lx_cleanup_merge(lx_cleanup_report *dst, const lx_cleanup_report *src) {
    uint32_t i;
    if (!dst || !src || dst == src) { return; }
    for (i = 0; i < (uint32_t)src->len; i += 1) {
        if (dst->len < LX_CLEANUP_SLOTS) { dst->slot[dst->len] = src->slot[i]; dst->len += 1; }
        else { dst->overflow += 1; }
    }
    dst->overflow += src->overflow;
    if (src->has_panic && !dst->has_panic) { dst->has_panic = 1; dst->panic_msg = src->panic_msg; }
    if (src->cancelled) { dst->cancelled = 1; }
}

/* §10.4：当前线程上的保护边界（任务体 / 线程体 / 组）报告。函数体在自己的
   出口把本地报告并进来；没有边界时直接丢弃（§10.1 第一行「丢弃」）。
   用 TLS 而不是参数：清理路径不能新增调用约定，也不延长任何对象的生命周期。 */
static __thread lx_cleanup_report *lx_cleanup_sink;

/* 函数体出口：把本地报告并入当前边界。并入后清空源——同一函数有多个出口
   （块尾、提前 return、展开），不清就会重复计数，total() 也就不准了。 */
static void lx_cleanup_flush(lx_cleanup_report *r) {
    if (!r->len && !r->overflow && !r->has_panic && !r->cancelled) { return; }
    if (!lx_cleanup_sink || lx_cleanup_sink == r) { return; }
    lx_cleanup_merge(lx_cleanup_sink, r);
    r->len = 0;
    r->overflow = 0;
    r->has_panic = 0;
    r->cancelled = 0;
    r->panic_msg = (lx_str){ "", INT64_C(0) };
}

"#,
        );
        // C11：GC 运行时。只接管带指针的对象（闭包环境、捕获单元），
        // 字符串/Vec/Map 的数据缓冲仍是普通 malloc，不参与引用扫描。
        // 根集合是显式的栈槽区间（DESIGN §16.1：不做 C 栈保守扫描）；
        // 未标记对象才释放，漏登记只会超额存活，不会提前释放。
        self.out.push_str(
            r#"
#define LX_GC_ON __LX_GC_ON__
/* 空闲链复用会让"读到已释放又被复用的块"变成静默读到零值，ASan 抓不到。
   LX_GC_REUSE=0 退回直接 free，配合 -fsanitize=address 复现悬垂读。 */
#define LX_GC_REUSE __LX_GC_REUSE__
/* C11.2 留下的口径：按累计分配字节触发，而不是按分配次数——缓冲托管之后
   单次分配可以是几 MB，按次数计数会让一整个几何增长序列都堆到下一轮。 */
/* C11.3 按 DESIGN §19.2 改成自适应：回收后按存活堆比例抬阈值，
   H_next = L + max(L × G, M)。比较口径是"已提交字节"而非存活字节
   （§24.7 P1-07：非移动 GC 的堆不缩，只看存活会低估）。
   G = 50%、M = 256KB。§24.7 给 M 的建议初值是 16MiB，那是按服务端堆算的，
   本实现的典型工作集在几 MB 量级，M 取 16MiB 等于永远不回收，所以收敛到
   与初值同量级；G 落在 §24.7 允许的 0.25–1.0 区间内。
   初值可由编译期环境变量 LX_GC_THRESHOLD 覆盖（单位字节，见 parse_gc_threshold）。 */
#define LX_GC_THRESHOLD __LX_GC_THRESHOLD__
#define LX_GC_MIN_GROWTH (1 << 18)
#define LX_GC_GROWTH_PCT 50

/* C11.4：对象头压到一个 size_t（原来 next + size + marked 占 24 字节，是海量
   小字符串场景下开回收反而更占内存的主因）。标记位占用最低位——所有登记尺寸
   都向上取到 16 的倍数，低 4 位天然是 0。侵入式链表一并去掉：对象统一挂在
   lx_gc_objs 数组上，而它原本每次回收都要重建的"排序起点索引"就是同一份表。 */
typedef struct lx_gc_hdr {
    size_t size;
} lx_gc_hdr;
#define LX_GC_MARK 1u
#define LX_GC_BYTES(h) ((h)->size & ~(size_t)LX_GC_MARK)
#define LX_GC_MARKED(h) (((h)->size & (size_t)LX_GC_MARK) != 0)
#define LX_GC_SET_MARKED(h) ((h)->size |= (size_t)LX_GC_MARK)
#define LX_GC_CLR_MARKED(h) ((h)->size &= ~(size_t)LX_GC_MARK)
#define LX_GC_PAYLOAD(o) ((void *)((unsigned char *)(o) + sizeof(lx_gc_hdr)))

static lx_gc_hdr **lx_gc_objs;
static size_t lx_gc_objs_n;
static size_t lx_gc_objs_cap;
/* DESIGN §20.2 固定尺寸等级：16B 起、16B 一级、512B 封顶，超过走裸分配路径。
   清扫下来的块按等级挂进空闲链，链头写在块自己的 payload 里（payload 至少
   16 字节，放得下一个指针）。§24.7 建议"16B 起、约 1.25 倍递增"，但同一份
   建议又要求 16B 对齐，小尺寸段两种取法本来就是同一批数，所以做成等差。 */
#define LX_GC_CLASS_MIN 16
#define LX_GC_CLASS_STEP 16
#define LX_GC_CLASS_MAX 512
#define LX_GC_NCLASSES (LX_GC_CLASS_MAX / LX_GC_CLASS_STEP)
static lx_gc_hdr *lx_gc_free[LX_GC_NCLASSES];
/* C11.5（§20.2 + §24.7）：512B–32KiB 的中对象也走固定档位，不再一块一 malloc。
   下限段用 1.25–1.5 倍级差（640/768/1024/…），避免把 600B 的对象舍入成 4KiB
   ——那是 6 倍内部碎片，比不回收还糟；4KiB 以上一律整页，所以上限段就是
   字面意义的按页分配。超过 32KiB 走独立大对象路径：不 Pool、清扫即 free。 */
#define LX_GC_BIG_MAX ((size_t)32 * 1024)
static const size_t lx_gc_big_sizes[] = { 640, 768, 1024, 1280, 1536, 2048, 3072,
                                          4096, 6144, 8192, 12288, 16384, 24576, 32768 };
#define LX_GC_NBIG 14 /* 与上面 lx_gc_big_sizes 的元素个数一致 */
static lx_gc_hdr *lx_gc_free_big[LX_GC_NBIG];

/* 请求大小 → 能装下它的最小档位；超出 32KiB 返回 -1（走大对象路径） */
static int lx_gc_big_class(size_t size, size_t *want) {
    for (size_t i = 0; i < LX_GC_NBIG; i += 1) {
        if (size <= lx_gc_big_sizes[i]) { *want = lx_gc_big_sizes[i]; return (int)i; }
    }
    return -1;
}

/* 已分配块的尺寸 → 档位。清扫时必须精确匹配：尺寸凑巧落进档位区间不算命中，
   否则会把 5000B 的块挂到 6144B 的链上，下一轮按 6144B 复用就多了 1KB。 */
static int lx_gc_big_exact(size_t size) {
    for (size_t i = 0; i < LX_GC_NBIG; i += 1) {
        if (lx_gc_big_sizes[i] == size) return (int)i;
    }
    return -1;
}
static size_t lx_gc_reused;
static size_t lx_gc_pool_bytes;
static lx_gc_hdr **lx_gc_tab;
static size_t lx_gc_tab_cap;
static size_t lx_gc_live_count(void);

static size_t lx_gc_live;
static size_t lx_gc_committed;
static size_t lx_gc_threshold = LX_GC_THRESHOLD;
/* C11.5（§24.7）：堆上限（字节，0 = 不限）。逼近时强制回收，回收后仍不够就
   终止。用"已提交字节"当口径，不读 RSS——跨平台拿 RSS 要平台分支，
   而 §24.7 要的是"逼近上限就回收"这个行为，不是某个具体的内核计数。 */
static size_t lx_gc_max_heap;
/* §24.8 阻塞点：包住外部 I/O、FFI、锁等待。进入后不再触发回收，退出时补一次。
   单线程非移动 GC 没有"等待该线程"的问题，这里的语义就是"这段时间别回收"：
   阻塞期间新分配的块只进了 keepbuf，回收会把它们连同调用方未登记的指针一起扫掉。
   多线程后 blocking 计数搬到 TLS（lx_gc_t.blocking），只约束本线程的分配。 */
static size_t lx_gc_blocked;
static size_t lx_gc_runs;
static size_t lx_gc_freed;
static size_t lx_gc_peak;
static lx_gc_hdr **lx_gc_wl;
static size_t lx_gc_wl_n;
static size_t lx_gc_wl_cap;
/* —— 多线程改造（§17.1 的运行时前提）——
   原实现假设整个进程只有一个线程：根栈、keepbuf、影子标记栈全是全局变量，
   回收在任意分配点同步发生。多线程后这套同步回收不再成立，v0 采用真正的
   停世握手（TSAN 手跑验证过两级教训）：
   1. 只给分配加锁不够——回收要扫描各线程 keepbuf/根栈 *内容*，mutator
      同时在改对象载荷就是数据竞争（保守扫描读到半截指针还可能漏标）；
   2. "alloc 之后、keep 之前"的空窗里新对象还没进任何根集合，另一线程
      此时启动回收会把它当垃圾收掉（UAF）。
   所以回收必须等**所有**注册线程在安全点停稳（park），期间谁都不许动堆：
   - 共享堆状态（对象表/哈希索引/空闲链/计数器）由 lx_gc_alloc_mtx 保护；
   - 停世协议（want_stop/parked/注册表）由 lx_gc_park_mtx 保护，安全点
     = 每次 GC 操作的出口：mutator 写完缓冲再停车，回收者看到全员停稳
     才开始扫——park 之前的一切写入经 park_mtx 的释放/获取建立
     happens-before，缓冲写本身不需要锁；
   - 执行器的阻塞等待（lx_rt_wait / worker 空闲）记入 safe_blocked：
     等待方不持有任何 GC 状态，等待期间回收可以直接扫它，算"已停稳"。
   lx_gc_mt 在第二个线程注册后置位；单线程程序（今天的全部程序）走
   原来的无锁快路径，行为与开销都不变。 */
typedef struct lx_gc_mark {
    size_t keep;
    size_t top;
} lx_gc_mark;

typedef struct lx_gc_tls {
    void **rb;               /* 根栈：登记成根的栈槽区间 */
    size_t *rw;
    size_t top;
    size_t rcap;
    void **keepbuf;          /* 按值保留缓冲 */
    size_t keep_n;
    size_t keep_cap;
    lx_gc_mark *mstack;      /* 影子标记栈：进入作用域 push、离开 pop */
    size_t msp;
    size_t mcap;
    int blocking;            /* §24.8 阻塞点嵌套计数 */
    struct lx_gc_tls *next;  /* 线程注册表链 */
} lx_gc_tls;

static __thread lx_gc_tls lx_gc_t;
static __thread int lx_gc_tls_ready;
static pthread_mutex_t lx_gc_alloc_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t lx_gc_park_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t lx_gc_park_cv = PTHREAD_COND_INITIALIZER;
static pthread_cond_t lx_gc_resume_cv = PTHREAD_COND_INITIALIZER;
static int lx_gc_want_stop;                  /* 回收者请求：全员到安全点停车 */
static int lx_gc_parked;                     /* 已停车线程数 */
static int lx_gc_safe_blocked;               /* 阻塞在执行器等待点：等价已停稳 */
static int lx_gc_collect_busy;               /* 回收互斥：同一时刻只一个回收者 */
static lx_gc_tls *lx_gc_threads;             /* 注册表：回收时扫每个线程的根 */
static int lx_gc_nthreads;
static pthread_once_t lx_gc_once = PTHREAD_ONCE_INIT;
/* 多线程开关：第二个线程注册后置位（写入发生在该注册持有的锁内）。
   spawn_thread 每次都可能新建线程——读方（锁快路径、安全点）与新线程的
   注册写可以真并发，volatile 只保证可见性不保证原子性（TSAN 手跑抓过），
   这里用 GCC/Clang 内建原子（C99 没有 _Atomic）。单线程程序永远读到 0，
   走无锁快路径。 */
static volatile int lx_gc_mt;
static int lx_gc_mt_load(void) { return __atomic_load_n(&lx_gc_mt, __ATOMIC_ACQUIRE); }

static void lx_gc_lock(void) { if (lx_gc_mt_load()) pthread_mutex_lock(&lx_gc_alloc_mtx); }
static void lx_gc_unlock(void) { if (lx_gc_mt_load()) pthread_mutex_unlock(&lx_gc_alloc_mtx); }

/* 安全点：mutator 在这里响应停世请求。请求在就停车，等回收者放行。
   调用约定：安全点必须放在"该操作全部写入完成之后"——停车即承诺
   之前的写对回收者可见（HB 经 park_mtx）。 */
static void lx_gc_safepoint(void) {
    if (!lx_gc_mt_load() || !lx_gc_tls_ready) return;
    pthread_mutex_lock(&lx_gc_park_mtx);
    if (lx_gc_want_stop) {
        lx_gc_parked += 1;
        pthread_cond_broadcast(&lx_gc_park_cv);
        while (lx_gc_want_stop)
            pthread_cond_wait(&lx_gc_resume_cv, &lx_gc_park_mtx);
        lx_gc_parked -= 1;
        pthread_cond_broadcast(&lx_gc_park_cv);
    }
    pthread_mutex_unlock(&lx_gc_park_mtx);
}

/* 执行器的阻塞等待点（lx_rt_wait / worker 空闲）：等待期间不碰任何 GC
   状态，回收者可以直扫本线程，记入 safe_blocked 等价"已停稳"。
   纪律：标记窗口内不得出现任何 GC 操作——两个窗口之间（醒来 → 撤销
   标记）若停世请求在途，先补停车再继续，杜绝"已停稳"与"正在动堆"
   双重计数。 */
static void lx_gc_mark_waiter(void) {
    pthread_mutex_lock(&lx_gc_park_mtx);
    lx_gc_safe_blocked += 1;
    pthread_cond_broadcast(&lx_gc_park_cv);
    pthread_mutex_unlock(&lx_gc_park_mtx);
}

static void lx_gc_unmark_waiter(void) {
    pthread_mutex_lock(&lx_gc_park_mtx);
    lx_gc_safe_blocked -= 1;
    if (lx_gc_want_stop) {
        lx_gc_parked += 1;
        pthread_cond_broadcast(&lx_gc_park_cv);
        while (lx_gc_want_stop)
            pthread_cond_wait(&lx_gc_resume_cv, &lx_gc_park_mtx);
        lx_gc_parked -= 1;
    }
    pthread_cond_broadcast(&lx_gc_park_cv);
    pthread_mutex_unlock(&lx_gc_park_mtx);
}

/* 共享结构只初始化一次；每线程缓冲在首次触碰 GC 的线程上各自分配 */
static void lx_gc_boot_shared(void) {
    lx_gc_tab_cap = 1024;
    lx_gc_tab = (lx_gc_hdr **)calloc(lx_gc_tab_cap, sizeof(lx_gc_hdr *));
    lx_gc_wl_cap = 128;
    lx_gc_wl = (lx_gc_hdr **)malloc(lx_gc_wl_cap * sizeof(lx_gc_hdr *));
    {
        const char *cap = getenv("LX_GC_MAX_HEAP");
        if (cap) { long v = atol(cap); if (v > 0) lx_gc_max_heap = (size_t)v; }
    }
}

static void lx_gc_tls_init(void) {
    if (lx_gc_tls_ready) return;
    lx_gc_tls_ready = 1;
    pthread_once(&lx_gc_once, lx_gc_boot_shared);
    lx_gc_t.rcap = 128;
    lx_gc_t.rb = (void **)malloc(lx_gc_t.rcap * sizeof(void *));
    lx_gc_t.rw = (size_t *)malloc(lx_gc_t.rcap * sizeof(size_t));
    lx_gc_t.keep_cap = 64;
    lx_gc_t.keepbuf = (void **)malloc(lx_gc_t.keep_cap * sizeof(void *));
    /* 注册进线程表：回收要扫每个线程的根栈与 keepbuf。注册一律持真锁、
       与 mt 开关无关——两个线程同时首次触碰 GC 时，注册表不能写歪。 */
    pthread_mutex_lock(&lx_gc_park_mtx);
    lx_gc_t.next = lx_gc_threads;
    lx_gc_threads = &lx_gc_t;
    lx_gc_nthreads += 1;
    if (lx_gc_nthreads > 1) __atomic_store_n(&lx_gc_mt, 1, __ATOMIC_RELEASE);
    pthread_mutex_unlock(&lx_gc_park_mtx);
}

/* 工作线程退出前调用：先响应可能在途的停世请求（否则回收者会等一个
   永远不会停车的线程），再从注册表摘链、释放私有缓冲。
   之后本线程不得再碰 GC。 */
static void lx_gc_thread_exit(void) {
    if (!lx_gc_tls_ready) return;
    pthread_mutex_lock(&lx_gc_park_mtx);
    while (lx_gc_want_stop) {
        lx_gc_parked += 1;
        pthread_cond_broadcast(&lx_gc_park_cv);
        while (lx_gc_want_stop)
            pthread_cond_wait(&lx_gc_resume_cv, &lx_gc_park_mtx);
        lx_gc_parked -= 1;
        pthread_cond_broadcast(&lx_gc_park_cv);
    }
    lx_gc_tls **pp = &lx_gc_threads;
    while (*pp && *pp != &lx_gc_t) pp = &(*pp)->next;
    if (*pp) *pp = lx_gc_t.next;
    lx_gc_nthreads -= 1;
    pthread_mutex_unlock(&lx_gc_park_mtx);
    lx_gc_tls_ready = 0;
    free(lx_gc_t.rb);
    free(lx_gc_t.rw);
    free(lx_gc_t.keepbuf);
    free(lx_gc_t.mstack);
}

static lx_gc_mark lx_gc_enter(void) {
    lx_gc_mark m;
    m.keep = lx_gc_t.keep_n;
    m.top = lx_gc_t.top;
    return m;
}

static void lx_gc_leave(lx_gc_mark m) {
    if (m.keep < lx_gc_t.keep_n) lx_gc_t.keep_n = m.keep;
    if (m.top < lx_gc_t.top) lx_gc_t.top = m.top;
}

static void lx_gc_scope_push(void) {
    if (!LX_GC_ON) return;
    lx_gc_tls_init();
    if (lx_gc_t.msp == lx_gc_t.mcap) {
        lx_gc_t.mcap = lx_gc_t.mcap * 2 + 16;
        lx_gc_t.mstack = (lx_gc_mark *)realloc(lx_gc_t.mstack, lx_gc_t.mcap * sizeof(lx_gc_mark));
    }
    lx_gc_t.mstack[lx_gc_t.msp++] = lx_gc_enter();
    lx_gc_safepoint();
}

static void lx_gc_scope_pop(void) {
    if (!LX_GC_ON || lx_gc_t.msp == 0) return;
    lx_gc_t.msp -= 1;
    lx_gc_leave(lx_gc_t.mstack[lx_gc_t.msp]);
    lx_gc_safepoint();
}

/* 按值保留：对象刚分配出来、还没落进任何已登记的栈槽时用它兜住。
   缓冲本身在堆上，所以条目永不悬垂，最多是超额存活。 */
static void lx_gc_keep(void *payload) {
    if (!LX_GC_ON || !payload) return;
    lx_gc_tls_init();
    if (lx_gc_t.keep_n == lx_gc_t.keep_cap) {
        lx_gc_t.keep_cap *= 2;
        lx_gc_t.keepbuf = (void **)realloc(lx_gc_t.keepbuf, lx_gc_t.keep_cap * sizeof(void *));
    }
    lx_gc_t.keepbuf[lx_gc_t.keep_n++] = payload;
    /* 出口安全点：写完再停车。alloc→keep 之间没有安全点，本函数若在
       写入前停车，回收者会把刚分配、还没进任何根集合的对象收掉。 */
    lx_gc_safepoint();
}

static size_t lx_gc_hash(const void *payload) {
    size_t x = (size_t)payload;
    x = (x >> 4) * (size_t)0x9e3779b97f4a7c15ULL;
    return x ^ (x >> 29);
}

static lx_gc_hdr **lx_gc_slot(const void *payload) {
    size_t mask = lx_gc_tab_cap - 1;
    size_t i = lx_gc_hash(payload) & mask;
    while (lx_gc_tab[i] && LX_GC_PAYLOAD(lx_gc_tab[i]) != payload)
        i = (i + 1) & mask;
    return &lx_gc_tab[i];
}

/* 登记数组扩容：先留好位置再 malloc，避免分配成功却没地方登记。
   表项本身是 GC 指针，但这份数组只在回收内部使用、每次回收都由分配路径
   重新写满，不参与扫描，所以不需要登记成根。 */
static int lx_gc_obj_reserve(void) {
    if (lx_gc_objs_n + 1 <= lx_gc_objs_cap) return 1;
    size_t nc = lx_gc_objs_cap ? lx_gc_objs_cap * 2 : 64;
    lx_gc_hdr **nx = (lx_gc_hdr **)realloc(lx_gc_objs, nc * sizeof(lx_gc_hdr *));
    if (!nx) return 0;
    lx_gc_objs = nx;
    lx_gc_objs_cap = nc;
    return 1;
}

/* 重建索引：必须遍历存活对象表，不能复用旧表——清扫后旧表里还留着
   已释放对象的指针，照抄会把悬垂表项当成有效对象。 */
static void lx_gc_rebuild(void) {
    size_t n = 1024;
    while (n / 2 < lx_gc_live * 2 + 8) n *= 2;
    lx_gc_hdr **old = lx_gc_tab;
    lx_gc_tab = (lx_gc_hdr **)calloc(n, sizeof(lx_gc_hdr *));
    lx_gc_tab_cap = n;
    size_t mask = n - 1;
    for (size_t k = 0; k < lx_gc_objs_n; k += 1) {
        lx_gc_hdr *h = lx_gc_objs[k];
        size_t j = lx_gc_hash(LX_GC_PAYLOAD(h)) & mask;
        while (lx_gc_tab[j]) j = (j + 1) & mask;
        lx_gc_tab[j] = h;
    }
    free(old);
}

/* 排序起点索引：切片与字符串视图指向对象 *内部*（`v.data + k`、`s.data + lo`），
   按 payload 起点做精确哈希一定查不到。查不到时再二分找 "最后一个起点 <= w"，
   落在 [start, start+size) 内即认定指向该对象。宁多活一轮也不提前释放。 */
static int lx_gc_cmp_start(const void *a, const void *b) {
    const void *pa = LX_GC_PAYLOAD(*(lx_gc_hdr *const *)a);
    const void *pb = LX_GC_PAYLOAD(*(lx_gc_hdr *const *)b);
    if (pa == pb) return 0;
    return pa < pb ? -1 : 1;
}

static void lx_gc_build_starts(void) {
    if (lx_gc_objs_n > 1) qsort(lx_gc_objs, lx_gc_objs_n, sizeof(lx_gc_hdr *), lx_gc_cmp_start);
}

static lx_gc_hdr *lx_gc_find_containing(void *w) {
    size_t lo = 0;
    size_t hi = lx_gc_objs_n;
    while (lo < hi) {
        size_t mid = (lo + hi) / 2;
        if (LX_GC_PAYLOAD(lx_gc_objs[mid]) <= w) lo = mid + 1; else hi = mid;
    }
    if (lo == 0) return 0;
    lx_gc_hdr *h = lx_gc_objs[lo - 1];
    unsigned char *base = (unsigned char *)LX_GC_PAYLOAD(h);
    unsigned char *p = (unsigned char *)w;
    if (p >= base && p < base + LX_GC_BYTES(h)) return h;
    return 0;
}

static void lx_gc_mark_word(void *w) {
    if (!w) return;
    lx_gc_hdr *h = *lx_gc_slot(w);
    if (!h) h = lx_gc_find_containing(w);
    if (!h || LX_GC_MARKED(h)) return;
    LX_GC_SET_MARKED(h);
    if (lx_gc_wl_n == lx_gc_wl_cap) {
        lx_gc_wl_cap *= 2;
        lx_gc_wl = (lx_gc_hdr **)realloc(lx_gc_wl, lx_gc_wl_cap * sizeof(lx_gc_hdr *));
    }
    lx_gc_wl[lx_gc_wl_n++] = h;
}

static void lx_gc_scan(const void *base, size_t words) {
    const unsigned char *p = (const unsigned char *)base;
    size_t w = sizeof(void *);
    for (size_t i = 0; i + w <= words * w; i += w) {
        void *v;
        memcpy(&v, p + i, w);
        lx_gc_mark_word(v);
    }
}

/* M7：挂起任务的持久根（定义与 API 在任务运行时区，回收时扫描） */
static void **lx_gc_proots;
static size_t lx_gc_proots_n, lx_gc_proots_cap;
static pthread_mutex_t lx_gc_proots_mtx = PTHREAD_MUTEX_INITIALIZER;

static void lx_gc_mark_all(void) {
    /* 回收在 lx_gc_alloc_mtx 内进行：注册表此刻不会增删，各线程缓冲静止。
       每个线程各自的 keepbuf 与根栈都要扫——对象由哪个线程分配、根登记在
       哪个线程，与"它现在被谁引用"无关。 */
    for (lx_gc_tls *t = lx_gc_threads; t; t = t->next) {
        lx_gc_scan(t->keepbuf, t->keep_n);
        for (size_t i = 0; i < t->top; i += 1)
            lx_gc_scan(t->rb[i], t->rw[i]);
    }
    /* M7：挂起任务的持久根（定义与 API 在任务运行时区，这里只扫） */
    pthread_mutex_lock(&lx_gc_proots_mtx);
    if (lx_gc_proots_n) lx_gc_scan(lx_gc_proots, lx_gc_proots_n);
    pthread_mutex_unlock(&lx_gc_proots_mtx);
    while (lx_gc_wl_n) {
        lx_gc_hdr *h = lx_gc_wl[--lx_gc_wl_n];
        lx_gc_scan(LX_GC_PAYLOAD(h), LX_GC_BYTES(h) / sizeof(void *));
    }
}

/* 回收本体：必须在 lx_gc_alloc_mtx 内调用（多线程时）。mutator 路径
   （lx_gc_alloc）已持锁，直接走这里；外部触发（blocking_exit、exit 钩子）
   走下面带锁的 lx_gc_collect。 */
static void lx_gc_collect_locked(void) {
    lx_gc_runs += 1;
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) LX_GC_CLR_MARKED(lx_gc_objs[i]);
    lx_gc_wl_n = 0;
    /* 标记之前重建起点索引：上一轮回收之后新分配的对象还没进索引，而视图指针
       要靠它解析；标记结束后不再查这份表，残留的已释放项无害。 */
    lx_gc_build_starts();
    lx_gc_mark_all();
    size_t alive = 0;
    size_t dead = 0;
    /* 数组就地压实：保序，所以压实之后起点索引仍然是排好序的 */
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) {
        lx_gc_hdr *h = lx_gc_objs[i];
        if (LX_GC_MARKED(h)) { lx_gc_objs[alive] = h; alive += 1; } else {
            size_t bs = LX_GC_BYTES(h);
            int c;
            dead += bs + sizeof(lx_gc_hdr);
            if (LX_GC_REUSE && bs <= (size_t)LX_GC_CLASS_MAX) {
                /* 归还同级空闲链，不还给分配器 */
                c = (int)((bs - LX_GC_CLASS_MIN) / LX_GC_CLASS_STEP);
                *(lx_gc_hdr **)LX_GC_PAYLOAD(h) = lx_gc_free[c];
                lx_gc_free[c] = h;
            } else if (LX_GC_REUSE && (c = lx_gc_big_exact(bs)) >= 0) {
                /* 中对象档位：整块留着下次复用（档位大小就是这个块的尺寸） */
                *(lx_gc_hdr **)LX_GC_PAYLOAD(h) = lx_gc_free_big[c];
                lx_gc_free_big[c] = h;
            } else {
                free(h);
            }
        }
    }
    lx_gc_objs_n = alive;
    lx_gc_live = alive;
    lx_gc_committed -= dead;
    lx_gc_freed += dead;
    /* §19.2：下一轮的触发线抬到"当前已提交 + 按比例的增长量" */
    size_t grow = (lx_gc_committed * (size_t)LX_GC_GROWTH_PCT) / 100;
    if (grow < (size_t)LX_GC_MIN_GROWTH) grow = (size_t)LX_GC_MIN_GROWTH;
    lx_gc_threshold = lx_gc_committed + grow;
    lx_gc_rebuild();
}

/* 停世请求查询：必须经 park 锁读（写方在 park 锁内改 want_stop，
   用分配锁去读它 TSAN 会报竞争——两把锁之间没有 happens-before） */
static int lx_gc_stop_requested(void) {
    pthread_mutex_lock(&lx_gc_park_mtx);
    int w = lx_gc_want_stop;
    pthread_mutex_unlock(&lx_gc_park_mtx);
    return w;
}

/* 停世回收：请求全员停车 → 等计数到齐（parked + 安全阻塞的执行器等待者）
   → 扫描回收 → 放行。同一时刻只允许一个回收者；后来者直接返回，触发方
   （alloc 的重评估循环）下一轮再看情况。 */
static void lx_gc_collect_stw(void) {
    lx_gc_lock();
    int empty = !LX_GC_ON || lx_gc_live == 0;
    lx_gc_unlock();
    if (empty) return;
    pthread_mutex_lock(&lx_gc_park_mtx);
    if (lx_gc_collect_busy) {
        pthread_mutex_unlock(&lx_gc_park_mtx);
        return;
    }
    lx_gc_collect_busy = 1;
    lx_gc_want_stop = 1;
    pthread_mutex_unlock(&lx_gc_park_mtx);

    pthread_mutex_lock(&lx_gc_park_mtx);
    /* 回收者自己也可能是注册线程：它不停车，从等式里扣掉 */
    int others = lx_gc_nthreads - (lx_gc_tls_ready ? 1 : 0);
    while (lx_gc_parked + lx_gc_safe_blocked < others)
        pthread_cond_wait(&lx_gc_park_cv, &lx_gc_park_mtx);
    pthread_mutex_unlock(&lx_gc_park_mtx);

    /* 全员停稳后无人争用分配锁，但回收本体对共享状态的写入仍要持锁：
       之后其它线程在 alloc_mtx 下读这些计数（触发判断、空表快查）时，
       HB 必须经这把锁建立（TSAN 抓过裸写 live 与后续读的竞争）。 */
    lx_gc_lock();
    lx_gc_collect_locked();
    lx_gc_unlock();

    pthread_mutex_lock(&lx_gc_park_mtx);
    lx_gc_want_stop = 0;
    lx_gc_collect_busy = 0;
    pthread_cond_broadcast(&lx_gc_resume_cv);
    pthread_mutex_unlock(&lx_gc_park_mtx);
}

void lx_gc_collect(void) {
    lx_gc_tls_init();
    lx_gc_collect_stw();
}

/* 内存统计只走 stderr、只在 LX_GC_STATS 非空时输出：DESIGN §19.3 的决议是
   "只提供自动 GC"，不向语言层开放手动回收接口，但允许诊断工具。 */
static void lx_gc_report(void) {
    if (!getenv("LX_GC_STATS")) return;
    fprintf(stderr, "lx gc: runs=%zu live=%zu committed=%zu freed=%zu peak=%zu threshold=%zu reused=%zu pool=%zu blocked=%zu\n",
            lx_gc_runs, lx_gc_live_count(), lx_gc_committed, lx_gc_freed, lx_gc_peak, lx_gc_threshold, lx_gc_reused, lx_gc_pool_bytes, lx_gc_blocked);
}

/* 程序结束统一释放托管对象，让 ASan/valgrind 的输出只剩真正的越界与悬垂。 */
static void lx_gc_free_all(void) {
    lx_gc_lock();
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) free(lx_gc_objs[i]);
    /* 空闲链上的块也要还回去，否则 ASan 只看到一堆假泄漏 */
    for (int c = 0; c < LX_GC_NCLASSES; c += 1) {
        lx_gc_hdr *f = lx_gc_free[c];
        while (f) { lx_gc_hdr *nx = *(lx_gc_hdr **)LX_GC_PAYLOAD(f); free(f); f = nx; }
        lx_gc_free[c] = 0;
    }
    for (size_t c = 0; c < LX_GC_NBIG; c += 1) {
        lx_gc_hdr *f = lx_gc_free_big[c];
        while (f) { lx_gc_hdr *nx = *(lx_gc_hdr **)LX_GC_PAYLOAD(f); free(f); f = nx; }
        lx_gc_free_big[c] = 0;
    }
    lx_gc_live = 0;
    lx_gc_committed = 0;
    lx_gc_objs_n = 0;
    lx_gc_unlock();
}

static size_t lx_gc_live_count(void) { return lx_gc_live; }

static size_t lx_gc_push(void *base, size_t words) {
    size_t top = lx_gc_t.top;
    if (!LX_GC_ON || words == 0) return top;
    lx_gc_tls_init();
    if (lx_gc_t.top == lx_gc_t.rcap) {
        lx_gc_t.rcap *= 2;
        lx_gc_t.rb = (void **)realloc(lx_gc_t.rb, lx_gc_t.rcap * sizeof(void *));
        lx_gc_t.rw = (size_t *)realloc(lx_gc_t.rw, lx_gc_t.rcap * sizeof(size_t));
    }
    lx_gc_t.rb[lx_gc_t.top] = base;
    lx_gc_t.rw[lx_gc_t.top] = words;
    lx_gc_t.top += 1;
    /* 同 keep：根区间登记完成之后才允许停车 */
    lx_gc_safepoint();
    return lx_gc_t.top;
}

static void lx_gc_pop_to(size_t top) {
    if (top < lx_gc_t.top) lx_gc_t.top = top;
    lx_gc_safepoint();
}

/* FFI 稿 P11：读取本线程 errno。`last_error()` 内建发射到这里；不做隐式捕获。 */
static int32_t lx_ffi_last_error(void) {
#if defined(_WIN32)
    return (int32_t)_errno();
#elif defined(__APPLE__)
    return (int32_t)(*__error());
#else
    return (int32_t)(*__errno_location());
#endif
}

/* §24.8 阻塞点（FFI 稿 P15）：外部 I/O、FFI、锁等待期间不触发回收，并告诉
   停世回收者「本线程阻塞在 C 里，可以直扫我的根，不必等我停车」——进入时
   接上执行器的 waiter 协议（mark_waiter，计入 safe_blocked），退出时撤销。
   调用约定：enter 之前必须先把自己的 GC 操作做完（比如 borrow 实参的
   lx_gc_keep）——标记窗口内不得再碰任何 GC 状态，否则与「已停稳」重复计数。
   允许嵌套，退到最外层时补一次回收——阻塞期间攒下的垃圾在这里一次性收掉。 */
void lx_gc_blocking_enter(void) {
    lx_gc_t.blocking += 1;
    lx_gc_mark_waiter();
}

void lx_gc_blocking_exit(void) {
    if (lx_gc_t.blocking == 0) return;
    /* 先撤销阻塞标记：若停世请求在途，unmark_waiter 内部会先停车等放行，
       之后才能安全地碰分配锁/触发回收。 */
    lx_gc_unmark_waiter();
    lx_gc_lock();
    lx_gc_t.blocking -= 1;
    int trigger = lx_gc_t.blocking == 0 && LX_GC_ON
        && lx_gc_committed >= lx_gc_threshold;
    lx_gc_unlock();
    /* 回收必须放掉分配锁再停世：其它线程在 alloc_mtx 上排队停不了车 */
    if (trigger) lx_gc_collect_stw();
}

/* 分配收尾：登记对象表、清零 payload、挂进哈希。新建块和复用块走同一条路，
   省得两处写歪——复用块上一轮留下的还是老数据，必须重刷。 */
static void *lx_gc_finish(lx_gc_hdr *h) {
    if (!lx_gc_obj_reserve()) {
        fprintf(stderr, "panic: out of memory\n");
        exit(1);
    }
    size_t size = LX_GC_BYTES(h);
    void *p = LX_GC_PAYLOAD(h);
    memset(p, 0, size);
    lx_gc_objs[lx_gc_objs_n++] = h;
    lx_gc_live += 1;
    if (!LX_GC_ON) return p;
    lx_gc_committed += size + sizeof(lx_gc_hdr);
    if (lx_gc_committed > lx_gc_peak) lx_gc_peak = lx_gc_committed;
    size_t need = (lx_gc_live + 1) * 10;
    if (need > lx_gc_tab_cap * 7) lx_gc_rebuild();
    *lx_gc_slot(p) = h;
    return p;
}

static void *lx_gc_alloc(size_t size) {
    lx_gc_tls_init();
    /* 一律向上取到 16 的倍数：标记位借用最低位，尺寸必须保证低位为空
       （lx_gc_new(17) 这类奇数字节数请求不取整就会串位）；16 也是
       DESIGN §24.7 给 v0 定的对齐/最小等级。 */
    size = (size + 15) & ~(size_t)15;
    /* 0 字节请求也至少要一个最小档：贴档计算 (size - LX_GC_CLASS_MIN) 是
       无符号减法，size 为 0 时会下溢成一个天文数字，转 int 后成负数，
       lx_gc_free[cls] 直接越界读（ASan 报 global-buffer-overflow）。
       生成端不该发 0，但运行时这一层也要兜住。 */
    if (size < (size_t)LX_GC_CLASS_MIN) size = (size_t)LX_GC_CLASS_MIN;
    /* 中对象先贴档位再算占用：贴档会让实际字节数变大，触发判断必须按贴完的算 */
    int big = -1;
    if (size > (size_t)LX_GC_CLASS_MAX && size <= LX_GC_BIG_MAX) {
        size_t want = 0;
        big = lx_gc_big_class(size, &want);
        if (big >= 0) size = want;
    }
    size_t total = sizeof(lx_gc_hdr) + size;
    int counted = 0;
    int collected = 0;   /* 触发回收每次分配最多一轮，防止无垃圾时空转 */
    int oom_retry = 0;   /* malloc 失败回收重试一次，再失败就终止 */
    lx_gc_hdr *h = NULL;
    for (;;) {
        /* 入口安全点：停世请求在途时先停，别把共享堆状态改到一半 */
        lx_gc_safepoint();
        /* 以下全部触碰共享堆状态（计数器、对象表、空闲链、哈希索引），
           多线程时持 alloc 锁；本线程阻塞中则不触发回收（此时调用方——
           外部 I/O / FFI——的指针还没登记成根）。 */
        lx_gc_lock();
        while (lx_gc_stop_requested()) {
            /* 拿到锁之后停世请求才来：先去停车，回来重新评估 */
            lx_gc_unlock();
            lx_gc_safepoint();
            lx_gc_lock();
        }
        if (LX_GC_ON && lx_gc_t.blocking && !counted) { lx_gc_blocked += 1; counted = 1; }
        /* 回收必须在把新对象挂上链表之前发生：此刻调用方还没登记它的根
           （DESIGN §15.3），若先挂再回收，新对象会被自己的触发回收抹掉。
           触发比较已提交字节 + 本次需求，而不是累计分配量（§24.7）；
           堆上限同理（§24.7）。回收期间必须放掉分配锁——其它线程在
           alloc_mtx 上排队是停不了车的，攥着锁等停车计数会死锁。 */
        if (LX_GC_ON && !lx_gc_t.blocking && !collected
            && (lx_gc_committed + total >= lx_gc_threshold
                || (lx_gc_max_heap && lx_gc_committed + total > lx_gc_max_heap))) {
            collected = 1;
            lx_gc_unlock();
            lx_gc_collect_stw();
            continue;
        }
        /* §24.7 堆上限：回收完仍装不下才终止 */
        if (LX_GC_ON && !lx_gc_t.blocking && lx_gc_max_heap
            && lx_gc_committed + total > lx_gc_max_heap) {
            fprintf(stderr, "panic: out of memory (heap cap %zu)\n", lx_gc_max_heap);
            exit(1);
        }
        /* §19.1 末句：大对象单独照顾——一块就吃掉阈值一半以上时，回收完还不够
           留余量，会连着几轮空转，这里抬一次阈值让它过。 */
        if (LX_GC_ON && total * 2 >= lx_gc_threshold) {
            size_t need = lx_gc_committed + total * 2;
            if (need > lx_gc_threshold) lx_gc_threshold = need;
        }
        /* §20.2：同级有空闲块就复用，不再问分配器要内存，已提交字节也不变 */
        if (LX_GC_REUSE && size <= (size_t)LX_GC_CLASS_MAX) {
            int cls = (int)((size - LX_GC_CLASS_MIN) / LX_GC_CLASS_STEP);
            lx_gc_hdr *f = lx_gc_free[cls];
            if (f) {
                lx_gc_free[cls] = *(lx_gc_hdr **)LX_GC_PAYLOAD(f);
                f->size = size;
                lx_gc_reused += 1;
                void *r = lx_gc_finish(f);
                lx_gc_unlock();
                /* 注意：alloc 不设出口安全点——分配与紧随其后的 keep 之间
                   是"对象已进共享表、还没进任何根集合"的空窗，在此停车
                   回收方会把新对象当垃圾收掉。停车点统一收敛到 keep/push/
                   scope 的出口（TSAN 手跑抓出的 UAF）。 */
                return r;
            }
        } else if (LX_GC_REUSE && big >= 0 && lx_gc_free_big[big]) {
            lx_gc_hdr *f = lx_gc_free_big[big];
            lx_gc_free_big[big] = *(lx_gc_hdr **)LX_GC_PAYLOAD(f);
            f->size = size;
            lx_gc_reused += 1;
            void *r = lx_gc_finish(f);
            lx_gc_unlock();
            return r;
        }
        h = (lx_gc_hdr *)malloc(total);
        if (!h && LX_GC_ON && !lx_gc_t.blocking && !oom_retry) {
            oom_retry = 1;
            lx_gc_unlock();
            lx_gc_collect_stw();
            continue;
        }
        break;
    }
    if (!h) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    h->size = size;
    lx_gc_pool_bytes += total;
    void *r = lx_gc_finish(h);
    lx_gc_unlock();
    return r;
}

/* 分配即兜根：对象还没落进任何已登记的栈槽之前，靠 keepbuf 撑到本作用域结束。
   缓冲的分配点全部走这里，否则中途一次回收就能把刚分配的块收走。 */
static void *lx_gc_new(size_t n) {
    void *p = lx_gc_alloc(n);
    lx_gc_keep(p);
    return p;
}

/* —— 执行器运行时（§17.1：1:1 绑定 + work stealing）——
   v0 形态：N 个 OS 工作线程（默认核数，LX_THREADS 覆盖），每线程一条本地
   双端队列（mutex 保护），全局一条注入队列。取活顺序：本地队头（LIFO，
   缓存友好）→ 注入队列 → 从别的线程的本地队列队尾窃取（FIFO，最老的任务
   先离开创建线程）。任务值（闭包环境 + 结果槽）在线程间搬移——share 检查
   （§17.2）是编译期的事，运行时只管搬。
   决定 B（v0 偏差，文档已标注）：句柄等待是同步阻塞（condvar），不是
   挂起恢复。工作线程内 Panic 记进任务 outcome，不杀线程：任务体外装一层
   unwind 帧，longjmp 落进来后复位 __thread 的 panicking 状态继续跑下一个
   任务（Panic 载荷复制进独立缓冲，不等 GC）。
   现在还没有 spawn 语法（M3/M4 接线），本运行时先落地并用手写 harness
   验证（TSAN）。lx_rt_* 保持外部可见，方便 harness 直接驱动。 */
typedef struct lx_rt_task lx_rt_task;
struct lx_rt_task {
    void (*fn)(void *env, lx_rt_task *self);   /* 生成的任务体包装 */
    void *env;                                 /* 闭包环境（§17.2 已 share） */
    void *result;                              /* 任务结果（任务体写入） */
    int done;
    int panicked;
    int managed;                               /* 任务体自带完成通知与回收：
                                                  lx_rt_run 不再标 done，跑完即 free */
    lx_str panic_msg;                          /* 独立缓冲，task_free 时释放 */
    pthread_mutex_t mtx;
    pthread_cond_t cv;
    struct lx_rt_task *next;                   /* 队列链 */
};

typedef struct lx_rt_deque {
    lx_rt_task *head, *tail;
    pthread_mutex_t mtx;
} lx_rt_deque;

static lx_rt_deque *lx_rt_qs;                  /* 每工作线程一条本地队列 */
static lx_rt_task *lx_rt_inject_head, *lx_rt_inject_tail;
static pthread_mutex_t lx_rt_inject_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t lx_rt_idle_cv = PTHREAD_COND_INITIALIZER;  /* 配合 inject_mtx：有活或收工 */
static int lx_rt_stopping;
static int lx_rt_registered;
static pthread_t *lx_rt_tids;
static int lx_rt_nworkers;
static int lx_rt_started;

static __thread lx_rt_deque *lx_rt_local;      /* NULL = 非工作线程 */

static void lx_rt_task_free(lx_rt_task *t);
static lx_rt_task *lx_rt_submit_ex(void (*fn)(void *, lx_rt_task *), void *env, int managed);

static void lx_rt_deque_push(lx_rt_deque *q, lx_rt_task *t) {
    t->next = NULL;
    pthread_mutex_lock(&q->mtx);
    if (q->tail) q->tail->next = t; else q->head = t;
    q->tail = t;
    pthread_mutex_unlock(&q->mtx);
}

static lx_rt_task *lx_rt_deque_pop(lx_rt_deque *q) {
    pthread_mutex_lock(&q->mtx);
    lx_rt_task *t = q->head;
    if (t) {
        q->head = t->next;
        if (!q->head) q->tail = NULL;
    }
    pthread_mutex_unlock(&q->mtx);
    return t;
}

/* 从别的线程的本地队列队尾窃取（单链表，队尾即末结点） */
static lx_rt_task *lx_rt_steal(void) {
    for (int k = 0; k < lx_rt_nworkers; k += 1) {
        lx_rt_deque *q = &lx_rt_qs[k];
        if (q == lx_rt_local) continue;
        pthread_mutex_lock(&q->mtx);
        lx_rt_task *p = q->head;
        if (p) {
            lx_rt_task *prev = NULL;
            while (p->next) { prev = p; p = p->next; }
            if (prev) { prev->next = NULL; q->tail = prev; }
            else { q->head = NULL; q->tail = NULL; }
        }
        pthread_mutex_unlock(&q->mtx);
        if (p) return p;
    }
    return NULL;
}

static void lx_rt_inject(lx_rt_task *t) {
    t->next = NULL;
    pthread_mutex_lock(&lx_rt_inject_mtx);
    if (lx_rt_inject_tail) lx_rt_inject_tail->next = t; else lx_rt_inject_head = t;
    lx_rt_inject_tail = t;
    pthread_cond_broadcast(&lx_rt_idle_cv);
    pthread_mutex_unlock(&lx_rt_inject_mtx);
}

static lx_rt_task *lx_rt_inject_pop(void) {
    pthread_mutex_lock(&lx_rt_inject_mtx);
    lx_rt_task *t = lx_rt_inject_head;
    if (t) {
        lx_rt_inject_head = t->next;
        if (!lx_rt_inject_head) lx_rt_inject_tail = NULL;
    }
    pthread_mutex_unlock(&lx_rt_inject_mtx);
    return t;
}

/* §17.5：当前线程是否属于阻塞池——观测内建 on_blocking_pool() 读它，
   用来验证「阻塞任务始终待在阻塞池」（挂起恢复也不例外）。 */
static __thread int lx_rt_in_blocking_worker;
static int lx_on_blocking_pool(void) { return lx_rt_in_blocking_worker; }

static void lx_rt_run(lx_rt_task *t) {
    lx_unwind_frame uf;
    uf.prev = lx_unwind_top;
    lx_unwind_top = &uf;
    if (lx_setjmp(uf.jb) == 0) {
        t->fn(t->env, t);
        /* managed 任务（spawn 的任务体）：完成通知与结果回传由任务体自己
           做（句柄 cv + 组计数），这里跑完直接回收，不留 rt 结构泄漏 */
        if (t->managed) {
            lx_unwind_top = uf.prev;
            lx_rt_task_free(t);
            return;
        }
    } else {
        /* 任务体 Panic：记进 outcome，复位本线程的 panicking 状态，
           不杀线程——下一个任务照常跑（§17.1）。载荷复制进独立缓冲。 */
        /* 任务体 Panic：记进 outcome，复位本线程的 panicking 状态，
           不杀线程——下一个任务照常跑（§17.1）。
           §5.4：载荷直接借用 `lx_panic_msg`（`lx_panic_raise` 已把它挂到
           GC 根），不做堆拷贝——否则任务结构释放会把消息缓冲发掉，
           而等待方还要拿它渲染。 */
        t->panicked = 1;
        t->panic_msg = lx_panic_msg;
        lx_panicking = 0;
    }
    lx_unwind_top = uf.prev;
    pthread_mutex_lock(&t->mtx);
    t->done = 1;
    pthread_cond_broadcast(&t->cv);
    pthread_mutex_unlock(&t->mtx);
}

static void *lx_rt_worker_main(void *arg) {
    int idx = (int)(size_t)arg;
    lx_gc_tls_init();
    lx_rt_local = &lx_rt_qs[idx];
    /* 注册完成通知 lx_rt_start：主线程此后提交的任务才保证被看见，
       GC 的多线程开关也在这之后才翻转。 */
    pthread_mutex_lock(&lx_rt_inject_mtx);
    lx_rt_registered += 1;
    pthread_cond_broadcast(&lx_rt_idle_cv);
    pthread_mutex_unlock(&lx_rt_inject_mtx);
    for (;;) {
        lx_rt_task *t = lx_rt_deque_pop(lx_rt_local);
        if (!t) t = lx_rt_inject_pop();
        if (!t) t = lx_rt_steal();
        if (t) { lx_rt_run(t); continue; }
        pthread_mutex_lock(&lx_rt_inject_mtx);
        if (lx_rt_stopping) { pthread_mutex_unlock(&lx_rt_inject_mtx); break; }
        /* 空闲等待 = 安全阻塞：回收者可直接扫本线程（GC 状态静止） */
        lx_gc_mark_waiter();
        pthread_cond_wait(&lx_rt_idle_cv, &lx_rt_inject_mtx);
        pthread_mutex_unlock(&lx_rt_inject_mtx);
        /* 同 lx_rt_wait：醒来先响应停世，再去找活 */
        lx_gc_unmark_waiter();
    }
    lx_gc_thread_exit();
    return NULL;
}

int lx_rt_start(int n) {
    if (lx_rt_started) return lx_rt_nworkers;
    /* 决定 C：默认核数，环境变量 LX_THREADS 覆盖（§17.1：线程数启动时定，
       不提供超订参数；要更多并发用 spawn_thread / spawn_blocking 扩池） */
    if (n <= 0) {
        const char *env = getenv("LX_THREADS");
        if (env) { long v = atol(env); if (v > 0) n = (int)v; }
        if (n <= 0) {
#ifdef _WIN32
            SYSTEM_INFO si;
            GetSystemInfo(&si);
            long c = (long)si.dwNumberOfProcessors;
#else
            long c = sysconf(_SC_NPROCESSORS_ONLN);
#endif
            n = c > 0 ? (int)c : 1;
        }
    }
    lx_rt_qs = (lx_rt_deque *)calloc((size_t)n, sizeof(lx_rt_deque));
    lx_rt_tids = (pthread_t *)calloc((size_t)n, sizeof(pthread_t));
    if (!lx_rt_qs || !lx_rt_tids) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    for (int i = 0; i < n; i += 1) pthread_mutex_init(&lx_rt_qs[i].mtx, NULL);
    lx_rt_nworkers = n;
    lx_rt_started = 1;
    for (int i = 0; i < n; i += 1)
        pthread_create(&lx_rt_tids[i], NULL, lx_rt_worker_main, (void *)(size_t)i);
    pthread_mutex_lock(&lx_rt_inject_mtx);
    while (lx_rt_registered < n) pthread_cond_wait(&lx_rt_idle_cv, &lx_rt_inject_mtx);
    pthread_mutex_unlock(&lx_rt_inject_mtx);
    return n;
}

lx_rt_task *lx_rt_submit(void (*fn)(void *, lx_rt_task *), void *env) {
    return lx_rt_submit_ex(fn, env, 0);
}

/* managed = 任务体自带完成通知（spawn 路径）：lx_rt_run 跑完即回收 */
lx_rt_task *lx_rt_submit_ex(void (*fn)(void *, lx_rt_task *), void *env, int managed) {
    lx_rt_task *t = (lx_rt_task *)calloc(1, sizeof(lx_rt_task));
    if (!t) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    t->fn = fn;
    t->env = env;
    t->managed = managed;
    pthread_mutex_init(&t->mtx, NULL);
    pthread_cond_init(&t->cv, NULL);
    if (lx_rt_local) {
        lx_rt_deque_push(lx_rt_local, t);
        /* §17.1：本地入队也要唤醒一个空闲 worker——提交者可能就是自己
           （spawn 之后立刻 lx_task_wait 阻塞），任务留在自己的 deque 里
           没人偷就再也醒不来：空闲线程只在 inject 入队时被 broadcast。 */
        pthread_mutex_lock(&lx_rt_inject_mtx);
        pthread_cond_signal(&lx_rt_idle_cv);
        pthread_mutex_unlock(&lx_rt_inject_mtx);
    } else lx_rt_inject(t);
    return t;
}

/* 决定 B：句柄等待 = 同步阻塞（condvar），v0 偏差已文档化。
   等待期间登记为安全阻塞：回收者可直接扫本线程（GC 状态静止）。 */
void *lx_rt_wait(lx_rt_task *t) {
    lx_gc_mark_waiter();
    pthread_mutex_lock(&t->mtx);
    while (!t->done) pthread_cond_wait(&t->cv, &t->mtx);
    pthread_mutex_unlock(&t->mtx);
    /* 醒来时可能正逢回收：先按安全点协议响应，再碰结果 */
    lx_gc_unmark_waiter();
    return t->result;
}

void lx_rt_task_free(lx_rt_task *t) {
    if (!t) return;
    /* ② §5.4：panic_msg 是借用的 `lx_panic_msg`（GC 根持有），这里不释放 */
    pthread_mutex_destroy(&t->mtx);
    pthread_cond_destroy(&t->cv);
    free(t);
}

/* §17.5 阻塞池：与工作池分离的线程集合，容量独立配置（默认 2×核数，
   LX_BLOCKING 覆盖）。排队不占用工作线程，work stealing 不会把阻塞任务
   搬进工作池。懒启动：第一次提交阻塞任务时才拉起线程。 */
static lx_rt_task *lx_rt_bq_head, *lx_rt_bq_tail;
static pthread_mutex_t lx_rt_bq_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t lx_rt_bq_cv = PTHREAD_COND_INITIALIZER;
static int lx_rt_bstopping;
static pthread_t *lx_rt_btids;
static int lx_rt_bn;
static int lx_rt_bstarted;
/* 懒启动只有一个赢家：worker 里并发提交第一个阻塞任务时，无锁的
   `if (bstarted) return;` 会让两个线程都看到 0，各自建一套线程——
   后建的那套把 `lx_rt_btids` 覆盖掉，既泄漏线程又在 shutdown 时 join 不到。
   用独立互斥锁而不是 pthread_once：shutdown 之后要能重新建池。 */
static pthread_mutex_t lx_rt_bstart_mtx = PTHREAD_MUTEX_INITIALIZER;

static void *lx_rt_blocking_main(void *arg) {
    (void)arg;
    lx_gc_tls_init();
    lx_rt_in_blocking_worker = 1;
    for (;;) {
        pthread_mutex_lock(&lx_rt_bq_mtx);
        lx_rt_task *t = lx_rt_bq_head;
        if (t) {
            lx_rt_bq_head = t->next;
            if (!lx_rt_bq_head) lx_rt_bq_tail = NULL;
        } else if (lx_rt_bstopping) {
            pthread_mutex_unlock(&lx_rt_bq_mtx);
            break;
        } else {
            /* 空闲等待 = 安全阻塞（回收者可直接扫本线程） */
            lx_gc_mark_waiter();
            pthread_cond_wait(&lx_rt_bq_cv, &lx_rt_bq_mtx);
            lx_gc_unmark_waiter();
            pthread_mutex_unlock(&lx_rt_bq_mtx);
            continue;
        }
        pthread_mutex_unlock(&lx_rt_bq_mtx);
        lx_rt_run(t);
    }
    lx_gc_thread_exit();
    return NULL;
}

static void lx_rt_blocking_kickoff(void) {
    pthread_mutex_lock(&lx_rt_bstart_mtx);
    if (lx_rt_bstarted) {
        pthread_mutex_unlock(&lx_rt_bstart_mtx);
        return;
    }
    int n = 0;
    const char *env = getenv("LX_BLOCKING");
    if (env) { long v = atol(env); if (v > 0) n = (int)v; }
    if (n <= 0) {
#ifdef _WIN32
        SYSTEM_INFO si;
        GetSystemInfo(&si);
        long c = (long)si.dwNumberOfProcessors;
#else
        long c = sysconf(_SC_NPROCESSORS_ONLN);
#endif
        n = (c > 0 ? (int)c : 1) * 2;
    }
    lx_rt_btids = (pthread_t *)calloc((size_t)n, sizeof(pthread_t));
    if (!lx_rt_btids) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    lx_rt_bn = n;
    lx_rt_bstarted = 1;
    for (int i = 0; i < n; i += 1)
        pthread_create(&lx_rt_btids[i], NULL, lx_rt_blocking_main, NULL);
    pthread_mutex_unlock(&lx_rt_bstart_mtx);
}

static void lx_rt_submit_blocking(void (*fn)(void *, lx_rt_task *), void *env, int managed) {
    lx_rt_blocking_kickoff();
    lx_rt_task *t = (lx_rt_task *)calloc(1, sizeof(lx_rt_task));
    if (!t) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    t->fn = fn;
    t->env = env;
    t->managed = managed;
    pthread_mutex_init(&t->mtx, NULL);
    pthread_cond_init(&t->cv, NULL);
    pthread_mutex_lock(&lx_rt_bq_mtx);
    t->next = NULL;
    if (lx_rt_bq_tail) lx_rt_bq_tail->next = t; else lx_rt_bq_head = t;
    lx_rt_bq_tail = t;
    /* 每次提交只可能被一个 worker 取走，唤醒一个就够：worker 是在持
       bq_mtx 的情况下走到 cond_wait 的，不存在「已发 signal 但还没进等」
       的丢失窗口。broadcast 会让 2×核数个线程同时惊群抢同一把锁。 */
    pthread_cond_signal(&lx_rt_bq_cv);
    pthread_mutex_unlock(&lx_rt_bq_mtx);
}

/* 收工：先标记 shutdown 唤醒空闲线程，join 之后把注入队列里还没被取走的
   任务在主线程跑完（worker 只在队列空 + shutdown 时退出，正常不会剩；
   这是防御性兜底）。调用契约：shutdown 前所有句柄都已 wait。 */
void lx_rt_shutdown(void) {
    if (!lx_rt_started) return;
    pthread_mutex_lock(&lx_rt_inject_mtx);
    lx_rt_stopping = 1;
    pthread_cond_broadcast(&lx_rt_idle_cv);
    pthread_mutex_unlock(&lx_rt_inject_mtx);
    for (int i = 0; i < lx_rt_nworkers; i += 1) pthread_join(lx_rt_tids[i], NULL);
    lx_rt_task *t;
    while ((t = lx_rt_inject_pop())) lx_rt_run(t);
    /* 停阻塞池（§17.5）：契约是 shutdown 前所有句柄都已 wait，剩余任务
       只可能是防御性兜底——排队未启动的在主线程跑完 */
    pthread_mutex_lock(&lx_rt_bq_mtx);
    lx_rt_bstopping = 1;
    pthread_cond_broadcast(&lx_rt_bq_cv);
    pthread_mutex_unlock(&lx_rt_bq_mtx);
    for (int i = 0; i < lx_rt_bn; i += 1) pthread_join(lx_rt_btids[i], NULL);
    while ((t = lx_rt_bq_head)) {
        lx_rt_bq_head = t->next;
        if (!lx_rt_bq_head) lx_rt_bq_tail = NULL;
        lx_rt_run(t);
    }
    free(lx_rt_btids);
    lx_rt_btids = NULL;
    lx_rt_bn = 0;
    pthread_mutex_lock(&lx_rt_bstart_mtx);
    lx_rt_bstarted = 0;
    pthread_mutex_unlock(&lx_rt_bstart_mtx);
    lx_rt_bstopping = 0;
    for (int i = 0; i < lx_rt_nworkers; i += 1) pthread_mutex_destroy(&lx_rt_qs[i].mtx);
    free(lx_rt_qs);
    free(lx_rt_tids);
    lx_rt_qs = NULL;
    lx_rt_tids = NULL;
    lx_rt_nworkers = 0;
    lx_rt_started = 0;
    lx_rt_stopping = 0;
}

"#,
        );
        /* §16.2 匿名 Future（M7 真挂起）：poll 协议——fn 返回 0=Ready /
        1=Pending。构造不执行；`.await` 调 poll：Ready 取结果，Pending 让出
        （waker 唤醒后从恢复点重入）。GC 对象：fn 指针 + env（GC 堆上的参数
        与状态机状态打包，恢复点 state 就在里面）+ 内联结果槽（poll 写入，
        经 future 的根保持可达）。 */
        self.out.push_str(
            r#"
typedef struct lx_future {
    int (*fn)(void *env, void *ret, void *waker);
    void *env;
    /* §16.7：future 级取消（v0 只由组合子内部与 sleep 使用，没有语言级
       `cancel(future)` 入口）。置位后不再注册新计时器；再次 poll 立即
       Ready，产出与「已到期 / 已产出」一致——幂等，可重复 poll。 */
    int cancelled;
    /* 取消钩子：解除本 future 持有的计时器注册，并向下递归到内层 future。
       NULL = 无事可做（yield_now / 状态机 future 无计时器）。 */
    void (*cancel)(void *env);
} lx_future;

/* 幂等：只置位一次，钩子只跑一次。 */
static void lx_future_cancel(lx_future *f) {
    if (!f || f->cancelled) return;
    f->cancelled = 1;
    if (f->cancel) f->cancel(f->env);
}

/* M7：waker 唤醒 = 把挂起的任务重新提交执行器注入队列（任何工作线程都可
   取走——挂起态搬移就是重新入队，搬移的是任务指针，状态机值在 GC 堆上
   不动）。waker 即任务句柄指针；实现在任务运行时区。 */
static void lx_waker_wake(void *w);
int lx_check_cancelled(void);

/* M7：持久根 API——挂起期间任务体状态机不再被任何线程栈引用，登记进
   全局根表保活（变量定义在 GC 区、mark_all 扫描），恢复完成后移除。 */
static void lx_gc_root_add(void *p) {
    pthread_mutex_lock(&lx_gc_proots_mtx);
    if (lx_gc_proots_n == lx_gc_proots_cap) {
        lx_gc_proots_cap = lx_gc_proots_cap * 2 + 16;
        lx_gc_proots = (void **)realloc(lx_gc_proots, lx_gc_proots_cap * sizeof(void *));
    }
    lx_gc_proots[lx_gc_proots_n++] = p;
    pthread_mutex_unlock(&lx_gc_proots_mtx);
}
static void lx_gc_root_remove(void *p) {
    pthread_mutex_lock(&lx_gc_proots_mtx);
    for (size_t i = 0; i < lx_gc_proots_n; i += 1) {
        if (lx_gc_proots[i] == p) {
            lx_gc_proots[i] = lx_gc_proots[lx_gc_proots_n - 1];
            lx_gc_proots_n -= 1;
            break;
        }
    }
    pthread_mutex_unlock(&lx_gc_proots_mtx);
}

"#,
        );
        /* ② §5.1 作用域降落垫：展开时把首个 Panic 记进报告，不依赖任何堆分配。 */
        self.out.push_str(
            r#"
static void lx_panic_note(lx_cleanup_report *r) {
    if (!r->has_panic) {
        r->has_panic = 1;
        r->panic_msg = lx_panic_msg;
    }
}

"#,
        );
        /* §17.4 spawn_thread 运行时：真 OS 线程 + 结果回传。
        句柄是 GC 对象（经创建线程的局部量登记成根），任务闭包的 env 由
        句柄的 task 字段保持可达；结果槽内联在句柄分配之后
        （lx_thread_ret 指向它），也是 GC 内存——线程写完结果退出、
        根注销后，等待方仍经句柄把它扫到，不会被回收误杀。 */
        self.out.push_str(
            r#"
typedef struct lx_thread_handle {
    pthread_t tid;
    int started, done, joined, has_panic;
    pthread_mutex_t mtx;
    pthread_cond_t cv;
    lx_closure task;
    lx_str panic_msg;
    lx_cleanup_report cleanup;   /* §10.4：本保护边界的清理报告 */
} lx_thread_handle;

static void *lx_thread_ret(lx_thread_handle *h) {
    return (void *)((char *)h + sizeof(lx_thread_handle));
}

static lx_thread_handle *lx_thread_spawn(lx_closure *task, size_t ret_size, void *(*body)(void *)) {
    lx_thread_handle *h = (lx_thread_handle *)lx_gc_new(sizeof(lx_thread_handle) + ret_size);
    memset(h, 0, sizeof(*h));
    h->task = *task;
    pthread_mutex_init(&h->mtx, NULL);
    pthread_cond_init(&h->cv, NULL);
    /* 规范：线程创建失败返回 Err。v0 还没有 Result 化的 spawn 入口，
       偏差：在创建线程上 panic（走正常的展开清理）。 */
    if (pthread_create(&h->tid, NULL, body, h) != 0) {
        lx_str msg = { "cannot create OS thread", (int64_t)strlen("cannot create OS thread") };
        lx_panic_raise(msg);
    }
    h->started = 1;
    return h;
}

/* 决定 B：句柄等待 = 同步阻塞（condvar）；等待期间登记为安全阻塞 */
void *lx_thread_wait(lx_thread_handle *h) {
    lx_gc_mark_waiter();
    pthread_mutex_lock(&h->mtx);
    while (!h->done) pthread_cond_wait(&h->cv, &h->mtx);
    h->joined = 1;
    pthread_mutex_unlock(&h->mtx);
    lx_gc_unmark_waiter();
    pthread_join(h->tid, NULL);
    if (h->has_panic) {
        /* 任务体的 panic 传播到等待方（§5 的展开语义照常走） */
        lx_panicking = 0;
        lx_panic_raise(h->panic_msg);
    }
    return lx_thread_ret(h);
}

/* 块退出时对未等待的句柄采取「等待」而非取消——OS 线程不可强杀（§17.4）。
   已 join 过的句柄（joined=1）直接返回。 */
void lx_thread_ensure_join(lx_thread_handle *h) {
    if (h && h->started && !h->joined) lx_thread_wait(h);
}

"#,
        );
        /* §17.3 / §16.6 spawn + task_group 运行时：工作池任务 + 结构化并发。
        组是 malloc 的引用计数结构（refs = 块自身 1 + 每个 spawn 的句柄 1），
        句柄逃逸出块时组仍存活；句柄也是 malloc 的纯 C 结构——不进 GC 堆，
        不需要根登记，也就不存在「句柄被回收而任务还在写结果槽」的 UAF：
        句柄的释放路径先 ensure_wait（等任务完成）再归还组引用，组只在
        refs==0 且 pending==0 时释放。任务结果槽内联在句柄分配之后。 */
        self.out.push_str(
            r#"
typedef struct lx_task_group lx_task_group;
struct lx_task_group {
    pthread_mutex_t mtx;
    pthread_cond_t cv;      /* drain 等待：pending 归零时唤醒 */
    int pending;            /* 未完成的 spawn 任务数 */
    int refs;               /* 存活引用：块自身 + 未释放的句柄 */
    int cancelled;          /* 组级取消标志（§17.7 沿组边界向下传播） */
    struct lx_task_handle *kids;   /* 块内未释放的句柄链：组级取消逐个置位并唤醒 */
    lx_task_group *parent;         /* 外层组：嵌套 task_group 的取消沿链向下传播 */
    struct lx_task_group *first_child; /* 本组内直接创建的子组（嵌套 task_group） */
    struct lx_task_group *sibling;     /* 父组 first_child 链上的下一个子组 */
    lx_cleanup_report cleanup;   /* §10.4：本保护边界的清理报告（子任务向上归并） */
};

/* M10（§16.3）：句柄 await 的等待方链——挂起等待用 waker 重新入队，不占
   线程；节点是 malloc 的纯 C 小结构，不进出 GC 堆。 */
typedef struct lx_hwait { void *waker; struct lx_hwait *next; } lx_hwait;

typedef struct lx_task_handle lx_task_handle;
struct lx_task_handle {
    lx_task_group *group;
    int done, joined, has_panic, cancelled;
    /* M7 真挂起：任务体状态机 poll 返回 Pending 时任务让出 worker。
       suspended=1 表示挂在 waker 上（不在任何队列）；queued=1 表示已重新
       入队（防止重复 wake 双份入队）；wake_pending 表示 poll 内已发生唤醒
       （yield_now），包装循环在让出前检查它、直接重入队自己。 */
    int suspended, queued, wake_pending;
    /* M8：计时器手上的 waker 引用数；released 表示句柄已走完释放路径、只等计时器归还。 */
    int timer_refs, released;
    /* §17.5：阻塞池任务归属。挂起唤醒后的续跑要回到阻塞池，不能落进
       工作池，否则阻塞代码占用 async worker，池隔离失效。 */
    int blocking;
    void *body_fn;          /* 任务体包装：waker 重新提交时用 */
    void *tsm_env;          /* 任务体状态机 env（挂起期间登记持久根） */
    pthread_mutex_t mtx;
    pthread_cond_t cv;
    lx_closure task;        /* 任务闭包；由句柄保持 GC 可达 */
    lx_str panic_msg;
    lx_hwait *waiters;      /* M10：句柄 await 的挂起等待方链 */
    lx_cleanup_report cleanup;   /* §10.4：TaskOutcome 的清理报告 */
    struct lx_task_handle *kprev, *knext;   /* 组的 kids 链（纯 C 链表，不进 GC 堆） */
};

/* check_cancelled() 的 TLS 上下文：任务体内指向当前任务句柄，
   task_group 块体内指向当前组；两者都不在时恒为 false */
static __thread lx_task_handle *lx_task_cur;
static __thread lx_task_group *lx_task_group_cur;

static void *lx_task_ret(lx_task_handle *h) {
    return (void *)((char *)h + sizeof(lx_task_handle));
}

/* §17.5：挂起态恢复要回到任务自己的池。阻塞池任务的 waker 重新入队若走
   lx_rt_submit_ex，任务就被搬到工作池上续跑——阻塞代码占了 async worker，
   「排队不占用工作线程」的隔离在恢复路径上被悄悄破掉。 */
static void lx_task_resubmit(lx_task_handle *h) {
    if (h->blocking) (void)lx_rt_submit_blocking((void (*)(void *, lx_rt_task *))h->body_fn, h, 1);
    else (void)lx_rt_submit_ex((void (*)(void *, lx_rt_task *))h->body_fn, h, 1);
}

static lx_task_group *lx_task_group_new(void) {
    lx_task_group *g = (lx_task_group *)calloc(1, sizeof(lx_task_group));
    if (!g) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    pthread_mutex_init(&g->mtx, NULL);
    pthread_cond_init(&g->cv, NULL);
    g->refs = 1;
    return g;
}

static void lx_task_group_free(lx_task_group *g) {
    pthread_mutex_destroy(&g->mtx);
    pthread_cond_destroy(&g->cv);
    free(g);
}

/* §16.6 / §17.7：进入块的 TLS 上下文——块体内 check_cancelled() 读得到本组；
   嵌套时以本组为父，取消沿 parent 链向下传播（内层组后建也能看到外层取消）。 */
static void lx_task_group_enter(lx_task_group *g) {
    g->parent = lx_task_group_cur;
    if (g->parent) {
        /* 挂进父组的子组链：组级取消要能一路叫醒孙子任务 */
        pthread_mutex_lock(&g->parent->mtx);
        g->sibling = g->parent->first_child;
        g->parent->first_child = g;
        pthread_mutex_unlock(&g->parent->mtx);
    }
    lx_task_group_cur = g;
}

/* §16.3 + §16.6：组内挂起点让出 worker 时的上下文交接。挂起中的任务不在
   任何线程上，TLS 不能继续指着本组——否则本 worker 顺手跑的别的任务会看到
   别人的取消位；恢复时再由 open_boundary_case 生成的 resume 重新进入。 */
static void lx_task_group_suspend(lx_task_group *g) {
    if (lx_task_group_cur == g) lx_task_group_cur = g->parent;
}
static void lx_task_group_resume(lx_task_group *g) { lx_task_group_cur = g; }
/* 沿 parent 链查取消位：本组 + 所有外层组 */
static int lx_task_group_chain_cancelled(lx_task_group *g) {
    while (g) {
        pthread_mutex_lock(&g->mtx);
        int c = g->cancelled;
        pthread_mutex_unlock(&g->mtx);
        if (c) return 1;
        g = g->parent;
    }
    return 0;
}

/* §16.6 / §17.7：组级取消。置位后逐个唤醒本组句柄上的子任务——子任务是
   协作式的，在自己的 .await / check_cancelled() 处看到标志后才收尾。
   幂等：重复调用只是再置一次位。锁序固定为「组锁 → 句柄锁」；释放路径
   不会嵌套持有句柄锁再取组锁，因此不会互锁。 */
void lx_task_group_cancel(lx_task_group *g) {
    if (!g) return;
    pthread_mutex_lock(&g->mtx);
    g->cancelled = 1;
    /* 先向下传播：子组里的任务与孙子任务同样要醒（只置本组位会让它们
       睡满自己那段计时器） */
    for (lx_task_group *c = g->first_child; c; c = c->sibling) lx_task_group_cancel(c);    for (lx_task_handle *h = (lx_task_handle *)g->kids; h; h = (lx_task_handle *)h->knext) {
        pthread_mutex_lock(&h->mtx);
        h->cancelled = 1;
        pthread_mutex_unlock(&h->mtx);
        lx_waker_wake(h);   /* 挂起的子任务立即重新入队，不必等计时器到点 */
    }
    pthread_mutex_unlock(&g->mtx);
}

void lx_task_group_end(lx_task_group *g);

/* §16.6 块退出语义（`return` / `?` / panic）：先取消其余子任务，再等它们
   完成清理——清理不可取消（§10.2），所以取消之后照常 drain。 */
void lx_task_group_abort(lx_task_group *g) {
    lx_task_group_cancel(g);
    lx_task_group_end(g);
}

static lx_task_handle *lx_task_spawn(lx_closure *task, size_t ret_size,
                                     void (*body)(void *, lx_rt_task *),
                                     lx_task_group *g) {
    if (!lx_rt_started) lx_rt_start(0);
    lx_task_handle *h = (lx_task_handle *)malloc(sizeof(lx_task_handle) + ret_size);
    if (!h) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memset(h, 0, sizeof(*h));
    h->group = g;
    h->task = *task;
    h->body_fn = (void *)body;
    pthread_mutex_init(&h->mtx, NULL);
    pthread_cond_init(&h->cv, NULL);
    if (g) {
        pthread_mutex_lock(&g->mtx);
        g->pending += 1;
        g->refs += 1;
        /* §16.6：句柄挂进组 kids 链，组级取消据此逐个唤醒子任务 */
        h->kprev = (lx_task_handle *)0;
        h->knext = (lx_task_handle *)g->kids;
        if (g->kids) ((lx_task_handle *)g->kids)->kprev = h;
        g->kids = (struct lx_task_handle *)h;
        pthread_mutex_unlock(&g->mtx);
    }
    lx_rt_submit_ex(body, h, 1);
    return h;
}

/* §17.5 spawn_blocking：同 spawn 的句柄与任务体，任务提交阻塞池。
   组可以为 NULL（块外调用不计 drain；组内调用传组，计入 pending）。 */
static lx_task_handle *lx_task_spawn_blocking(lx_closure *task, size_t ret_size,
                                              void (*body)(void *, lx_rt_task *),
                                              lx_task_group *g) {
    if (!lx_rt_started) lx_rt_start(0);
    lx_task_handle *h = (lx_task_handle *)malloc(sizeof(lx_task_handle) + ret_size);
    if (!h) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memset(h, 0, sizeof(*h));
    h->group = g;
    h->task = *task;
    h->body_fn = (void *)body;
    pthread_mutex_init(&h->mtx, NULL);
    pthread_cond_init(&h->cv, NULL);
    if (g) {
        pthread_mutex_lock(&g->mtx);
        g->pending += 1;
        g->refs += 1;
        /* §16.6：句柄挂进组 kids 链，组级取消据此逐个唤醒子任务 */
        h->kprev = (lx_task_handle *)0;
        h->knext = (lx_task_handle *)g->kids;
        if (g->kids) ((lx_task_handle *)g->kids)->kprev = h;
        g->kids = (struct lx_task_handle *)h;
        pthread_mutex_unlock(&g->mtx);
    }
    h->blocking = 1;
    lx_rt_submit_blocking(body, h, 1);
    return h;
}

/* M7：waker 唤醒。挂起源在 poll 内/后调用。任务正在跑时只置标志（由持有
   任务体循环的 worker 在让出前自行重入队，避免双份并发 poll 同一状态机）；
   任务已挂起且不在队列时立即重新入队——挂起态搬移 = 重新入队，可被任意
   工作线程窃走。 */
static void lx_waker_wake(void *w) {
    lx_task_handle *h = (lx_task_handle *)w;
    if (!h || !h->body_fn) return;
    pthread_mutex_lock(&h->mtx);
    h->wake_pending = 1;
    if (h->suspended && !h->queued) {
        h->suspended = 0;
        h->queued = 1;
        h->wake_pending = 0;
        lx_task_resubmit(h);
    }
    pthread_mutex_unlock(&h->mtx);
}

/* M10（§16.3）：句柄 `.await` 的真挂起。Ready 返回 0（结果在 lx_task_ret）；
   Pending 返回 1，并把等待方 waker 登记到句柄的等待链上。登记与「done
   判定」在同一把句柄锁内完成，完成路径也在同一把锁里摘链——不会丢唤醒。
   同一 waker 只登记一次：被取消唤醒重入 poll 时不会挂两份。 */
static int lx_task_await_poll(lx_task_handle *h, void *w) {
    lx_hwait *n;
    if (!h) return 0;
    if (!w) {
        /* 没有 waker（不在执行器任务里驱动）：退回同步阻塞，保证不挂死 */
        lx_gc_mark_waiter();
        pthread_mutex_lock(&h->mtx);
        while (!h->done) pthread_cond_wait(&h->cv, &h->mtx);
        pthread_mutex_unlock(&h->mtx);
        lx_gc_unmark_waiter();
        return 0;
    }
    pthread_mutex_lock(&h->mtx);
    if (h->done) { pthread_mutex_unlock(&h->mtx); return 0; }
    for (n = h->waiters; n; n = n->next) {
        if (n->waker == w) { pthread_mutex_unlock(&h->mtx); return 1; }
    }
    n = (lx_hwait *)malloc(sizeof(lx_hwait));
    if (!n) { pthread_mutex_unlock(&h->mtx); return 1; }
    n->waker = w;
    n->next = h->waiters;
    h->waiters = n;
    pthread_mutex_unlock(&h->mtx);
    return 1;
}

/* M10：任务完成统一出口——done 置位、叫醒 condvar 等待者（同步 await 与
   release 兜底），再摘链唤醒挂起等待者。唤醒放到锁外做，避免「句柄锁 →
   等待方句柄锁」的嵌套。 */
static void lx_task_finish(lx_task_handle *h) {
    lx_hwait *w;
    pthread_mutex_lock(&h->mtx);
    h->done = 1;
    pthread_cond_broadcast(&h->cv);
    w = h->waiters;
    h->waiters = (lx_hwait *)0;
    pthread_mutex_unlock(&h->mtx);
    while (w) {
        lx_hwait *nx = w->next;
        lx_waker_wake(w->waker);
        free(w);
        w = nx;
    }
}

/* M10：挂起等待结束后的取值入口（panic 照 §5 传给等待方，joined 只置一次） */
static void *lx_task_await_done(lx_task_handle *h) {
    pthread_mutex_lock(&h->mtx);
    h->joined = 1;
    pthread_mutex_unlock(&h->mtx);
    if (h->has_panic) {
        lx_panicking = 0;
        lx_panic_raise(h->panic_msg);
    }
    return lx_task_ret(h);
}

/* M7：`yield_now` 内建挂起源。首次 poll：唤醒 waker（任务重新入队，让出
   当前 worker）并返回 Pending；再次 poll：Ready。状态（int）在 GC env 里。 */
static int lx_yieldnow_poll(void *envv, void *ret, void *w) {
    int *st = (int *)envv;
    (void)ret;
    if (*st == 0) {
        *st = 1;
        lx_waker_wake(w);
        return 1;
    }
    return 0;
}


/* 环境变量：lx_str 不是 NUL 结尾，先拷进临时缓冲再交给 getenv；读到的值属于
   进程级 C 环境，必须复制进 GC 堆才能被 lx 代码长期持有（空串是合法值）。 */
static bool lx_env_get(lx_str name, lx_str *out) {
    size_t _kn = (size_t)name.len;
    char *_k = (char *)malloc(_kn + 1);
    if (_k == NULL) return false;
    memcpy(_k, name.data, _kn);
    _k[_kn] = '\0';
    const char *_v = getenv(_k);
    free(_k);
    if (_v == NULL) return false;
    int64_t _n = (int64_t)strlen(_v);
    char *_b = (char *)lx_gc_alloc((size_t)_n + 1);
    memcpy(_b, _v, (size_t)_n);
    _b[_n] = '\0';
    out->data = _b;
    out->len = _n;
    return true;
}

/* 写入侧：成功返回 true。Windows 的 _putenv_s 没有 overwrite 参数（总是覆盖）。 */
static bool lx_env_set(lx_str name, lx_str val) {
    size_t _kn = (size_t)name.len;
    size_t _vn = (size_t)val.len;
    char *_k = (char *)malloc(_kn + 1);
    char *_v = (char *)malloc(_vn + 1);
    if (_k == NULL || _v == NULL) {
        free(_k);
        free(_v);
        return false;
    }
    memcpy(_k, name.data, _kn);
    _k[_kn] = '\0';
    memcpy(_v, val.data, _vn);
    _v[_vn] = '\0';
#ifdef _WIN32
    bool _ok = _putenv_s(_k, _v) == 0;
#else
    bool _ok = setenv(_k, _v, 1) == 0;
#endif
    free(_k);
    free(_v);
    return _ok;
}

/* M8（§16.7）：计时器系挂起源的地基——单调毫秒时钟、按 deadline 排序的
   最小堆注册表、专用计时器线程。计时器线程不进 GC 世界：条目里只存
   整数和 waker 指针；唤醒复用 M7 的 lx_waker_wake（把任务重新入队）。 */
static int64_t lx_now_ms(void) {
#ifdef _WIN32
    return (int64_t)GetTickCount64();
#else
    struct timespec _ts;
    clock_gettime(CLOCK_MONOTONIC, &_ts);
    return (int64_t)_ts.tv_sec * INT64_C(1000) + (int64_t)(_ts.tv_nsec / 1000000);
#endif
}

/* deadline_in(ms) = 现在 + ms（负值归零）。投递就是一个 i64，可以存变量/reflow */
static int64_t lx_deadline_in(int64_t ms) {
    return lx_now_ms() + (ms > 0 ? ms : 0);
}

/* 命令行参数：`int main(argc, argv)` 一进来就把用户参数记下（跳过 argv[0] 程序名），
   `args()` 再按需包成 `Vec<str>`。不复制字符串——argv 活到进程退出，`lx_str` 直接
   指向它；因此 `args()` 里只有 Vec 增长会分配，和 `lines()`/`split()` 一个量级。 */
static int lx_argc;
static char **lx_argv;

static void lx_args_capture(int argc, char **argv) {
    /* argc 至少是 1（argv[0] 是程序名，可空串）；0 说明调用方自己传了个假的 */
    lx_argc = argc > 0 ? argc - 1 : 0;
    lx_argv = argc > 0 ? argv + 1 : (char **)0;
}

static int64_t lx_arg_len(void) {
    return (int64_t)lx_argc;
}

/* 越界给空串而不是 panic：`args()` 只在 [0, lx_arg_len()) 内取，这里兜底给个
   确定的空值，免得将来别处直接调时读到 NULL */
static lx_str lx_arg_at(int64_t i) {
    lx_str _s;
    if (i < 0 || i >= (int64_t)lx_argc) {
        _s.data = "";
        _s.len = 0;
        return _s;
    }
    _s.data = (const char *)lx_argv[i];
    _s.len = (int64_t)strlen(_s.data);
    return _s;
}

/* 墙钟（UTC epoch）：与上面的单调时钟是两套东西——墙钟受系统调时/NTP 影响，
   只回答「现在几点」，拿它算超时或间隔会在时钟回拨时把程序挂死。 */
static int64_t lx_wall_ms(void) {
#ifdef _WIN32
    FILETIME _ft;
    ULARGE_INTEGER _u;
    GetSystemTimeAsFileTime(&_ft);
    _u.LowPart = _ft.dwLowDateTime;
    _u.HighPart = _ft.dwHighDateTime;
    /* FILETIME 是 1601-01-01 起的 100ns；减掉到 1970 的偏移再降到毫秒 */
    return (int64_t)((_u.QuadPart - UINT64_C(116444736000000000)) / UINT64_C(10000));
#else
    struct timespec _ts;
    clock_gettime(CLOCK_REALTIME, &_ts);
    return (int64_t)_ts.tv_sec * INT64_C(1000) + (int64_t)(_ts.tv_nsec / 1000000);
#endif
}

/* epoch 秒单独走 time()：上面用 ms/1000 对 1970 前的时刻会按零取整，秒级直接取
   整数秒更省事，也和 `time_t` 的口径完全一致 */
static int64_t lx_wall_sec(void) {
    return (int64_t)time((time_t *)0);
}

/* utc_iso(sec) -> "YYYY-MM-DDTHH:MM:SSZ"。不查时区数据库、不看 locale：
   先按 86400 秒拆成「天 + 当天秒数」（负数向下取整），再用 Howard Hinnant 的
   civil_from_days 把天数还原成公历年月日——纯整数运算，1970 前后都正确。 */
static lx_str lx_utc_iso(int64_t sec) {
    /* 四位年域外直接 panic：夹到 9999 会输出一个看似合法、其实错的日期，
       比报错更难查。边界就是 0000-01-01T00:00:00Z 与 9999-12-31T23:59:59Z。 */
    if (sec < -INT64_C(62167219200) || sec > INT64_C(253402300799)) {
        lx_panic_raise((lx_str){ "utc_iso: 超出 0000-9999 年范围",
                                 (int64_t)(sizeof("utc_iso: 超出 0000-9999 年范围") - 1) });
    }
    int64_t _days = sec / INT64_C(86400);
    int64_t _rem = sec % INT64_C(86400);
    if (_rem < 0) {
        _rem += INT64_C(86400);
        _days -= 1;
    }
    int64_t _z = _days + INT64_C(719468);
    int64_t _era = (_z >= 0 ? _z : _z - INT64_C(146096)) / INT64_C(146097);
    int64_t _doe = _z - _era * INT64_C(146097); /* [0, 146096] */
    int64_t _yoe = (_doe - _doe / INT64_C(1460) + _doe / INT64_C(36524)
                    - _doe / INT64_C(146096)) / INT64_C(365); /* [0, 399] */
    int64_t _y = _yoe + _era * INT64_C(400);
    int64_t _doy = _doe - (INT64_C(365) * _yoe + _yoe / INT64_C(4) - _yoe / INT64_C(100));
    int64_t _mp = (INT64_C(5) * _doy + INT64_C(2)) / INT64_C(153); /* [0, 11] */
    int64_t _d = _doy - (INT64_C(153) * _mp + INT64_C(2)) / INT64_C(5) + 1;
    int64_t _m = _mp + (_mp < 10 ? 3 : -9); /* [1, 12] */
    if (_m <= 2) _y += 1;
    int64_t _h = _rem / INT64_C(3600);
    int64_t _mi = (_rem % INT64_C(3600)) / INT64_C(60);
    int64_t _s = _rem % INT64_C(60);
    char *_b = (char *)lx_gc_alloc(21);
    _b[0] = (char)('0' + (int)((_y / INT64_C(1000)) % 10));
    _b[1] = (char)('0' + (int)((_y / INT64_C(100)) % 10));
    _b[2] = (char)('0' + (int)((_y / INT64_C(10)) % 10));
    _b[3] = (char)('0' + (int)(_y % 10));
    _b[4] = '-';
    _b[5] = (char)('0' + (int)(_m / 10));
    _b[6] = (char)('0' + (int)(_m % 10));
    _b[7] = '-';
    _b[8] = (char)('0' + (int)(_d / 10));
    _b[9] = (char)('0' + (int)(_d % 10));
    _b[10] = 'T';
    _b[11] = (char)('0' + (int)(_h / 10));
    _b[12] = (char)('0' + (int)(_h % 10));
    _b[13] = ':';
    _b[14] = (char)('0' + (int)(_mi / 10));
    _b[15] = (char)('0' + (int)(_mi % 10));
    _b[16] = ':';
    _b[17] = (char)('0' + (int)(_s / 10));
    _b[18] = (char)('0' + (int)(_s % 10));
    _b[19] = 'Z';
    _b[20] = '\0';
    lx_str _out;
    _out.data = _b;
    _out.len = 20;
    return _out;
}

/* 伪随机：线程私有的 xorshift64*。状态不进 GC 堆、不抢全局锁——工作线程各自一份，
   可复现性只在同一线程内成立（seed 之后同线程的序列一致）。种子 0 会让 xorshift
   卡在全零，折成固定常数而不是回到自动播种。 */
static __thread uint64_t lx_rand_state;

static uint64_t lx_rand_next(void) {
    uint64_t _x = lx_rand_state;
    if (_x == 0) {
        _x = (uint64_t)lx_now_ms() ^ (uint64_t)(uintptr_t)&_x ^ UINT64_C(0x9E3779B97F4A7C15);
        if (_x == 0) _x = UINT64_C(0x9E3779B97F4A7C15);
        lx_rand_state = _x;
    }
    _x ^= _x >> 12;
    _x ^= _x << 25;
    _x ^= _x >> 27;
    lx_rand_state = _x;
    return _x * UINT64_C(2685821657736338717);
}

/* random()：一个非负 i64（丢掉最高位，免得调用方每次都得处理负数） */
static int64_t lx_random(void) {
    return (int64_t)(lx_rand_next() >> 1);
}

/* rand_range(lo, hi)：半开 [lo, hi)。空区间由发射处先 panic，这里只处理 hi > lo。
   拒绝采样去掉尾部不完整的一截，避免 `% span` 的取模偏差。 */
static int64_t lx_rand_range(int64_t lo, int64_t hi) {
    uint64_t _span = (uint64_t)hi - (uint64_t)lo;
    uint64_t _tail = (UINT64_C(0) - _span) % _span;
    uint64_t _r = lx_rand_next();
    while (_r < _tail) _r = lx_rand_next();
    return (int64_t)((uint64_t)lo + _r % _span);
}

/* seed(n)：固定当前线程的序列，便于测试复现；0 折成固定非零状态 */
static void lx_rand_seed(int64_t n) {
    uint64_t _s = (uint64_t)n;
    lx_rand_state = (_s == 0 ? UINT64_C(0x9E3779B97F4A7C15) : _s);
}

/* 无 waker 的同步等待（驱动器外的 sleep）：直接阻塞到点。 */
static void lx_sleep_blocking(int64_t left_ms) {
    if (left_ms <= 0) return;
#ifdef _WIN32
    Sleep((DWORD)(left_ms > 0x7fffffff ? 0x7fffffff : left_ms));
#else
    struct timespec _ts;
    _ts.tv_sec = (time_t)(left_ms / 1000);
    _ts.tv_nsec = (long)(left_ms % 1000) * 1000000L;
    (void)nanosleep(&_ts, NULL);
#endif
}

/* waker 引用计数：计时器可能比任务句柄活得更久（future 被丢弃但计时器已注册），
   所以句柄释放路径要等最后一个计时器归还引用（见 lx_task_handle_release）。 */
static void lx_task_handle_free(lx_task_handle *h) {
    /* ② 不释放 panic_msg.data（借用的 `lx_panic_msg`，归 GC 根管） */
    pthread_mutex_destroy(&h->mtx);
    pthread_cond_destroy(&h->cv);
    free(h);
}

static void lx_task_handle_timer_ref(void *w) {
    lx_task_handle *h = (lx_task_handle *)w;
    pthread_mutex_lock(&h->mtx);
    h->timer_refs += 1;
    pthread_mutex_unlock(&h->mtx);
}

static void lx_task_handle_timer_unref(void *w) {
    lx_task_handle *h = (lx_task_handle *)w;
    pthread_mutex_lock(&h->mtx);
    h->timer_refs -= 1;
    int last = (h->timer_refs == 0 && h->released);
    pthread_mutex_unlock(&h->mtx);
    if (last) lx_task_handle_free(h);
}

typedef struct lx_timer_ent {
    int64_t deadline;   /* 单调毫秒绝对时刻 */
    uint64_t id;        /* 注册令牌：cancel 只按 id 查，不解引用令牌，避免悬垂 */
    void *waker;        /* 任务句柄；NULL = 无人可唤醒 */
} lx_timer_ent;

static lx_timer_ent **lx_tim_heap;
static int64_t lx_tim_len, lx_tim_cap;
static pthread_mutex_t lx_tim_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t lx_tim_cv = PTHREAD_COND_INITIALIZER;
static pthread_t lx_tim_thread;
static int lx_tim_started;
static uint64_t lx_tim_next_id = 1;

/* 同刻先注册先醒（id 递增），保证并发订单的唤醒顺序确定 */
static int lx_tim_less(const lx_timer_ent *a, const lx_timer_ent *b) {
    if (a->deadline != b->deadline) return a->deadline < b->deadline;
    return a->id < b->id;
}

static void lx_tim_sift_up(int64_t i) {
    while (i > 0) {
        int64_t up = (i - 1) / 2;
        if (!lx_tim_less(lx_tim_heap[i], lx_tim_heap[up])) break;
        lx_timer_ent *t = lx_tim_heap[i];
        lx_tim_heap[i] = lx_tim_heap[up];
        lx_tim_heap[up] = t;
        i = up;
    }
}

static void lx_tim_sift_down(int64_t i) {
    for (;;) {
        int64_t l = i * 2 + 1, r = l + 1, m = i;
        if (l < lx_tim_len && lx_tim_less(lx_tim_heap[l], lx_tim_heap[m])) m = l;
        if (r < lx_tim_len && lx_tim_less(lx_tim_heap[r], lx_tim_heap[m])) m = r;
        if (m == i) break;
        lx_timer_ent *t = lx_tim_heap[i];
        lx_tim_heap[i] = lx_tim_heap[m];
        lx_tim_heap[m] = t;
        i = m;
    }
}

static void lx_tim_push(lx_timer_ent *e) {
    if (lx_tim_len == lx_tim_cap) {
        int64_t cap = lx_tim_cap ? lx_tim_cap * 2 : 8;
        lx_timer_ent **p = (lx_timer_ent **)realloc(lx_tim_heap, (size_t)cap * sizeof(*p));
        if (!p) { fprintf(stderr, "panic: out of memory\\n"); exit(1); }
        lx_tim_heap = p;
        lx_tim_cap = cap;
    }
    lx_tim_heap[lx_tim_len] = e;
    lx_tim_len += 1;
    lx_tim_sift_up(lx_tim_len - 1);
}

/* 按下标摘除：末尾补位后先往下、再往上调（两个方向都只能是一个） */
static void lx_tim_remove_at(int64_t i) {
    lx_tim_len -= 1;
    if (i != lx_tim_len) {
        lx_tim_heap[i] = lx_tim_heap[lx_tim_len];
        lx_tim_sift_down(i);
        lx_tim_sift_up(i);
    }
}

static lx_timer_ent *lx_tim_pop(void) {
    if (lx_tim_len == 0) return (lx_timer_ent *)0;
    lx_timer_ent *e = lx_tim_heap[0];
    lx_tim_remove_at(0);
    return e;
}

/* 计时器线程：堆顶未到点就按剩余时间定时等，到点摘出并在锁外唤醒。
   新插入的更早 deadline 会 broadcast 打断等待；醒来后重新按单调时钟判定，
   墙钟跳变只影响延迟、不影响正确性（早醒会再等一轮）。 */
static void *lx_tim_main(void *arg) {
    (void)arg;
    pthread_mutex_lock(&lx_tim_mtx);
    for (;;) {
        if (lx_tim_len == 0) {
            pthread_cond_wait(&lx_tim_cv, &lx_tim_mtx);
            continue;
        }
        int64_t now = lx_now_ms();
        int64_t wait = lx_tim_heap[0]->deadline - now;
        if (wait > 0) {
            struct timespec ts;
#ifdef _WIN32
            ts.tv_sec = (long)time((time_t *)0) + (long)(wait / 1000);
            ts.tv_nsec = (long)(wait % 1000) * 1000000L;
#else
            clock_gettime(CLOCK_REALTIME, &ts);
            ts.tv_sec += (time_t)(wait / 1000);
            ts.tv_nsec += (long)(wait % 1000) * 1000000L;
            if (ts.tv_nsec >= 1000000000L) {
                ts.tv_sec += 1;
                ts.tv_nsec -= 1000000000L;
            }
#endif
            pthread_cond_timedwait(&lx_tim_cv, &lx_tim_mtx, &ts);
            continue;
        }
        lx_timer_ent *e = lx_tim_pop();
        if (!e) continue;
        void *w = e->waker;
        pthread_mutex_unlock(&lx_tim_mtx);
        if (w) lx_waker_wake(w);
        free(e);
        if (w) lx_task_handle_timer_unref(w);
        pthread_mutex_lock(&lx_tim_mtx);
    }
    pthread_mutex_unlock(&lx_tim_mtx);
    return (void *)0;
}

/* 注册：返回令牌（不是指针）。waker 为 NULL 时到点只清理不唤醒。 */
static int64_t lx_timer_register(int64_t deadline, void *waker) {
    lx_timer_ent *e = (lx_timer_ent *)calloc(1, sizeof(lx_timer_ent));
    if (!e) { fprintf(stderr, "panic: out of memory\\n"); exit(1); }
    e->deadline = deadline;
    e->waker = waker;
    if (waker) lx_task_handle_timer_ref(waker);
    pthread_mutex_lock(&lx_tim_mtx);
    e->id = lx_tim_next_id;
    lx_tim_next_id += 1;
    lx_tim_push(e);
    if (!lx_tim_started) {
        lx_tim_started = 1;
        if (pthread_create(&lx_tim_thread, (const pthread_attr_t *)0, lx_tim_main,
                           (void *)0) == 0) {
            pthread_detach(lx_tim_thread);
        }
    }
    pthread_cond_broadcast(&lx_tim_cv);
    pthread_mutex_unlock(&lx_tim_mtx);
    return (int64_t)e->id;
}

/* 取消：只在未触发时命中；令牌已触发/已撤销时为 no-op。 */
static void lx_timer_cancel(int64_t tok) __attribute__((unused));
static void lx_timer_cancel(int64_t tok) {
    if (tok == 0) return;
    lx_timer_ent *hit = (lx_timer_ent *)0;
    pthread_mutex_lock(&lx_tim_mtx);
    for (int64_t i = 0; i < lx_tim_len; i += 1) {
        if (lx_tim_heap[i]->id == (uint64_t)tok) {
            hit = lx_tim_heap[i];
            lx_tim_remove_at(i);
            break;
        }
    }
    pthread_mutex_unlock(&lx_tim_mtx);
    if (hit) {
        void *w = hit->waker;
        free(hit);
        if (w) lx_task_handle_timer_unref(w);
    }
}

/* §17.20：已注册、尚未触发或取消的计时器数量（观测用：验证取消真的把
   计时器摘掉了，而不是留一个陈旧唤醒）。持堆锁读取，多线程安全。 */
static int64_t lx_timer_pending(void) __attribute__((unused));
static int64_t lx_timer_pending(void) {
    pthread_mutex_lock(&lx_tim_mtx);
    int64_t n = lx_tim_len;
    pthread_mutex_unlock(&lx_tim_mtx);
    return n;
}
typedef struct lx_sleep_env {
    int64_t deadline;   /* 单调毫秒绝对时刻 */
    int64_t tok;        /* 注册令牌（0 = 未注册） */
    int st;             /* 0 = 未注册，1 = 已注册，2 = Ready */
} lx_sleep_env;

/* `sleep(d)` 的 poll：首次注册计时器并 Pending，到点后再来就 Ready。
   早醒（旧计时器残留的 waker、假唤醒）时自己的计时器仍在，等它再响。 */
static int lx_sleep_poll(void *envv, void *ret, void *w) {
    lx_sleep_env *e = (lx_sleep_env *)envv;
    (void)ret;
    if (e->st == 2) return 0; /* 幂等：已取消/已触发后再 poll 立即 Ready */
    if (e->st != 2 && lx_check_cancelled()) {
        /* §10.2：取消点在 .await——睡到一半被取消就不必等满时长，也不伪造
           结果：只把这一次 sleep 提前收尾，任务体自己决定下一步。 */
        if (e->tok) { lx_timer_cancel(e->tok); e->tok = 0; }
        e->st = 2;
        return 0;
    }
    if (e->st == 0) {
        if (!w) {
            lx_sleep_blocking(e->deadline - lx_now_ms());
            e->st = 2;
            return 0;
        }
        e->st = 1;
        e->tok = lx_timer_register(e->deadline, w);
        return 1;
    }
    if (lx_now_ms() < e->deadline) return 1;
    e->st = 2;
    return 0;
}

/* `sleep` 的取消钩子：解除计时器注册并直接置 Ready——取消点与 poll 里的
   检查走同一条终态（不伪造结果，只是不再睡满剩余时长）。 */
static void lx_sleep_cancel(void *envv) {
    lx_sleep_env *e = (lx_sleep_env *)envv;
    if (e->tok) { lx_timer_cancel(e->tok); e->tok = 0; }
    e->st = 2;
}

/* M8（§16.7）：组合子 future 的站点无关外壳。结果槽按站点不同
   （`Result<T, Timeout>` 或竞速的 `T`），所以 poll 函数是站点级的，
   外壳与状态统一。 */
typedef struct lx_wt_env {
    lx_future *inner;   /* 内层 future（包在 GC 对象里，随外壳保活） */
    int64_t deadline;   /* 单调毫秒绝对时刻 */
    int64_t tok;        /* 自己的计时器令牌（0 = 未注册） */
} lx_wt_env;

typedef struct lx_race_env {
    lx_future *a;
    lx_future *b;
} lx_race_env;

/* §16.7：组合子 future 的取消钩子——向下递归到内层 future（它们的计时器
   一并解除），再撤掉自己的看门狗。两个分支都取消后，wrapper 再 poll 时
   内层已立即 Ready，走正常路径产出（with_timeout 拿到 Ok(内层值)、race
   取 a 的值），无需额外状态。 */
static void lx_wt_cancel(void *envv) {
    lx_wt_env *e = (lx_wt_env *)envv;
    lx_future_cancel(e->inner);
    if (e->tok) { lx_timer_cancel(e->tok); e->tok = 0; }
}
static void lx_race_cancel(void *envv) {
    lx_race_env *e = (lx_race_env *)envv;
    lx_future_cancel(e->a);
    lx_future_cancel(e->b);
}

/* 任务体收尾：pending 归零时唤醒 drain。
   必须在 `lx_task_finish` **之前**调用——finish 置 done 会放走等待方，
   而等待方（`lx_task_handle_release`）拿到 done 后会立刻 free 句柄；
   这里还要读 `h->group` / `h->cleanup`，放到 finish 之后就是 UAF
   （Linux 上 `spawn { … }` + `h.await` 约三分之一概率 SIGSEGV，
   ASan 报 lx_task_group_task_done 读已释放的 lx_task_handle）。 */
static void lx_task_group_task_done(lx_task_handle *h) {
    lx_task_group *g;
    if (!h) return;
    g = h->group;
    if (!g) return;
    pthread_mutex_lock(&g->mtx);
    /* §10.3 / §9.4：子任务报告向上归并——只搬记录与引用，不分配、不重排 */
    lx_cleanup_merge(&g->cleanup, &h->cleanup);
    g->pending -= 1;
    if (g->pending <= 0) pthread_cond_broadcast(&g->cv);
    pthread_mutex_unlock(&g->mtx);
}

/* §16.6 块退出语义：正常退出 = 等待块内全部未完成子任务完成再返回。
   等待期间登记为安全阻塞（回收者可直接扫本线程）。 */
void lx_task_group_end(lx_task_group *g) {
    lx_gc_mark_waiter();
    pthread_mutex_lock(&g->mtx);
    while (g->pending > 0) pthread_cond_wait(&g->cv, &g->mtx);
    /* 从父组子组链上摘下来（本组已 drain，之后不会再需要取消传播） */
    if (g->parent) {
        pthread_mutex_lock(&g->parent->mtx);
        lx_task_group **pp = &g->parent->first_child;
        while (*pp && *pp != g) pp = &(*pp)->sibling;
        if (*pp) *pp = g->sibling;
        pthread_mutex_unlock(&g->parent->mtx);
    }    g->refs -= 1;
    int dead = (g->refs == 0);
    pthread_mutex_unlock(&g->mtx);
    lx_gc_unmark_waiter();
    lx_task_group_cur = g->parent;   /* 恢复外层上下文（嵌套块 / 任务体基线） */
    /* refs 归零后不可能再有新 spawn（spawn 只在块词法范围内出现），
       也不会再有 pending（drain 已等完），可以安全释放 */
    if (dead) lx_task_group_free(g);
}

void *lx_task_wait(lx_task_handle *h) {
    lx_gc_mark_waiter();
    pthread_mutex_lock(&h->mtx);
    while (!h->done) pthread_cond_wait(&h->cv, &h->mtx);
    h->joined = 1;
    pthread_mutex_unlock(&h->mtx);
    lx_gc_unmark_waiter();
    if (h->has_panic) {
        /* 子任务 panic 传播到等待方（§5 展开语义照常走） */
        lx_panicking = 0;
        lx_panic_raise(h->panic_msg);
    }
    return lx_task_ret(h);
}

/* 句柄释放路径：先等任务完成（结果槽写入已收尾），再归还组引用。
   没被 await 过的句柄在这里兜底等待——块退出 drain 覆盖不到的
   「句柄先于块结束离开作用域」情形由此补齐。 */
void lx_task_handle_release(lx_task_handle *h) {
    if (!h) return;
    pthread_mutex_lock(&h->mtx);
    int need_wait = !h->done;
    pthread_mutex_unlock(&h->mtx);
    if (need_wait) (void)lx_task_wait(h);
    lx_task_group *g = h->group;
    int dead = 0;
    if (g) {
        pthread_mutex_lock(&g->mtx);
        /* §16.6：先从组 kids 链里摘下（组释放前句柄必然已归还） */
        if (h->kprev) h->kprev->knext = h->knext;
        else if (g->kids == (struct lx_task_handle *)h) g->kids = h->knext;
        if (h->knext) h->knext->kprev = h->kprev;
        h->kprev = h->knext = (struct lx_task_handle *)0;
        g->refs -= 1;
        dead = (g->refs == 0 && g->pending == 0);
        pthread_mutex_unlock(&g->mtx);
    }
    /* M8：计时器可能还握着这个 waker（被丢弃的 sleep / 超时的
       with_timeout）：等最后一个计时器归还引用再真正释放。 */
    pthread_mutex_lock(&h->mtx);
    int can_free = (h->timer_refs == 0);
    if (!can_free) h->released = 1;
    pthread_mutex_unlock(&h->mtx);
    if (can_free) lx_task_handle_free(h);
    if (dead) lx_task_group_free(g);
}

/* §17.7：协作式取消。cancel(h) 只置单任务标志；check_cancelled() 读
   当前上下文——任务体读自己的标志（再或组标志），块体读组标志。 */
void lx_task_cancel(lx_task_handle *h) {
    if (!h) return;
    pthread_mutex_lock(&h->mtx);
    int was = h->cancelled;
    h->cancelled = 1;
    pthread_mutex_unlock(&h->mtx);
    /* 幂等：已置过位就不再重复唤醒；挂起的任务要立即重新入队，才可能在
       下一个 .await 处看到标志（否则得等自己的计时器到点） */
    if (!was) lx_waker_wake(h);
}

int lx_check_cancelled(void) {
    if (lx_task_cur) {
        pthread_mutex_lock(&lx_task_cur->mtx);
        int c = lx_task_cur->cancelled;
        pthread_mutex_unlock(&lx_task_cur->mtx);
        if (c) return 1;
    }
    /* §17.7：组级取消沿 parent 链向下传播——嵌套组里的子任务也看得到外层组的取消 */
    return lx_task_group_chain_cancelled(lx_task_group_cur);
}

"#,
        );
        // B7：字符串方法运行期。trim 系列返回原缓冲的视图（不额外分配），
        // to_upper/lower/repeat/replace 复制出新缓冲；index_of/count/starts_with/
        // ends_with/contains 只读不分配。trim 的空白集是 Unicode White_Space，
        // 大小写走压缩区间表（见 unicode_case_tbl.c.in），1:N 展开原样透传。
        self.out.push_str(CASE_TABLES);
        self.out.push_str(
            r#"
/* 前向声明：码点解码器定义在下方，trim / 大小写都要先解出码点 */
static int64_t lx_utf8_decode(lx_str s, int64_t i, int64_t *n);
/* Unicode White_Space 的 25 个码点（压缩成 11 条判定） */
static bool lx_ws_cp(uint32_t cp) {
    return cp == 0x20 || (cp >= 0x09 && cp <= 0x0D) || cp == 0x85 || cp == 0xA0
        || cp == 0x1680 || (cp >= 0x2000 && cp <= 0x200A)
        || cp == 0x2028 || cp == 0x2029 || cp == 0x202F || cp == 0x205F || cp == 0x3000;
}
/* 解析阶段的前导空白判定：只认 ASCII，非 ASCII 首字节本来就会被 strtod 拒掉 */
static int lx_str_is_ws(char c) { return c==' '||c=='\t'||c=='\n'||c=='\r'; }
static lx_str lx_str_trim_start(lx_str s) {
    int64_t lo = 0, n = 0;
    while (lo < s.len) {
        uint32_t cp = (uint32_t)lx_utf8_decode(s, lo, &n);
        if (!lx_ws_cp(cp)) break;
        lo += n;
    }
    return (lx_str){ s.data + lo, s.len - lo };
}
static lx_str lx_str_trim_end(lx_str s) {
    int64_t hi = 0, i = 0, n = 0;
    while (i < s.len) {
        uint32_t cp = (uint32_t)lx_utf8_decode(s, i, &n);
        if (!lx_ws_cp(cp)) hi = i + n;
        i += n;
    }
    return (lx_str){ s.data, hi };
}
static lx_str lx_str_trim(lx_str s) { return lx_str_trim_end(lx_str_trim_start(s)); }
/* 表按 cp 升序、区间互不重叠：二分定位后加 delta */
static uint32_t lx_case_map(uint32_t cp, const lx_case_rec *t, int n) {
    int lo = 0, hi = n - 1;
    while (lo <= hi) {
        int mid = lo + (hi - lo) / 2;
        if (cp < t[mid].lo) hi = mid - 1;
        else if (cp > t[mid].hi) lo = mid + 1;
        else return (uint32_t)((int64_t)cp + t[mid].delta);
    }
    return cp;
}
static uint32_t lx_char_upper(uint32_t cp) {
    return lx_case_map(cp, lx_case_upper_tbl, (int)(sizeof lx_case_upper_tbl / sizeof lx_case_upper_tbl[0]));
}
static uint32_t lx_char_lower(uint32_t cp) {
    return lx_case_map(cp, lx_case_lower_tbl, (int)(sizeof lx_case_lower_tbl / sizeof lx_case_lower_tbl[0]));
}
/* 码点 → UTF-8 写入 p，返回字节数；非法码点落 U+FFFD */
static int64_t lx_utf8_put(uint32_t cp, char *p) {
    if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) cp = 0xFFFD;
    if (cp < 0x80) { p[0] = (char)cp; return 1; }
    if (cp < 0x800) {
        p[0] = (char)(0xC0 | (cp >> 6));
        p[1] = (char)(0x80 | (cp & 0x3F));
        return 2;
    }
    if (cp < 0x10000) {
        p[0] = (char)(0xE0 | (cp >> 12));
        p[1] = (char)(0x80 | ((cp >> 6) & 0x3F));
        p[2] = (char)(0x80 | (cp & 0x3F));
        return 3;
    }
    p[0] = (char)(0xF0 | (cp >> 18));
    p[1] = (char)(0x80 | ((cp >> 12) & 0x3F));
    p[2] = (char)(0x80 | ((cp >> 6) & 0x3F));
    p[3] = (char)(0x80 | (cp & 0x3F));
    return 4;
}
/* 逐码点映射并重新编码。输出上界 2*len+4：ASCII 只映射到 ASCII（1 字节对 1 字节），
   其余码点至少占 2 字节、最多编码成 4 字节。 */
static lx_str lx_str_case(lx_str s, const lx_case_rec *t, int n) {
    char *p = lx_gc_new((size_t)s.len * 2 + 4);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    int64_t out = 0, i = 0, step = 0;
    while (i < s.len) {
        uint32_t cp = (uint32_t)lx_utf8_decode(s, i, &step);
        out += lx_utf8_put(lx_case_map(cp, t, n), p + out);
        i += step;
    }
    p[out] = '\0';
    return (lx_str){ p, out };
}
static lx_str lx_str_to_lower(lx_str s) {
    return lx_str_case(s, lx_case_lower_tbl, (int)(sizeof lx_case_lower_tbl / sizeof lx_case_lower_tbl[0]));
}
static lx_str lx_str_to_upper(lx_str s) {
    return lx_str_case(s, lx_case_upper_tbl, (int)(sizeof lx_case_upper_tbl / sizeof lx_case_upper_tbl[0]));
}
static bool lx_str_starts_with(lx_str s, lx_str pre) {
    return pre.len <= s.len && memcmp(s.data, pre.data, (size_t)pre.len) == 0;
}
static bool lx_str_ends_with(lx_str s, lx_str suf) {
    return suf.len <= s.len && memcmp(s.data + (s.len - suf.len), suf.data, (size_t)suf.len) == 0;
}
static int64_t lx_str_index_of(lx_str s, lx_str sub) {
    if (sub.len == 0) return 0;
    if (sub.len > s.len) return -1;
    for (int64_t i = 0; i + sub.len <= s.len; i += 1)
        if (memcmp(s.data + i, sub.data, (size_t)sub.len) == 0) return i;
    return -1;
}
static bool lx_str_contains(lx_str s, lx_str sub) { return lx_str_index_of(s, sub) >= 0; }
static int64_t lx_str_count(lx_str s, lx_str sub) {
    if (sub.len == 0) return 0;
    int64_t n = 0;
    for (int64_t i = 0; i + sub.len <= s.len; ) {
        if (memcmp(s.data + i, sub.data, (size_t)sub.len) == 0) { n += 1; i += sub.len; }
        else { i += 1; }
    }
    return n;
}
static lx_str lx_str_repeat(lx_str s, int64_t n) {
    if (n < 0) n = 0;
    int64_t total = s.len * n;
    char *p = lx_gc_new((size_t)total + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    for (int64_t k = 0; k < n; k += 1) memcpy(p + k * s.len, s.data, (size_t)s.len);
    p[total] = '\0';
    return (lx_str){ p, total };
}
static lx_str lx_str_replace(lx_str s, lx_str from, lx_str to) {
    if (from.len == 0) return (lx_str){ s.data, s.len };
    int64_t cnt = 0;
    for (int64_t i = 0; i + from.len <= s.len; ) {
        if (memcmp(s.data + i, from.data, (size_t)from.len) == 0) { cnt += 1; i += from.len; }
        else { i += 1; }
    }
    int64_t total = (s.len - cnt * from.len) + cnt * to.len;
    char *p = lx_gc_new((size_t)total + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    int64_t w = 0;
    for (int64_t i = 0; i < s.len; ) {
        if (i + from.len <= s.len && memcmp(s.data + i, from.data, (size_t)from.len) == 0) {
            memcpy(p + w, to.data, (size_t)to.len); w += to.len; i += from.len;
        } else { p[w] = s.data[i]; w += 1; i += 1; }
    }
    p[total] = '\0';
    return (lx_str){ p, total };
}
/* S2：按 UTF-8 解出一个码点，*n 写回消耗的字节数。
   只校验首字节与续字节的形状，不做最长编码/代理区校验；坏字节各产出一个 U+FFFD。 */
static int64_t lx_utf8_decode(lx_str s, int64_t i, int64_t *n) {
    unsigned char c = (unsigned char)s.data[i];
    if (c < 0x80) { *n = 1; return (int64_t)c; }
    int len = (c >= 0xF0) ? 4 : (c >= 0xE0) ? 3 : (c >= 0xC0) ? 2 : 0;
    if (len == 0 || i + len > s.len) { *n = 1; return 0xFFFD; }
    int64_t cp = c & (len == 2 ? 0x1F : len == 3 ? 0x0F : 0x07);
    for (int k = 1; k < len; k += 1) {
        unsigned char cc = (unsigned char)s.data[i + k];
        if (0x80 != (cc & 0xC0)) { *n = 1; return 0xFFFD; }
        cp = (cp << 6) | (cc & 0x3F);
    }
    *n = len;
    return cp;
}
/* S2：十进制整数解析。整串必须消费完：允许一个正负号，其余全是数字；
   空串、多余字符、溢出都返回 false。 */
static bool lx_str_parse_i64(lx_str s, int64_t *out) {
    int64_t i = 0;
    int neg = 0;
    uint64_t acc = 0;
    if (s.len == 0) return false;
    if (s.data[0] == '+' || s.data[0] == '-') { neg = (s.data[0] == '-'); i = 1; }
    if (i >= s.len) return false;
    for (; i < s.len; i += 1) {
        unsigned char c = (unsigned char)s.data[i];
        if (c < '0' || c > '9') return false;
        unsigned d = (unsigned)(c - '0');
        if (acc > (UINT64_MAX - d) / 10u) return false;
        acc = acc * 10u + d;
        if (!neg && acc > (uint64_t)INT64_MAX) return false;
        if (neg && acc > (uint64_t)INT64_MAX + 1u) return false;
    }
    *out = neg ? (int64_t)(0u - acc) : (int64_t)acc;
    return true;
}
static bool lx_str_parse_i32(lx_str s, int32_t *out) {
    int64_t v = 0;
    if (!lx_str_parse_i64(s, &v)) return false;
    if (v < INT32_MIN || v > INT32_MAX) return false;
    *out = (int32_t)v;
    return true;
}
/* S2：浮点解析交给 strtod，但要求 endptr 走到串尾（不忽略尾随字符）。 */
static bool lx_str_parse_f64(lx_str s, double *out) {
    if (s.len == 0) return false;
    /* strtod 会跳过前导空白，这里显式拒绝，口径与 to_i32/to_i64 一致 */
    if (lx_str_is_ws(s.data[0])) return false;
    char *buf = lx_gc_new((size_t)s.len + 1);
    if (!buf) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memcpy(buf, s.data, (size_t)s.len);
    buf[s.len] = '\0';
    char *end = NULL;
    double v = strtod(buf, &end);
    if (!end || end != buf + s.len) return false;
    *out = v;
    return true;
}
"#,
        );

        // C14：运行库到此为止。切分时按这个标记把前面那段拆成 lx_rt.h + lx_rt.c，
        // 之后的内容都是程序相关（类型、辅助函数、函数体），进头文件或各模块的 TU。
        // 用文本标记而不是偏移量：emit 之后还有占位符替换会改变长度。
        if self.split {
            self.out.push_str("\n/*@runtime-end*/\n");
        }

        // 函数体先全部生成（闭包会在这期间被收集）
        self.compute_suspending(prog);
        let mut bodies = String::new();
        for item in &prog.items {
            if let Item::Fn(f) = item {
                if self.fns.contains_key(&f.name) {
                    if self.split {
                        let _ = writeln!(bodies, "/*@u {}*/", unit_key(&f.name));
                    }
                    self.cur_unit = unit_key(&f.name).to_string();
                    bodies.push_str(&self.gen_fn(f));
                }
            }
        }
        for item in &prog.items {
            if let Item::Impl(b) = item {
                if matches!(&b.target, Type::Path { args, .. } if !args.is_empty()) {
                    continue;
                }
                let Some((key, sym, self_cty)) = self.impl_target_parts(&b.target) else {
                    continue;
                };
                for m in &b.methods {
                    // core 的预置方法被用户 impl 覆盖时，只生成用户那份（§6.19）
                    let Some(sig) = self.methods.get(&(key.clone(), m.name.clone())) else {
                        continue;
                    };
                    if sig.decl != m.span.start {
                        continue;
                    }
                    if self.split {
                        let _ = writeln!(bodies, "/*@u {}*/", unit_key(&key));
                    }
                    self.cur_unit = unit_key(&key).to_string();
                    bodies.push_str(&self.gen_method(&key, &sym, &self_cty, m));
                }
            }
        }
        // trait 默认方法回落体：按合成声明逐个生成本类型的方法体。
        for (key, sym, self_cty, m, assoc) in std::mem::take(&mut self.fallback_methods) {
            if self.split {
                let _ = writeln!(bodies, "/*@u {}*/", unit_key(&key));
            }
            self.cur_unit = unit_key(&key).to_string();
            // 回落体里的 `Self::Item` 投影按本 impl 绑定回落；发射前挂回关联类型映射。
            let saved_assoc = std::mem::replace(&mut self.assoc_cty, assoc);
            bodies.push_str(&self.gen_method(&key, &sym, &self_cty, &m));
            self.assoc_cty = saved_assoc;
        }
        // Vec 句柄只需要 void*，可以放在 struct 之前
        for elem in self.vec_order.clone() {
            let name = format!("lx_vec_{}", self.mangle(&elem));
            let _ = writeln!(
                self.out,
                "typedef struct {name} {{ void *data; int64_t len; int64_t cap; }} {name};\n"
            );
        }
        for elem in self.slice_order.clone() {
            let name = format!("lx_slice_{}", self.mangle(&elem));
            let _ = writeln!(
                self.out,
                "typedef struct {name} {{ void *data; int64_t len; }} {name};\n"
            );
        }
        // Vec 的 pop 返回 Option<T>，先保证每个 Vec 元素类型的 Option 已实例化
        for elem in self.vec_order.clone() {
            let _ = self.instantiate_enum("Option", &[elem]);
        }
        // struct / 元组 / 枚举的 typedef 互相引用时按依赖排序（元组可含 struct 或枚举，
        // struct 与枚举载荷也可含元组）
        for item in self.typedef_order() {
            match item {
                TdItem::Enum(name) => self.emit_enum_tag(&name),
                TdItem::Tuple(items) => {
                    let name = tuple_name(&items);
                    let _ = write!(self.out, "typedef struct {name} {{");
                    for (i, t) in items.iter().enumerate() {
                        let f = format!("f{i}");
                        let _ = write!(self.out, " {};", payload_field_decl(t, &f));
                    }
                    let _ = writeln!(self.out, " }} {name};\n");
                }
                // 泛型实例化可能在生成函数体时新增 struct，typedef 放到这里统一吐
                TdItem::Struct(name) => {
                    let fields = self.structs[&name].clone();
                    let _ = writeln!(self.out, "typedef struct {name} {{");
                    for (fname, fty) in fields {
                        let _ = writeln!(self.out, "    {};", payload_field_decl(&fty, &fname));
                    }
                    let _ = writeln!(self.out, "}} {name};\n");
                }
            }
        }

        // `impl Ord for P {}`：按字段声明顺序生成字典序比较（§11.4.2）。
        // 先发全部原型再发定义——字段里嵌套另一个 Ord struct 时生成顺序无所谓。
        let mut ord_names: Vec<String> = self
            .ord_types
            .iter()
            .filter(|n| self.structs.contains_key(*n))
            .cloned()
            .collect();
        ord_names.sort();
        let vis = self.vis();
        for n in &ord_names {
            let _ = writeln!(self.out, "{vis}int lx_ord_{n}(const {n} *a, const {n} *b);");
        }
        if !ord_names.is_empty() {
            self.out.push('\n');
        }
        // C14：`lx_ord_<P>` 的调用点散在各单元（`<`、`sort`、`dedup` 都落它），
        // 所以定义在切分下不能留在头文件里——攒进 `*inst` 单元（与上面那批
        // `{n}_cmp` 同一个家），头里只留前面发的那批原型（§6.19.6）。
        let mut ord_defs = String::new();
        for n in &ord_names {
            let fields = self.structs[n].clone();
            // 先把逐字段的比较攒齐：空 struct 不该生成一个没用的 `_c`
            let mut lines = Vec::new();
            for (fname, fty) in &fields {
                match self.ord_cmp_expr(&format!("a->{fname}"), &format!("b->{fname}"), fty) {
                    Some(ce) => lines.push(format!("    if ((_c = {ce}) != 0) return _c;")),
                    None => {
                        // sema 的 check_ord_impls 已经拦过，这里只是兜底
                        self.err(
                            "LX0251",
                            format!("字段 `{n}.{fname}` 的类型无法生成 Ord 比较"),
                            Span::default(),
                        );
                    }
                }
            }
            let _ = writeln!(
                ord_defs,
                "{vis}int lx_ord_{n}(const {n} *a, const {n} *b) {{"
            );
            if !lines.is_empty() {
                let _ = writeln!(ord_defs, "    int _c;");
                for l in lines {
                    let _ = writeln!(ord_defs, "{l}");
                }
            }
            let _ = writeln!(ord_defs, "    return 0;");
            let _ = writeln!(ord_defs, "}}");
            ord_defs.push('\n');
        }
        // 整段编译照旧就地输出（一个字节都不变）；切分下改走单元文件。
        if self.split {
            if !ord_defs.is_empty() {
                self.split_unit_defs.push(("*inst".to_string(), ord_defs));
            }
        } else {
            self.out.push_str(&ord_defs);
        }

        // `a.cmp(&b)`：`impl Ord` 的“读三态”入口（§11.4.2）。
        // 序已经由 `lx_ord_<P>` 给出，这里只把 int 折成 `Ordering` 枚举值——
        // 枚举的 C 形态是 `{ int32_t tag; }`，所以落一个 tagged 复合字面量。
        let ord_name = self.qualified_type_name("Ordering");
        let ord_def = ord_name.as_ref().and_then(|n| self.enums.get(n).cloned());
        if let (Some(ord_name), Some(def)) = (ord_name, ord_def) {
            let tag = |v: &str| def.variants.iter().position(|x| x.name == v);
            if let (Some(less), Some(equal), Some(greater)) =
                (tag("Less"), tag("Equal"), tag("Greater"))
            {
                for n in &ord_names {
                    // 签名在 collect 阶段就登记好了（decl == 0 表示“编译器生成的 cmp”）；
                    // 用户自己在 `impl P` 里写了 `cmp` 就不重复生成
                    let generated = self
                        .methods
                        .get(&(n.clone(), "cmp".to_string()))
                        .is_some_and(|sig| sig.decl == 0);
                    if !generated {
                        continue;
                    }
                    let ord = CTy::Named(ord_name.clone());
                    let vis = self.vis();
                    self.mono_bodies.push(format!(
                        "{vis}{} {n}_cmp(const {n} *v_self, const {n} *a0) {{\n                             int _c = lx_ord_{n}(v_self, a0);\n                             return ({}){{ .tag = _c < 0 ? {less} : (_c > 0 ? {greater} : {equal}) }};\n}}\n",
                        ord.c(),
                        ord.c()
                    ));
                }
            }
        }

        // B9.2b：迭代器句柄的 next 形参要用元素类型指针，故排在上面那批 typedef 之后
        for elem in self.iter_order.clone() {
            let name = format!("lx_iter_{}", self.mangle(&elem));
            let _ = writeln!(
                self.out,
                "typedef struct {{ void *st; bool (*nx)(void *, {} *out); }} {name};\n",
                elem.c()
            );
        }
        let _ = writeln!(self.out, "");

        for elem in self.vec_order.clone() {
            let name = format!("lx_vec_{}", self.mangle(&elem));
            let e = elem.c();
            let _ = writeln!(
                self.out,
                "static {name} {name}_new(void) {{ {name} v = {{NULL, 0, 0}}; return v; }}"
            );
            let _ = writeln!(
                self.out,
                "static int64_t {name}_len(const {name} *v) {{ return v->len; }}"
            );
            let _ = writeln!(
                self.out,
                "static void {name}_check(const {name} *v, int64_t i) {{ if (i < 0 || i >= v->len) {{ fprintf(stderr, \"panic: vec index out of bounds\\n\"); exit(1); }} }}"
            );
            let _ = writeln!(self.out, "static void {name}_push({name} *v, {e} x) {{");
            let _ = writeln!(self.out, "    if (v->len == v->cap) {{");
            let _ = writeln!(self.out, "        int64_t nc = v->cap ? v->cap * 2 : 4;");
            // C11.2：托管模式下数据缓冲是 GC 对象，不能再用 realloc——换一块会
            // 让对象起点变化，切片/字符串视图指向的旧区间就成了悬垂指针。这里
            // 改成"新块 + 拷贝"，旧块不再被引用，下一轮回收自然释放。
            let _ = writeln!(self.out, "        void *nd;");
            let _ = writeln!(
                self.out,
                "        if (LX_GC_ON) {{ nd = lx_gc_alloc((size_t)nc * sizeof({e})); \
                if (v->data) memcpy(nd, v->data, (size_t)v->cap * sizeof({e})); \
                lx_gc_keep(nd); }} else {{ nd = realloc(v->data, (size_t)nc * sizeof({e})); }}"
            );
            let _ = writeln!(
                self.out,
                "        if (!nd) {{ fprintf(stderr, \"panic: out of memory\\n\"); exit(1); }}"
            );
            let _ = writeln!(self.out, "        v->data = nd; v->cap = nc;");
            let _ = writeln!(self.out, "    }}");
            let _ = writeln!(self.out, "    (({e} *)v->data)[v->len++] = x;");
            let _ = writeln!(self.out, "}}");
            if let Some(opt) = self.instantiate_enum("Option", &[elem.clone()]) {
                let def = self.enums.get(&opt).cloned();
                let some = def
                    .as_ref()
                    .and_then(|d| d.variants.iter().position(|v| v.name == "Some"))
                    .unwrap_or(0);
                let none = def
                    .as_ref()
                    .and_then(|d| d.variants.iter().position(|v| v.name == "None"))
                    .unwrap_or(1);
                let _ = writeln!(self.out, "static {opt} {name}_pop({name} *v) {{");
                let _ = writeln!(self.out, "    {opt} r;");
                let _ = writeln!(
                    self.out,
                    "    if (v->len == 0) {{ r.tag = {none}; return r; }}"
                );
                let _ = writeln!(self.out, "    v->len -= 1;");
                let _ = writeln!(
                    self.out,
                    "    r.tag = {some}; r.u.Some.f0 = (({e} *)v->data)[v->len]; return r;"
                );
                let _ = writeln!(self.out, "}}\n");
            }
        }
        // B8：哈希表句柄（Map 与 Set 共用，Set 的值恒为 bool）。放在 struct/enum
        // typedef 之后，值类型可以是指向已定义结构体的指针。
        for (k, v) in self.map_order.clone() {
            self.emit_key_helpers(&k);
            self.emit_map_runtime(&k, &v);
        }

        // B9.2c：Map/Set 的迭代器状态里直接嵌了哈希表句柄（`{ lx_map_x_y src; int64_t i; }`），
        // 所以这批 typedef 必须排在 Map 运行时之后；元素类型侧的顺序约束见上面的句柄 typedef 注释。
        for st in self.iter_states.clone() {
            let _ = write!(self.out, "{st}");
        }
        for elem in self.slice_order.clone() {
            let name = format!("lx_slice_{}", self.mangle(&elem));
            let e = elem.c();
            let _ = writeln!(
                self.out,
                "static {name} {name}_range(void *p, int64_t n, int64_t lo, int64_t hi) {{"
            );
            let _ = writeln!(
                self.out,
                "    if (lo < 0 || hi < lo || hi > n) {{ fprintf(stderr, \"panic: slice out of bounds\\n\"); exit(1); }}"
            );
            let _ = writeln!(
                self.out,
                "    {name} s; s.data = (char*)p + lo * sizeof({e}); s.len = hi - lo; return s;"
            );
            let _ = writeln!(self.out, "}}");
            let _ = writeln!(
                self.out,
                "static int64_t {name}_len(const {name} *v) {{ return v->len; }}"
            );
            let _ = writeln!(
                self.out,
                "static void {name}_check(const {name} *v, int64_t i) {{ if (i < 0 || i >= v->len) {{ fprintf(stderr, \"panic: slice index out of bounds\\n\"); exit(1); }} }}"
            );
            let _ = writeln!(
                self.out,
                "static void {name}_fill({name} s, {e} x) {{ for (int64_t i = 0; i < s.len; i++) (({e} *)s.data)[i] = x; }}"
            );
            let _ = writeln!(
                self.out,
                "static void {name}_swap({name} s, int64_t i, int64_t j) {{ {name}_check(&s, i); {name}_check(&s, j); {e} t = (({e} *)s.data)[i]; (({e} *)s.data)[i] = (({e} *)s.data)[j]; (({e} *)s.data)[j] = t; }}\n"
            );
        }
        // 函数体生成期间会触发泛型单态化，补上实例化出来的函数体。
        // 实例不属于任何源码模块，切分时统一进 `*inst` 单元（避免跟着上一个模块走）。
        for b in self.mono_bodies.drain(..) {
            if self.split {
                bodies.push_str("/*@u *inst*/\n");
            }
            bodies.push_str(&b);
        }
        // 泛型实例的 drop：即使没有调用点也要实例化，否则 glue 没有可调的函数
        for ty in self.struct_order.clone() {
            if !ty.contains("__") {
                continue;
            }
            let Some(base) = self.inst_base.get(&ty).cloned() else {
                continue;
            };
            if !self
                .generic_methods
                .contains_key(&(base, "drop".to_string()))
            {
                continue;
            }
            if self.methods.contains_key(&(ty.clone(), "drop".to_string())) {
                continue;
            }
            self.instantiate_generic_method(&ty, "drop", &[], Span::default());
            for b in self.mono_bodies.drain(..) {
                if self.split {
                    bodies.push_str("/*@u *inst*/\n");
                }
                bodies.push_str(&b);
            }
        }

        // C14：切分模式下去掉 `static`，这些函数要跨编译单元链接
        let vis = self.vis();
        for name in self.fn_order.clone() {
            if self.externs.contains_key(&name) {
                continue;
            }
            let sig = self.fns[&name].clone();
            let _ = writeln!(
                self.out,
                "{}{} lx_{}({});",
                vis,
                sig.ret.c(),
                name,
                fn_params(&sig)
            );
        }
        for decl in self.extern_decls.values() {
            self.out.push_str(decl);
            self.out.push('\n');
        }
        let mut method_keys: Vec<(String, String)> = self.methods.keys().cloned().collect();
        method_keys.sort();
        for (ty, m) in method_keys {
            let sig = &self.methods[&(ty.clone(), m.clone())];
            let _ = writeln!(
                self.out,
                "{}{} {}_{}({});",
                vis,
                sig.ret.c(),
                sig.sym,
                m,
                method_params(sig.self_ty.clone().as_str(), sig)
            );
        }
        self.out.push('\n');

        // drop glue（§8.3）：先给全部需要的类型发原型，再发定义，互相引用无需排序
        let glue_types: Vec<String> = self
            .struct_order
            .clone()
            .into_iter()
            .filter(|t| self.glue_needed(t))
            .collect();
        let enum_glue_types: Vec<String> = self
            .enum_order
            .clone()
            .into_iter()
            .filter(|t| self.enum_glue_needed(t))
            .collect();
        let vec_drops: Vec<CTy> = self
            .vec_order
            .clone()
            .into_iter()
            .filter(|e| self.needs_release(e))
            .collect();
        let map_drops: Vec<(CTy, CTy)> = self
            .map_order
            .clone()
            .into_iter()
            .filter(|(k, v)| self.needs_release(k) || self.needs_release(v))
            .collect();
        for t in &glue_types {
            let _ = writeln!(
                self.out,
                "static void lx_drop_{t}_skip({t} *p, lx_cleanup_report *r, uint64_t _skip);"
            );
            let _ = writeln!(
                self.out,
                "static void lx_drop_{t}({t} *p, lx_cleanup_report *r);"
            );
        }
        for t in &enum_glue_types {
            let _ = writeln!(
                self.out,
                "static void lx_drop_{t}_skip({t} *p, lx_cleanup_report *r, uint64_t _skip);"
            );
            let _ = writeln!(
                self.out,
                "static void lx_drop_{t}({t} *p, lx_cleanup_report *r);"
            );
        }
        for e in &vec_drops {
            let m = self.mangle(e);
            let _ = writeln!(
                self.out,
                "static void lx_drop_vec_{m}(lx_vec_{m} v, lx_cleanup_report *r);"
            );
        }
        for (k, v) in &map_drops {
            let n = format!("lx_map_{}_{}", self.mangle(k), self.mangle(v));
            let _ = writeln!(
                self.out,
                "static void lx_drop_{n}({n} m, lx_cleanup_report *r);"
            );
        }
        for e in &vec_drops {
            let g = self.vec_drop_helper(e);
            self.out.push_str(&g);
        }
        for (k, v) in &map_drops {
            let g = self.map_drop_helper(k, v);
            self.out.push_str(&g);
        }
        for t in &glue_types {
            let g = self.emit_drop_glue(t);
            self.out.push_str(&g);
        }
        for t in &enum_glue_types {
            let g = self.emit_enum_drop_glue(t);
            self.out.push_str(&g);
        }
        self.out.push('\n');

        for t in self.closure_types.clone() {
            self.out.push_str(&t);
        }
        // M7：poll 状态机函数——先于 lambdas 输出（任务体 lambda 会引用
        // suspending fn 的 poll 符号；poll 自身只引用 closure_types 的 typedef
        // 与运行时区的 lx_yieldnow_poll——以及 M6 trampoline，后者定义在
        // lambdas 段，因此在 poll 前先 emit lambdas 的前置声明）
        for (_, sig, _) in self.lambdas.clone() {
            // sig 不含 static（如 `int lx_x(...)`），链接性由 vis() 给出
            let _ = writeln!(self.out, "{}{sig};", self.vis());
        }
        if !self.lambdas.is_empty() {
            self.out.push('\n');
        }
        // M8：`with_timeout` / `race` 的站点级 poll 就是在生成下面的状态机体时
        // 创建的，而状态机体会引用它们，所以位置固定、内容最后回填。
        self.out.push_str("/*__LX_TIMER_POLLS__*/\n");
        let polls = std::mem::take(&mut self.poll_cache);
        // M7 修补：poll 之间会互相引用（`async fn main` 等 poll 内构造另一个
        // suspending fn 的 future 需要它的 poll 符号），HashMap 的发射顺序
        // 不保证被引用者在前，因此统一先发前置声明。
        for name in polls.keys() {
            let _ = writeln!(
                self.out,
                "static int lx_{name}_poll(void *_envv, void *_ret, void *_w);"
            );
        }
        if !polls.is_empty() {
            self.out.push('\n');
        }
        for (src, _) in polls.values() {
            self.out.push_str(src);
        }
        self.poll_cache = polls;
        // C14：闭包 / 任务体 / trampoline 的定义按所属模块落段。整段编译时就地
        // 输出（原型已在上面，位置不影响 C 语义）；`--split` 下原型在头文件里是
        // 非 `static` 的，定义再带 `static` 就撞成
        // `static declaration follows non-static declaration`，所以攒进
        // `split_unit_defs`，由 `generate_split` 追加进各自的 `.c`（§6.19.6）。
        for ((name, sig, body), unit) in self
            .lambdas
            .clone()
            .into_iter()
            .zip(self.lambda_units.clone())
        {
            let tail = if sig.starts_with("void ") {
                ""
            } else {
                "    lx_unreachable_end();\n"
            };
            let def = format!("{}{sig} {{\n{body}{tail}}}\n", self.vis());
            let _ = name;
            if self.split {
                let mut found = false;
                for (k, text) in self.split_unit_defs.iter_mut() {
                    if *k == unit {
                        text.push_str(&def);
                        found = true;
                        break;
                    }
                }
                if !found {
                    self.split_unit_defs.push((unit, def));
                }
            } else {
                self.out.push_str(&def);
            }
        }
        let (tuple_protos, tuple_defs) = self.tuple_to_string_fns();
        self.out.push_str(&tuple_protos);
        self.out.push_str(&bodies);
        self.out.push_str(&tuple_defs);

        if self.split {
            self.out.push_str("/*@u *entry*/\n");
        }
        if let Some(tests) = self.tests.clone() {
            self.out.push_str(&test_main(&tests));
        } else if self.fns.contains_key("main") {
            if self.suspending_fns.contains("main") {
                // `async fn main` 真挂起时只生成了 `lx_main_poll` 状态机，
                // 没有普通函数体（`gen_fn` 直接返回空串），但原型和入口调用
                // 都还指着 `lx_main`——链接期 `Undefined symbols: _lx_main`。
                // 这里补一个单任务驱动：env 由 `lx_gc_alloc` 零初始化并登记成根，
                // 然后一直 poll 到完成。`_w` 传 NULL 时句柄 await 退回同步阻塞
                // （`lx_task_await_poll` 的约定），所以不会空转。
                // 链接性跟原型一致：切分模式下 `lx_main` 是跨单元导出的（非 static）
                let vis = self.vis();
                self.out.push_str(&format!(
                    "{vis}void lx_main(void) {{\n    lx_fe_main *e = (lx_fe_main *)lx_gc_alloc(sizeof(lx_fe_main));\n    lx_gc_keep((void *)e);\n    while (lx_main_poll((void *)e, (void *)0, (void *)0)) {{ }}\n}}\n"
                ));
            }
            self.out.push_str(
                "int main(int argc, char **argv) {\n    lx_args_capture(argc, argv);\n    lx_main();\n    lx_cleanup_exit_hook();\n    lx_cleanup_spill_free();\n    lx_gc_report();\n    lx_gc_free_all();\n    return 0;\n}\n",
            );
        } else {
            self.out.push_str("int main(void) { return 0; }\n");
        }

        // 类型实例化完成后才能兜底：仍有托管指针被塞进 GC 扫不到的缓冲区时
        // 停用回收。C11.2 之后三类表都托管了，这条路径实际不会再触发。
        // M8：回填站点级组合子 poll
        let tp = std::mem::take(&mut self.timer_polls).join("");
        self.out = self.out.replace("/*__LX_TIMER_POLLS__*/", &tp);
        let th = parse_gc_threshold(std::env::var("LX_GC_THRESHOLD").ok().as_deref());
        self.out = self.out.replace("__LX_GC_THRESHOLD__", &th.to_string());
        let flag = if self.gc_blocked() { "0" } else { "1" };
        self.out = self.out.replace("__LX_GC_ON__", flag);
        let reuse = match std::env::var("LX_GC_REUSE").ok().as_deref() {
            Some("0") => "0",
            _ => "1",
        };
        self.out = self.out.replace("__LX_GC_REUSE__", reuse);
    }

    /// struct / 元组 typedef 的依赖顺序：被引用的类型先定义
    /// 枚举的 C typedef：无载荷变体只带 tag；带载荷的按 union 布局
    fn emit_enum_tag(&mut self, name: &str) {
        let Some(def) = self.enums.get(name).cloned() else {
            return;
        };
        if def
            .variants
            .iter()
            .all(|v| v.tuple.is_empty() && v.named.is_empty())
        {
            let _ = writeln!(
                self.out,
                "typedef struct {} {{ int32_t tag; }} {};\n",
                name, name
            );
            return;
        }
        let _ = writeln!(self.out, "typedef struct {} {{", name);
        let _ = writeln!(self.out, "    int32_t tag;");
        let _ = writeln!(self.out, "    union {{");
        for v in &def.variants {
            let fields: Vec<(String, CTy)> = if !v.named.is_empty() {
                v.named.clone()
            } else {
                v.tuple
                    .iter()
                    .enumerate()
                    .map(|(i, t)| (format!("f{i}"), t.clone()))
                    .collect()
            };
            if fields.is_empty() {
                continue;
            }
            let body = fields
                .iter()
                .map(|(f, t)| format!("{};", payload_field_decl(t, f)))
                .collect::<Vec<_>>()
                .join(" ");
            let _ = writeln!(self.out, "        struct {{ {} }} {};", body, v.name);
        }
        let _ = writeln!(self.out, "    }} u;");
        let _ = writeln!(self.out, "}} {};\n", name);
    }

    fn typedef_order(&self) -> Vec<TdItem> {
        let mut order = Vec::new();
        let mut done: HashSet<String> = HashSet::new();
        for name in self.struct_order.clone() {
            self.td_visit(TdItem::Struct(name), &mut order, &mut done);
        }
        for items in self.tuple_order.clone() {
            self.td_visit(TdItem::Tuple(items), &mut order, &mut done);
        }
        for name in self.enum_order.clone() {
            self.td_visit(TdItem::Enum(name), &mut order, &mut done);
        }
        order
    }

    fn td_visit(&self, item: TdItem, order: &mut Vec<TdItem>, done: &mut HashSet<String>) {
        let key = match &item {
            TdItem::Struct(n) => n.clone(),
            TdItem::Tuple(items) => tuple_name(items),
            TdItem::Enum(n) => format!("enum {n}"),
        };
        if !done.insert(key) {
            return;
        }
        let deps: Vec<TdItem> = match &item {
            TdItem::Struct(n) => self
                .structs
                .get(n)
                .map(|fields| {
                    let mut out = Vec::new();
                    for (_, t) in fields {
                        self.td_deps(t, &mut out);
                    }
                    out
                })
                .unwrap_or_default(),
            TdItem::Tuple(items) => {
                let mut out = Vec::new();
                for t in items {
                    self.td_deps(t, &mut out);
                }
                out
            }
            TdItem::Enum(n) => self
                .enums
                .get(n)
                .map(|d| {
                    let mut out = Vec::new();
                    for v in &d.variants {
                        for t in &v.tuple {
                            self.td_deps(t, &mut out);
                        }
                        for (_, t) in &v.named {
                            self.td_deps(t, &mut out);
                        }
                    }
                    out
                })
                .unwrap_or_default(),
        };
        for d in deps {
            self.td_visit(d, order, done);
        }
        order.push(item);
    }

    fn td_deps(&self, t: &CTy, out: &mut Vec<TdItem>) {
        match t {
            CTy::Named(n) => {
                if self.structs.contains_key(n) {
                    out.push(TdItem::Struct(n.clone()));
                } else if self.enums.contains_key(n) {
                    out.push(TdItem::Enum(n.clone()));
                }
            }
            CTy::Tuple(items) => out.push(TdItem::Tuple(items.clone())),
            CTy::Array(elem, _) => self.td_deps(elem, out),
            _ => {}
        }
    }

    fn gen_fn(&mut self, f: &FnDecl) -> String {
        // M7：suspending async fn 按 poll 状态机形态编译——poll 函数体保留在
        // poll_cache，统一在 lambdas 段之后输出（bodies 里的调用点可能在其前）
        if f.is_async && self.suspending_fns.contains(&f.name) {
            return String::new();
        }
        let sig = self.fns[&f.name].clone();
        self.gen_fn_named(&f.name, f, &sig)
    }

    /// 用给定的 C 函数名生成函数体（泛型单态化会传入 `f__i32` 之类的名字）
    fn gen_fn_named(&mut self, cname: &str, f: &FnDecl, sig: &FnSig) -> String {
        // `extern fn` 没有函数体（FFI 稿 v1.2）：这里只生成定义，声明另有通路，
        // 无体直接产出空串，避免把 None 当块去生成。
        let Some(body) = &f.body else {
            return String::new();
        };
        // 泛型单态化会在生成调用者函数体途中递归进来，必须还原上下文
        let saved_env = std::mem::take(&mut self.env);
        let saved_ret = self.ret.clone();
        let saved_fn_ret = self.fn_ret.clone();
        let saved_depth = self.depth;
        let saved_defers = std::mem::take(&mut self.defers);
        let saved_cleanups = std::mem::take(&mut self.cleanups);
        let saved_loops = std::mem::take(&mut self.loop_defers);
        let saved_loop_cleanups = std::mem::take(&mut self.loop_cleanups);
        let saved_breaks = std::mem::take(&mut self.break_lvals);
        let saved_tg = std::mem::take(&mut self.task_groups);
        let saved_fg = std::mem::take(&mut self.flat_groups);
        let saved_captured = std::mem::take(&mut self.captured_now);
        let saved_var_expr = std::mem::take(&mut self.var_expr);
        let saved_var_cell = std::mem::take(&mut self.var_cell);
        let saved_unwind = self.unwind_depth;
        let saved_fr = std::mem::take(&mut self.fr_stack);
        let saved_loop_unwind = std::mem::take(&mut self.loop_unwind);
        let saved_sm = self.sm.take();
        let saved_sm_flags = std::mem::take(&mut self.sm_flags);
        let saved_block_flags = std::mem::take(&mut self.block_flags);
        let saved_site = self.site_span.replace(f.span.start);
        self.env.clear();
        self.ret = sig.ret.clone();
        self.fn_ret = sig.ret.clone();
        self.depth = 1;
        self.unwind_depth = 0;
        // ③ §5.1：进函数体先预扫描（defer 按值读 / 取地址两个集合），生成期间只查表。
        // 递归进来的单态化与闭包会覆盖这几项，退出时还原。
        let saved_byval = std::mem::take(&mut self.unwind_byval);
        let saved_addr = std::mem::take(&mut self.unwind_addr);
        let saved_vol = self.unwind_vol.replace(HashSet::new());
        let saved_seen = std::mem::take(&mut self.seen_byval);
        let saved_in_defer = std::mem::replace(&mut self.in_defer_body, false);
        self.prescan_unwind(body);
        let mut s = String::new();
        let _ = writeln!(
            s,
            "{}{} lx_{}({}) {{",
            self.vis(),
            sig.ret.c(),
            cname,
            fn_params(sig)
        );
        s.push_str("    lx_cleanup_report _lx_rep = {0};\n");
        self.captured_now = self.captured_in_block(&f.params, body);
        self.cleanups.push(Vec::new());
        // ③ §9 阶段 5 收口：形参声明段推迟到函数级帧装配时发射——单帧启用
        // （有块需帧）走值槽（`lx_slot_enter(&_lx_fn, …)`，指针形态退回普通
        // `T *`，GC 根按值槽口径），无帧退回带 `volatile` 的栈槽（`decl_q`）。
        // 形参信息先收集，发射形态由 `fn_frame_finish` 装配时按 cases 决定。
        let mut param_info: Vec<(String, CTy, String)> = Vec::new();
        for (i, p) in f.params.iter().enumerate() {
            let Some(name) = &p.name else { continue };
            let t = sig.params[i].clone();
            self.env.insert(name.clone(), t.clone());
            if self.captured_now.contains(name) {
                self.cell_id += 1;
                let cell = format!("_cell_{}_{}", name, self.cell_id);
                self.var_expr.insert(name.clone(), format!("(*{cell})"));
                self.var_cell.insert(name.clone(), cell.clone());
                self.alloc_cell(&mut s, &t, name, &cell, &format!("a{i}"));
            } else {
                param_info.push((name.clone(), t.clone(), format!("a{i}")));
            }
            // §17.7：被闭包捕获的形参已经装进 GC 单元（`*_cell`），
            // 同 `let` 的捕获分支一样不登记析构：存储归 GC，确定性清理用 `defer`（W0111）。
            // 这里不能再指向 `v_{name}`：该局部变量在捕获分支里根本不存在。
            if !self.captured_now.contains(name) {
                // §4.2：形参先于函数体局部量初始化，因此最后释放
                let _ = self.register_drop_local(name, &format!("v_{name}"), &t);
            }
        }
        // ③ §9 阶段 5：函数体走「函数级单帧」——所有块级降落垫并成函数入口一个
        let ff = self.fn_frame_begin();
        // 形参值槽映射先预设（块体生成期的 `check_defer_reads` 断言要查它）；
        // 块体生成完按 cases 是否非空回退——无单帧时退回栈槽名
        self.preset_param_slots(&param_info);
        let mut fbody = String::new();
        fbody.push_str(&self.gen_block(body));
        let one_frame = !self.fn_frame.cases.is_empty();
        if !one_frame {
            self.reset_param_slots(&param_info);
        }
        let param_decls = self.emit_param_decls(&param_info, one_frame);
        s.push_str(&self.fn_frame_finish(ff, fbody, param_decls));
        if let Some(scope) = self.cleanups.pop() {
            self.emit_drops_rooted(&[scope.as_slice()], &mut s, "    ");
        }
        // §9.4：函数骨架作用域（形参）的清理也要进边界报告
        s.push_str("    lx_cleanup_flush(&_lx_rep);\n");
        if cname == "main" {
            // §9.4/§9.5：main 的报告在全部清理完成后并入堆收集，供进程退出钩子渲染
            s.push_str("    lx_cleanup_spill(&_lx_rep);\n");
        }
        if sig.ret != CTy::Unit {
            s.push_str("    lx_unreachable_end();\n");
        }
        s.push_str("}\n\n");
        self.unwind_byval = saved_byval;
        self.unwind_addr = saved_addr;
        self.unwind_vol = RefCell::new(saved_vol);
        self.seen_byval = saved_seen;
        self.in_defer_body = saved_in_defer;
        self.env = saved_env;
        self.ret = saved_ret;
        self.fn_ret = saved_fn_ret;
        self.depth = saved_depth;
        self.defers = saved_defers;
        self.cleanups = saved_cleanups;
        self.loop_defers = saved_loops;
        self.loop_cleanups = saved_loop_cleanups;
        self.break_lvals = saved_breaks;
        self.task_groups = saved_tg;
        self.flat_groups = saved_fg;
        self.captured_now = saved_captured;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        self.unwind_depth = saved_unwind;
        self.fr_stack = saved_fr;
        self.loop_unwind = saved_loop_unwind;
        self.sm = saved_sm;
        self.sm_flags = saved_sm_flags;
        self.block_flags = saved_block_flags;
        self.site_span.set(saved_site);
        s
    }

    // ---- M7（§16.3 真挂起）：poll 状态机 --------------------------------

    /// 传染计算：async fn 的 await 边 + `yield_now` 挂起源 → 不动点。
    /// 在 bodies 生成前调用（poll 形态的调用点要查 poll_cache）。
    fn compute_suspending(&mut self, prog: &Program) {
        let mut edges: HashMap<String, Vec<String>> = HashMap::new();
        for item in &prog.items {
            if let Item::Fn(f) = item {
                if f.is_async && self.fns.contains_key(&f.name) {
                    let mut callees = Vec::new();
                    if let Some(body) = &f.body {
                        collect_suspend_block(body, &mut callees);
                        collect_handle_await_stmts(&body.stmts, &mut callees);
                    }
                    edges.insert(f.name.clone(), callees);
                }
            }
        }
        let mut susp: std::collections::HashSet<String> = std::collections::HashSet::new();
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
        self.suspending_fns = susp;
        // 预生成全部 poll 形态：调用点构造 env 时要查 p 槽数与 typedef
        //（前向引用：调用点可能先于被调 fn 生成）
        let names: Vec<String> = prog
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Fn(f) if f.is_async && self.suspending_fns.contains(&f.name) => {
                    Some(f.name.clone())
                }
                _ => None,
            })
            .collect();
        for name in names {
            let f = prog
                .items
                .iter()
                .find_map(|item| match item {
                    Item::Fn(x) if x.name == name => Some(x.clone()),
                    _ => None,
                })
                .expect("suspending fn 在 items 里");
            let src = self.gen_async_poll(&f);
            let p_slots = self.poll_slots[&name];
            self.poll_cache.insert(name, (src, p_slots));
        }
    }

    /// await 的内层是否真挂起（`yield_now` 内建或 suspending async fn 调用）
    fn is_suspending_base(&mut self, base: &Expr) -> bool {
        // M10：句柄上的 await 也是挂起源（只有顶层语句位置会切边界；嵌套
        // 位置走表达式臂的同步等待，见 ExprKind::Await 的 codegen）
        if matches!(self.peek_ty(base), Some(CTy::TaskHandle(_))) {
            return true;
        }
        if let ExprKind::Call { callee, .. } = &base.kind {
            if let ExprKind::Path(p) = &callee.kind {
                if p.len() == 1 {
                    return is_suspend_origin(&p[0]) || self.suspending_fns.contains(&p[0]);
                }
            }
        }
        false
    }

    /// await 内层 callee 名（None = fn 值调用等拿不到名字的形态）
    fn await_callee_name(base: &Expr) -> Option<String> {
        if let ExprKind::Call { callee, .. } = &base.kind {
            if let ExprKind::Path(p) = &callee.kind {
                if p.len() == 1 {
                    return Some(p[0].clone());
                }
            }
        }
        None
    }

    /// suspending async fn 的 poll 状态机形态：env = 参数 + `_state` + `_pK`
    /// 内层引用槽 + 提升局部量；语句级挂起点切成 `switch(e->_state)` 的
    /// case（fallthrough 顺序执行）。普通 C 函数 `lx_{name}` 不再生成。
    fn gen_async_poll(&mut self, f: &FnDecl) -> String {
        // `extern fn` 没有函数体（FFI 稿 v1.2）：poll 桩需要体，无体直接返回空。
        // 变量名避开下面 `let mut body = String::new()`。
        let Some(fbody) = &f.body else {
            return String::new();
        };
        let sig = self.fns[&f.name].clone();
        let ret = sig.ret.clone();
        let env_name = format!("lx_fe_{}", f.name);
        let poll_name = format!("lx_{}_poll", f.name);
        let saved_env = std::mem::take(&mut self.env);
        let saved_ret = self.ret.clone();
        let saved_fn_ret = self.fn_ret.clone();
        let saved_depth = self.depth;
        let saved_defers = std::mem::take(&mut self.defers);
        let saved_cleanups = std::mem::take(&mut self.cleanups);
        let saved_loops = std::mem::take(&mut self.loop_defers);
        let saved_loop_cleanups = std::mem::take(&mut self.loop_cleanups);
        let saved_breaks = std::mem::take(&mut self.break_lvals);
        let saved_tg = std::mem::take(&mut self.task_groups);
        let saved_fg = std::mem::take(&mut self.flat_groups);
        let saved_captured = std::mem::take(&mut self.captured_now);
        let saved_var_expr = std::mem::take(&mut self.var_expr);
        let saved_var_cell = std::mem::take(&mut self.var_cell);
        let saved_sm = self.sm.take();
        let saved_unwind = self.unwind_depth;
        let saved_fr = std::mem::take(&mut self.fr_stack);
        let saved_loop_unwind = std::mem::take(&mut self.loop_unwind);
        let saved_sm_flags = std::mem::take(&mut self.sm_flags);
        let saved_block_flags = std::mem::take(&mut self.block_flags);
        let saved_site = self.site_span.replace(f.span.start);
        self.env.clear();
        self.ret = ret.clone();
        self.fn_ret = ret.clone();
        self.depth = 1;
        self.unwind_depth = 1;
        self.captured_now = HashSet::new();
        self.cleanups.push(Vec::new());
        // ③ §5.1：状态机路径同样要预扫描。`gen_sm_block` 里的 defer 语句在发射时
        // 会拿 `unwind_byval` 对账（`check_defer_reads`），缺了这一步整段对账是对着
        // 一组陈旧集合做的：debug 二进制断言 panic，release 二进制静默漏标记。
        // 体里的局部量已提升进 env（`e->v_*` 字段，堆对象，不受 C11 7.13.2.1 管），
        // 这里只求集合准确，不加限定符。
        let saved_byval = std::mem::take(&mut self.unwind_byval);
        let saved_addr = std::mem::take(&mut self.unwind_addr);
        let saved_vol = self.unwind_vol.replace(HashSet::new());
        let saved_seen = std::mem::take(&mut self.seen_byval);
        let saved_in_defer = std::mem::replace(&mut self.in_defer_body, false);
        self.prescan_unwind(fbody);
        let mut sm = SmCtx {
            env_name: env_name.clone(),
            fields: Vec::new(),
            p_slots: 0,
        };
        // 参数打包进 env：f0..fn
        for (i, t) in sig.params.iter().enumerate() {
            sm.fields.push((format!("f{i}"), t.clone()));
            if let Some(name) = &f.params[i].name {
                self.env.insert(name.clone(), t.clone());
                self.var_expr.insert(name.clone(), format!("(e->f{i})"));
            }
        }
        sm.fields.push(("_state".into(), CTy::I32));
        self.sm = Some(sm);
        // 语句级切分生成 switch 内容（纯 case 段）。GC 作用域由本函数统一
        // 配对：push 在 switch 之前（每次 poll 调用，含挂起恢复重入，都执行）；
        // 注册 GC_POP defer 使体内 return 出口自动还原本层作用域；Pending
        // 出口在 gen_sm_boundary 内 pop；Ready 出口走 switch 后统一尾部。
        self.defers.push(vec![DeferItem {
            site: 0,
            text: GC_POP.to_string(),
            is_error: false,
        }]);
        let mut body = String::new();
        self.gen_sm_block(fbody, ret.clone(), &f.name, &mut body);
        // gen_sm_block 只管语句与 case 切换，最后一个 case 由调用方关闭
        body.push_str(
            "    }
",
        );
        let sm = self.sm.take().expect("sm 上下文在 gen_sm_block 后仍在");
        self.poll_slots.insert(f.name.clone(), sm.p_slots);
        // §5.1：poll 函数名 -> 它自己那批「已初始化」标志字段，构造端要清槽
        self.poll_flags
            .insert(f.name.clone(), std::mem::take(&mut self.sm_flags));
        // Ready 尾在 gen_sm_block 里已写（含 return 0）——这里组装完整函数
        let mut td = String::new();
        let _ = writeln!(td, "typedef struct {} {{", env_name);
        for (fname, t) in &sm.fields {
            // `()` 字段也只能是 1 字节占位（`void` 字段是 incomplete type）
            let _ = writeln!(td, "    {} {};", t.c_slot(), fname);
        }
        let _ = writeln!(td, "}} {env_name};\n");
        self.closure_types.push(td);
        let mut s = String::new();
        let _ = writeln!(
            s,
            "static int {poll_name}(void *_envv, void *_ret, void *_w) {{"
        );
        let _ = writeln!(s, "    {env_name} *e = ({env_name} *)_envv;");
        s.push_str("    lx_cleanup_report _lx_rep = {0};\n");
        // 错误路径设计稿 §5.2：状态机顶层的 `errdefer` 只在 panic 展开时跑
        let sm_has_err = self
            .defers
            .last()
            .is_some_and(|sc| sc.iter().any(|d| d.is_error));
        if sm_has_err {
            s.push_str("    volatile unsigned char _lx_esm = 0;\n");
        }
        // 每次 poll 调用（含挂起恢复重入）配对 push；Pending 出口在边界内
        // pop，Ready 出口由下方统一尾部 pop
        s.push_str("    lx_gc_scope_push();\n");
        // ② §5.1 状态机降落垫：整台 switch 一个帧。挂起后再 Panic 也会
        // 回到「当前那个 case 的清理序列」（每个 case 自成块，各自块级清理
        // 已在 case 内发射），这里只负责函数级收尾与 rethrow。
        s.push_str("    lx_unwind_frame _lx_usm;\n");
        s.push_str("    _lx_usm.prev = lx_unwind_top;\n");
        s.push_str("    lx_unwind_top = &_lx_usm;\n");
        s.push_str("    if (lx_setjmp(_lx_usm.jb) == 0) {\n");
        s.push_str("    switch (e->_state) {\n");
        s.push_str(&body);
        s.push_str("    }\n");
        s.push_str("    } else {\n");
        s.push_str("        lx_panic_note(&_lx_rep);\n");
        if sm_has_err {
            s.push_str("        _lx_esm = 1;\n");
        }
        s.push_str("    }\n");
        s.push_str("    lx_unwind_top = _lx_usm.prev;\n");
        // Ready 出口统一尾部：defer（GC_POP）+ 局部量析构（env 字段槽）
        self.finish_defer_scope(
            &mut s,
            None,
            if sm_has_err { Some("_lx_esm") } else { None },
        );
        s.push_str("    return 0;\n");
        s.push_str("}\n\n");
        self.env = saved_env;
        self.ret = saved_ret;
        self.fn_ret = saved_fn_ret;
        self.depth = saved_depth;
        self.defers = saved_defers;
        self.cleanups = saved_cleanups;
        self.loop_defers = saved_loops;
        self.loop_cleanups = saved_loop_cleanups;
        self.break_lvals = saved_breaks;
        self.task_groups = saved_tg;
        self.flat_groups = saved_fg;
        self.captured_now = saved_captured;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        self.sm = saved_sm;
        self.unwind_depth = saved_unwind;
        self.fr_stack = saved_fr;
        self.loop_unwind = saved_loop_unwind;
        self.sm_flags = saved_sm_flags;
        self.block_flags = saved_block_flags;
        self.unwind_byval = saved_byval;
        self.unwind_addr = saved_addr;
        self.unwind_vol = RefCell::new(saved_vol);
        self.seen_byval = saved_seen;
        self.in_defer_body = saved_in_defer;
        self.site_span.set(saved_site);
        s
    }

    /// 状态机体语句切分：`case 0` 是序言（首个挂起边界之前的普通语句；
    /// 无边界时为全部语句），第 k 个挂起边界落在 `case k+1`——Pending 存
    /// `state = k+1`，恢复重入直接跳进对应 case，序言与已执行的语句不再
    /// 重跑；case 块之间顺序 fallthrough。
    /// Ready 尾（写返回值）在最后一个 case 内发射，落出 switch 由统一
    /// 尾部（defer + drops + pop + return 0）收尾。
    fn gen_sm_block(&mut self, b: &Block, ret: CTy, fname: &str, s: &mut String) {
        let _ = writeln!(s, "    case 0: {{");
        self.gen_sm_stmts(&b.stmts, ret, fname, s);
    }

    /// 语句序列的状态机发射（不带 `case 0` 开关）：展平后的 `task_group`
    /// 组体与函数体/任务体顶层语句走同一套生成，挂起点照样切 `case`。
    fn gen_sm_stmts(&mut self, stmts: &[Stmt], ret: CTy, fname: &str, s: &mut String) {
        let n = stmts.len();
        for (i, st) in stmts.iter().enumerate() {
            // 块尾值：最后一条未带分号的表达式语句（Block 只含 stmts）
            let is_tail_expr = i + 1 == n
                && matches!(&st.kind, StmtKind::Expr { semi: false, .. })
                && ret != CTy::Unit;
            match &st.kind {
                // §16.3 + §16.6：语句位置的 `task_group { .. }` 不整体当嵌套块
                // 切边界，而是把组体语句展平进本状态机的 case 序列（sema 同判据）
                StmtKind::Expr { expr, .. } if matches!(expr.kind, ExprKind::TaskGroup { .. }) => {
                    if let ExprKind::TaskGroup { body } = &expr.kind {
                        let body_ret = if is_tail_expr { ret.clone() } else { CTy::Unit };
                        self.gen_sm_flat_group(body, body_ret, fname, s);
                    }
                }
                StmtKind::Let { pat, init, .. } => {
                    if let (Pat::Binding(name), ExprKind::Await { base }) = (pat, &init.kind)
                        && self.is_suspending_base(base)
                    {
                        self.open_boundary_case(s);
                        self.gen_sm_boundary(base, Some(name), s, false);
                        continue;
                    }
                    s.push_str(&self.gen_stmt(st));
                }
                StmtKind::Expr { expr, semi } => {
                    if let ExprKind::Await { base } = &expr.kind
                        && self.is_suspending_base(base)
                    {
                        let wants_tail = is_tail_expr && !*semi;
                        self.open_boundary_case(s);
                        self.gen_sm_boundary(base, None, s, wants_tail);
                        continue;
                    }
                    if is_tail_expr {
                        // 普通尾值：求值写 _ret，随后落出 switch 由统一尾部收尾
                        //（复合表达式不是左值，先落临时再 memcpy）
                        let (x, t) = self.expr_expect(expr, Some(ret.clone()));
                        let x = coerce(&t, &ret, x);
                        let _ = writeln!(s, "    {{ {} _rv = ({x});", ret.c());
                        let _ = writeln!(
                            s,
                            "    if (_ret) {{ memcpy(_ret, &_rv, sizeof({})); }} }}",
                            ret.c()
                        );
                        continue;
                    }
                    s.push_str(&self.gen_stmt(st));
                }
                _ => s.push_str(&self.gen_stmt(st)),
            }
        }
        let _ = fname;
    }

    /// 组内挂起点的 TLS 交接代码（Pending 出口用，每层一句，内层→外层）。
    /// 挂起中的任务不在任何线程上，worker 不能带着别人的组上下文去跑别的
    /// 任务；恢复时由 `open_boundary_case` 生成的 resume 接回来。
    fn flat_suspend_code(&self) -> String {
        let mut out = String::new();
        for g in self.flat_groups.iter().rev() {
            let _ = write!(out, "lx_task_group_suspend({g}); ");
        }
        out
    }

    /// §16.6 + §16.3（M11）：语句位置的 `task_group { .. }` 展平进外层状态机。
    /// 组上下文（new/enter、drain 计数、defer 栈项、子句柄登记）只初始化一次；
    /// 组体语句直接落进当前 `switch` 的 case 序列，所以组内顶层 `.await` 也能
    /// 切边界，挂起期间组内其它任务照常推进。语义与嵌套写法逐条对应：
    /// 正常退出 = defer（LIFO）+ 局部量析构 + drain；提前退出（return / `?` /
    /// panic）= defer 栈上的 abort 项先取消再 drain。
    fn gen_sm_flat_group(&mut self, body: &Block, ret: CTy, fname: &str, s: &mut String) {
        let seq = self.flat_group_seq;
        self.flat_group_seq += 1;
        let gexpr = format!("e->_g{seq}");
        if let Some(sm) = self.sm.as_mut() {
            sm.fields
                .push((format!("_g{seq}"), CTy::Named("lx_task_group *".into())));
        }
        let site = self.site_label(self.site_span.get(), "", "", "task-group");
        let _ = writeln!(s, "    {gexpr} = lx_task_group_new();");
        let _ = writeln!(s, "    lx_task_group_enter({gexpr});");
        // 提前离开路径：先取消其余子任务再 drain。正常路径由下面的 end 收尾，
        // 这一项只跟着 defer 栈走（与嵌套写法的 `({ ... })` 臂同形）。
        self.defers.push(vec![DeferItem {
            site,
            text: format!("lx_task_group_abort({gexpr});"),
            is_error: false,
        }]);
        self.defers.push(Vec::new());
        self.cleanups.push(Vec::new());
        self.task_groups.push(gexpr.clone());
        self.flat_groups.push(gexpr.clone());
        let saved_env = self.env.clone();
        let saved_var_expr = self.var_expr.clone();
        let saved_var_cell = self.var_cell.clone();
        self.gen_sm_stmts(&body.stmts, ret, fname, s);
        self.env = saved_env;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        self.flat_groups.pop();
        self.task_groups.pop();
        // 组体作用域收尾：defer（LIFO）+ 局部量析构，然后正常 drain
        self.finish_defer_scope(s, None, None);
        let end = Self::guard_call("_lx_rep", site, &format!("lx_task_group_end({gexpr});"));
        let _ = writeln!(s, "    {end}");
        let _ = self.defers.pop();
    }

    /// 关上一个 case 块，为下一个挂起边界开 `case {k+1}: {`
    ///（k = 该边界即将占用的槽号；Pending 存 k+1，恢复跳回本 case）
    fn open_boundary_case(&mut self, s: &mut String) {
        let k = self
            .sm
            .as_ref()
            .expect("挂起边界只在状态机体里生成")
            .p_slots;
        let _ = writeln!(s, "    }}");
        let _ = writeln!(s, "    case {}: {{", k + 1);
        // 组内挂起点恢复：外层→内层依次把 TLS 组上下文接回来（fallthrough
        // 路径重复设置同一指针，无副作用）
        for g in self.flat_groups.clone() {
            let _ = writeln!(s, "    lx_task_group_resume({g});");
        }
    }

    /// M10（§16.3）：句柄 `.await` 的语句级挂起边界。与匿名 Future 边界的
    /// 差别：句柄自己就是结果槽（`lx_task_ret`），没有内层 poll 结构，
    /// poll 一次只看 `done`。`_pK` 槽只存句柄指针（纯 C 内存；挂起期间由
    /// 调用方作用域的 release 路径保证不被释放——release 会先等 done）。
    fn gen_sm_boundary_handle(
        &mut self,
        base: &Expr,
        inner: &CTy,
        bind: Option<&str>,
        s: &mut String,
        wants_tail: bool,
    ) {
        let sus = self.flat_suspend_code();
        let sm = self.sm.as_mut().expect("挂起边界只在状态机体里生成");
        let k = sm.p_slots;
        sm.p_slots += 1;
        sm.fields
            .push((format!("_p{k}"), CTy::TaskHandle(Box::new(CTy::Unit))));
        let (hcode, _) = self.expr(base);
        let ret_is_unit = *inner == CTy::Unit;
        let retc = inner.c();
        let _ = writeln!(
            s,
            "    if (!e->_p{k}) {{ e->_p{k} = (lx_task_handle *)({hcode}); }}"
        );
        let _ = writeln!(
            s,
            "    if (lx_task_await_poll(e->_p{k}, _w)) {{ e->_state = {}; {sus}lx_unwind_top = _lx_usm.prev; lx_gc_scope_pop(); return 1; }}",
            k + 1
        );
        if let Some(name) = bind {
            if ret_is_unit {
                let _ = writeln!(s, "    (void)lx_task_await_done(e->_p{k});");
            } else {
                let slot = self.declare_slot(name, inner);
                let _ = writeln!(s, "    {slot} = *({retc} *)lx_task_await_done(e->_p{k});");
            }
        } else if wants_tail && !ret_is_unit {
            let _ = writeln!(
                s,
                "    {{ {retc} *_hv = ({retc} *)lx_task_await_done(e->_p{k}); if (_ret) {{ memcpy(_ret, _hv, sizeof({retc})); }} }}"
            );
        } else {
            let _ = writeln!(s, "    (void)lx_task_await_done(e->_p{k});");
        }
        let _ = writeln!(s, "    e->_p{k} = (lx_task_handle *)0;");
    }

    /// 语句级挂起边界（一个 case 的内容，case 括号由 open_boundary_case
    /// 打开、gen_sm_block 统一关闭）：
    /// `if (!e->_pK) { 构造内层 future; }` → poll → Pending 存 state=k+1
    /// 返回 1（出口前还原本次 poll 调用的 GC 作用域）；Ready 取值绑定后
    /// 清槽，fallthrough 到下一 case（尾部 await 的 Ready 值写 _ret 后
    /// 同样落出 switch，由统一尾部的 drops + return 0 收尾）。
    fn gen_sm_boundary(
        &mut self,
        base: &Expr,
        bind: Option<&str>,
        s: &mut String,
        wants_tail: bool,
    ) {
        // M10：句柄 await 的边界形态与匿名 Future 不同（没有内层 poll
        // 结构，句柄自己就是结果槽），单独发射
        if let Some(CTy::TaskHandle(inner)) = self.peek_ty(base) {
            let inner = (*inner).clone();
            self.gen_sm_boundary_handle(base, &inner, bind, s, wants_tail);
            return;
        }
        let sus = self.flat_suspend_code();
        let sm = self.sm.as_mut().expect("挂起边界只在状态机体里生成");
        let k = sm.p_slots;
        sm.p_slots += 1;
        sm.fields
            .push((format!("_p{k}"), CTy::Future(Box::new(CTy::Unit))));
        // 内层结果类型（peek：async fn 调用 → CTy::Future(inner)）与构造代码
        let inner_ret = match self.peek_ty(base) {
            Some(CTy::Future(inner)) => (*inner).clone(),
            _ => CTy::Unit,
        };
        let (construct, _) = self.gen_async_future_expr(base);
        let ret_is_unit = inner_ret == CTy::Unit;
        let _ = writeln!(
            s,
            "    if (!e->_p{k}) {{ e->_p{k} = (lx_future *)({construct}); }}"
        );
        if ret_is_unit {
            let _ = writeln!(
                s,
                "    if (e->_p{k}->fn(e->_p{k}->env, (void *)0, _w)) {{ e->_state = {}; {sus}lx_unwind_top = _lx_usm.prev; lx_gc_scope_pop(); return 1; }}",
                k + 1
            );
        } else {
            let _ = writeln!(
                s,
                "    if (e->_p{k}->fn(e->_p{k}->env, (char *)e->_p{k} + sizeof(lx_future), _w)) {{ e->_state = {}; {sus}lx_unwind_top = _lx_usm.prev; lx_gc_scope_pop(); return 1; }}",
                k + 1
            );
        }
        if wants_tail && !ret_is_unit {
            let _ = writeln!(
                s,
                "    if (_ret) {{ memcpy(_ret, (char *)e->_p{k} + sizeof(lx_future), sizeof({})); }}",
                inner_ret.c()
            );
        }
        if let Some(name) = bind
            && !ret_is_unit
        {
            let slot = self.declare_slot(name, &inner_ret);
            let _ = writeln!(
                s,
                "    {slot} = *({} *)(void *)((char *)e->_p{k} + sizeof(lx_future));",
                inner_ret.c()
            );
        }
        let _ = writeln!(s, "    e->_p{k} = (lx_future *)0;");
    }

    /// M8（§16.7）：`sleep(d)` 的 future 构造——GC env 同时是状态（deadline +
    /// 计时器令牌 + 阶段）。首次 poll 注册计时器并返回 Pending，
    /// 到点后 waker 把任务重新入队，再来一次 poll 即 Ready。
    fn sleep_future_expr(&mut self, args: &[Expr], span: Span) -> (String, Option<CTy>) {
        if args.len() != 1 {
            self.err("LX0210", "`sleep` 需要 1 个时长实参（毫秒）", span);
            for a in args {
                let _ = self.expr(a);
            }
            return ("0".into(), None);
        }
        let (x, _) = self.expr(&args[0]);
        let code = format!(
            "__extension__ ({{\n    int64_t _d = lx_deadline_in((int64_t)({x}));\n    lx_sleep_env *_se = (lx_sleep_env *)lx_gc_alloc(sizeof(lx_sleep_env));\n    lx_gc_keep((void *)_se);\n    _se->deadline = _d; _se->tok = 0; _se->st = 0;\n    lx_future *_f = (lx_future *)lx_gc_alloc(sizeof(lx_future));\n    lx_gc_keep((void *)_f);\n    _f->fn = &lx_sleep_poll;\n    _f->env = (void *)_se;\n    _f->cancelled = 0;\n    _f->cancel = &lx_sleep_cancel;\n    _f;\n}})"
        );
        (code, Some(CTy::Future(Box::new(CTy::Unit))))
    }

    /// 标准库广度：无参时间内建（`unix_sec` / `unix_ms` / `monotonic_ms`）。
    /// 三者只差调哪个 C 读数函数，参数表也一致，共用一个发射点。
    fn time_builtin_no_args(
        &mut self,
        args: &[Expr],
        name: &str,
        call: &str,
        span: Span,
    ) -> (String, Option<CTy>) {
        if !args.is_empty() {
            self.err("LX0210", &format!("`{name}` 不接受参数"), span);
            for a in args {
                let _ = self.expr(a);
            }
        }
        (call.into(), Some(CTy::I64))
    }

    /// M8：`Result<T, Timeout>` 的 C 名。`instantiate_enum("Result", ..)` 的命名
    /// 规律是 `Result__{mangle(T)}__{mangle(E)}`，`mangle(Named)` 带 `T` 前缀。
    fn with_timeout_result_name(&self, t: &CTy) -> String {
        format!("Result__{}__TTimeout", self.mangle(t))
    }

    /// M8（§16.7）：`with_timeout(deadline, fut)` 的 future 构造。站点级 poll
    /// 先 poll 内层：Ready → `Ok(值)`；Pending 且已到点 → 取消自己的计时器并
    /// 给 `Err(Timeout::Expired)`。落败的内层 future 就地丢弃（同步清理）。
    fn with_timeout_future_expr(&mut self, args: &[Expr], span: Span) -> (String, Option<CTy>) {
        if args.len() != 2 {
            self.err(
                "LX0210",
                "`with_timeout` 需要 2 个实参：deadline（毫秒时刻）与 Future",
                span,
            );
            for a in args {
                let _ = self.expr(a);
            }
            return ("0".into(), None);
        }
        let out = match self.peek_ty(&args[1]) {
            Some(CTy::Future(out)) => *out,
            _ => {
                self.err(
                    "LX0251",
                    "`with_timeout` 的第二个实参必须是 Future（如 `fetch(url)`）",
                    span,
                );
                let _ = self.expr(&args[0]);
                let _ = self.expr(&args[1]);
                return ("0".into(), None);
            }
        };
        let (d, _) = self.expr_expect(&args[0], Some(CTy::I64));
        let (fut, _) = self.expr(&args[1]);
        let Some(tout_name) = self.instantiate_enum("Timeout", &[]) else {
            self.err("LX0250", "内建 `Timeout` 枚举实例化失败", span);
            return ("0".into(), None);
        };
        let Some(res_name) = self.instantiate_enum("Result", &[out.clone(), CTy::Named(tout_name)])
        else {
            self.err("LX0250", "内建 `Result<T, Timeout>` 实例化失败", span);
            return ("0".into(), None);
        };
        let res = CTy::Named(res_name);
        let ret_c = res.c();
        let inner_c = out.c();
        self.wt_seq += 1;
        let id = self.wt_seq;
        let poll = format!("lx_wtpoll_{id}");
        let mut body = String::new();
        let _ = writeln!(
            body,
            "/* M8（§16.7）：第 {id} 个 `with_timeout` 站点。先 poll 内层："
        );
        let _ = writeln!(
            body,
            "   Ready 就写 Ok；Pending 且到点就取消自己的计时器并写"
        );
        let _ = writeln!(
            body,
            "   Err(Timeout::Expired)。内层自己的计时器不动——落败的"
        );
        let _ = writeln!(
            body,
            "   future 按同步语义丢弃（§16.7），不在这里 await。 */"
        );
        let _ = writeln!(
            body,
            "static int {poll}(void *_envv, void *_ret, void *_w) {{"
        );
        let _ = writeln!(body, "    lx_wt_env *e = (lx_wt_env *)_envv;");
        let _ = writeln!(body, "    if (!_w) {{");
        let _ = writeln!(body, "        /* 驱动循环外（无 waker）：退化成同步轮询 */");
        let _ = writeln!(
            body,
            "        while (e->inner->fn(e->inner->env, (char *)e->inner + sizeof(lx_future), (void *)0)) {{"
        );
        let _ = writeln!(
            body,
            "            if (lx_now_ms() >= e->deadline) goto lx_wt_expire_{id};"
        );
        let _ = writeln!(body, "            lx_sleep_blocking(1);");
        let _ = writeln!(body, "        }}");
        let _ = writeln!(
            body,
            "    }} else if (e->inner->fn(e->inner->env, (char *)e->inner + sizeof(lx_future), _w)) {{"
        );
        let _ = writeln!(
            body,
            "        if (lx_now_ms() >= e->deadline) goto lx_wt_expire_{id};"
        );
        let _ = writeln!(
            body,
            "        if (!e->tok) e->tok = lx_timer_register(e->deadline, _w);"
        );
        let _ = writeln!(body, "        return 1;");
        let _ = writeln!(body, "    }}");
        let _ = writeln!(
            body,
            "    if (e->tok) {{ lx_timer_cancel(e->tok); e->tok = 0; }}"
        );
        let _ = writeln!(body, "    if (_ret) {{");
        let _ = writeln!(body, "        {ret_c} *_r = ({ret_c} *)_ret;");
        let _ = writeln!(body, "        _r->tag = 0;  /* Ok */");
        if out == CTy::Unit {
            let _ = writeln!(body, "        _r->u.Ok.f0 = 0;");
        } else {
            let _ = writeln!(
                body,
                "        memcpy(&_r->u.Ok.f0, (char *)e->inner + sizeof(lx_future), sizeof({inner_c}));"
            );
        }
        let _ = writeln!(body, "    }}");
        let _ = writeln!(body, "    return 0;");
        let _ = writeln!(body, "lx_wt_expire_{id}:");
        let _ = writeln!(
            body,
            "    lx_future_cancel(e->inner); /* §16.7：超时 = 取消内层，解除它自己的计时器注册 */"
        );
        let _ = writeln!(
            body,
            "    if (e->tok) {{ lx_timer_cancel(e->tok); e->tok = 0; }}"
        );
        let _ = writeln!(body, "    if (_ret) {{");
        let _ = writeln!(body, "        {ret_c} *_r = ({ret_c} *)_ret;");
        let _ = writeln!(body, "        _r->tag = 1;  /* Err */");
        let _ = writeln!(
            body,
            "        _r->u.Err.f0.tag = 0;  /* Timeout::Expired */"
        );
        let _ = writeln!(body, "    }}");
        let _ = writeln!(body, "    return 0;");
        let _ = writeln!(
            body,
            "}}
"
        );
        self.timer_polls.push(body);
        let mut code = String::new();
        let _ = writeln!(code, "__extension__ ({{");
        let _ = writeln!(
            code,
            "    lx_wt_env *_we = (lx_wt_env *)lx_gc_alloc(sizeof(lx_wt_env));"
        );
        let _ = writeln!(code, "    lx_gc_keep((void *)_we);");
        let _ = writeln!(code, "    _we->inner = {fut};");
        let _ = writeln!(code, "    _we->deadline = (int64_t)({d});");
        let _ = writeln!(code, "    _we->tok = 0;");
        let _ = writeln!(
            code,
            "    lx_future *_wf = (lx_future *)lx_gc_alloc(sizeof(lx_future) + sizeof({ret_c}));"
        );
        let _ = writeln!(code, "    lx_gc_keep((void *)_wf);");
        let _ = writeln!(code, "    _wf->fn = &{poll};");
        let _ = writeln!(code, "    _wf->cancelled = 0;");
        let _ = writeln!(code, "    _wf->cancel = &lx_wt_cancel;");
        let _ = writeln!(code, "    _wf->env = (void *)_we;");
        let _ = writeln!(code, "    _wf;");
        let _ = writeln!(code, "}})");
        (code, Some(CTy::Future(Box::new(res))))
    }

    /// M8（§16.7）：`race(a, b)` 的 future 构造。每次 poll 先 a 后 b，先 Ready
    /// 者胜；胜者写好结果立即返回 Ready，落败分支就地丢弃（同步清理）。
    fn race_future_expr(&mut self, args: &[Expr], span: Span) -> (String, Option<CTy>) {
        if args.len() != 2 {
            self.err("LX0210", "`race` 需要 2 个 Future 实参", span);
            for a in args {
                let _ = self.expr(a);
            }
            return ("0".into(), None);
        }
        let out = match self.peek_ty(&args[0]) {
            Some(CTy::Future(out)) => *out,
            _ => {
                self.err(
                    "LX0251",
                    "`race` 的实参必须是 Future（如 `fetch(url)`）",
                    span,
                );
                for a in args {
                    let _ = self.expr(a);
                }
                return ("0".into(), None);
            }
        };
        let (fa, _) = self.expr(&args[0]);
        let (fb, _) = self.expr(&args[1]);
        let out_c = out.c();
        let is_unit = out == CTy::Unit;
        self.wt_seq += 1;
        let id = self.wt_seq;
        let poll = format!("lx_racepoll_{id}");
        let copy = |which: &str| -> String {
            if is_unit {
                format!("        if (_ret) *(unsigned char *)_ret = 0;")
            } else {
                format!(
                    "        if (_ret) memcpy(_ret, (char *)e->{which} + sizeof(lx_future), sizeof({out_c}));"
                )
            }
        };
        let ca = copy("a");
        let cb = copy("b");
        let mut body = String::new();
        let _ = writeln!(
            body,
            "/* M8（§16.7）：第 {id} 个 `race` 站点。每次 poll 先 a 后 b，"
        );
        let _ = writeln!(
            body,
            "   先 Ready 者胜；胜者写完立刻返回 Ready，落败分支就地丢弃。 */"
        );
        let _ = writeln!(
            body,
            "static int {poll}(void *_envv, void *_ret, void *_w) {{"
        );
        let _ = writeln!(body, "    lx_race_env *e = (lx_race_env *)_envv;");
        let _ = writeln!(body, "    if (!_w) {{");
        let _ = writeln!(
            body,
            "        /* 驱动循环外（无 waker）：同步轮询到有一个 Ready */"
        );
        let _ = writeln!(body, "        for (;;) {{");
        let _ = writeln!(
            body,
            "            if (!e->a->fn(e->a->env, (char *)e->a + sizeof(lx_future), (void *)0)) {{"
        );
        let _ = writeln!(body, "{ca}");
        let _ = writeln!(
            body,
            "    lx_future_cancel(e->b); /* §16.7：落败分支就地取消，不留陈旧唤醒 */"
        );
        let _ = writeln!(body, "                return 0;");
        let _ = writeln!(body, "            }}");
        let _ = writeln!(
            body,
            "            if (!e->b->fn(e->b->env, (char *)e->b + sizeof(lx_future), (void *)0)) {{"
        );
        let _ = writeln!(body, "{cb}");
        let _ = writeln!(
            body,
            "    lx_future_cancel(e->a); /* §16.7：落败分支就地取消，不留陈旧唤醒 */"
        );
        let _ = writeln!(body, "                return 0;");
        let _ = writeln!(body, "            }}");
        let _ = writeln!(body, "            lx_sleep_blocking(1);");
        let _ = writeln!(body, "        }}");
        let _ = writeln!(body, "    }}");
        let _ = writeln!(
            body,
            "    if (!e->a->fn(e->a->env, (char *)e->a + sizeof(lx_future), _w)) {{"
        );
        let _ = writeln!(body, "{ca}");
        let _ = writeln!(
            body,
            "    lx_future_cancel(e->b); /* §16.7：落败分支就地取消，不留陈旧唤醒 */"
        );
        let _ = writeln!(body, "        return 0;");
        let _ = writeln!(body, "    }}");
        let _ = writeln!(
            body,
            "    if (!e->b->fn(e->b->env, (char *)e->b + sizeof(lx_future), _w)) {{"
        );
        let _ = writeln!(body, "{cb}");
        let _ = writeln!(
            body,
            "    lx_future_cancel(e->a); /* §16.7：落败分支就地取消，不留陈旧唤醒 */"
        );
        let _ = writeln!(body, "        return 0;");
        let _ = writeln!(body, "    }}");
        let _ = writeln!(body, "    return 1;");
        let _ = writeln!(
            body,
            "}}
"
        );
        self.timer_polls.push(body);
        let slot = if is_unit {
            "sizeof(lx_future)".to_string()
        } else {
            format!("sizeof(lx_future) + sizeof({out_c})")
        };
        let mut code = String::new();
        let _ = writeln!(code, "__extension__ ({{");
        let _ = writeln!(
            code,
            "    lx_race_env *_re = (lx_race_env *)lx_gc_alloc(sizeof(lx_race_env));"
        );
        let _ = writeln!(code, "    lx_gc_keep((void *)_re);");
        let _ = writeln!(code, "    _re->a = {fa};");
        let _ = writeln!(code, "    _re->b = {fb};");
        let _ = writeln!(
            code,
            "    lx_future *_rf = (lx_future *)lx_gc_alloc({slot});"
        );
        let _ = writeln!(code, "    lx_gc_keep((void *)_rf);");
        let _ = writeln!(code, "    _rf->fn = &{poll};");
        let _ = writeln!(code, "    _rf->cancelled = 0;");
        let _ = writeln!(code, "    _rf->cancel = &lx_race_cancel;");
        let _ = writeln!(code, "    _rf->env = (void *)_re;");
        let _ = writeln!(code, "    _rf;");
        let _ = writeln!(code, "}})");
        (code, Some(CTy::Future(Box::new(out))))
    }

    /// M7：suspending async fn / `yield_now` 调用的 poll 形态构造：
    /// `lx_future{fn=&lx_{name}_poll, env=参数+_state+_pK×N 打包}`，结果槽
    /// 仍内联在 future 之后。typedef 由 gen_async_poll 预生成（文件级）。
    fn gen_async_future_expr(&mut self, base: &Expr) -> (String, Option<CTy>) {
        let ExprKind::Call { callee, args } = &base.kind else {
            self.err("LX0251", "挂起 await 的内层必须是 async fn 调用", base.span);
            return ("0".into(), None);
        };
        let ExprKind::Path(p) = &callee.kind else {
            self.err(
                "LX0251",
                "挂起 await 的内层必须是具名 async fn 调用",
                base.span,
            );
            return ("0".into(), None);
        };
        if p.len() != 1 {
            self.err(
                "LX0251",
                "挂起 await 的内层必须是具名 async fn 调用",
                base.span,
            );
            return ("0".into(), None);
        }
        let name = p[0].clone();
        if name == "yield_now" {
            if !args.is_empty() {
                self.err("LX0210", "`yield_now` 不需要参数", base.span);
            }
            let code = "__extension__ ({\n    int *_ys = (int *)lx_gc_alloc(sizeof(int));\n    lx_gc_keep((void *)_ys);\n    *_ys = 0;\n    lx_future *_f = (lx_future *)lx_gc_alloc(sizeof(lx_future));\n    lx_gc_keep((void *)_f);\n    _f->fn = &lx_yieldnow_poll;\n    _f->env = (void *)_ys;\n    _f->cancelled = 0;\n    _f->cancel = (void (*)(void *))0;\n    _f;\n})";
            return (code.into(), Some(CTy::Future(Box::new(CTy::Unit))));
        }
        if name == "sleep" {
            return self.sleep_future_expr(args, base.span);
        }
        if name == "with_timeout" {
            return self.with_timeout_future_expr(args, base.span);
        }
        if name == "race" {
            return self.race_future_expr(args, base.span);
        }
        let Some(sig) = self.fns.get(&name).cloned() else {
            self.err("LX0250", format!("未知函数 `{name}`"), base.span);
            return ("0".into(), None);
        };
        let Some((_, p_slots)) = self.poll_cache.get(&name).cloned() else {
            self.err(
                "LX0251",
                format!("`{name}` 会真挂起但没有 poll 形态（传染不一致）"),
                base.span,
            );
            return ("0".into(), None);
        };
        let ret = sig.ret.clone();
        // 参数求值（期望类型先交给实参）
        let mut arg_code = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let want = sig.params.get(i).cloned().unwrap_or(CTy::I32);
            let (x, at) = self.expr_expect(a, Some(want.clone()));
            let x = self.closure_arg(a, x, &at, &want);
            arg_code.push((want, x));
        }
        let env_name = format!("lx_fe_{name}");
        let mut inits = String::new();
        for (i, (_, x)) in arg_code.iter().enumerate() {
            let _ = writeln!(inits, "    _e->f{i} = {x};");
        }
        let mut p_nulls = String::new();
        for k in 0..p_slots {
            // M10：_pK 槽可能是 anonymous Future，也可能是句柄（lx_task_handle*），
            // 构造端统一用空指针字面量清槽（隐式转换，两种槽型都合法）
            let _ = writeln!(p_nulls, "    _e->_p{k} = (void *)0;");
        }
        // §5.1：env 由 lx_gc_alloc 分配，不清零；标志必须显式置 0
        let mut flag_nulls = String::new();
        for fname in self.poll_flags.get(&name).cloned().unwrap_or_default() {
            let _ = writeln!(flag_nulls, "    _e->{fname} = 0;");
        }
        let ret_size_c = if ret == CTy::Unit {
            "sizeof(lx_future)".to_string()
        } else {
            format!("sizeof(lx_future) + sizeof({})", ret.c())
        };
        let code = format!(
            "__extension__ ({{\n    {env_name} *_e = ({env_name} *)lx_gc_alloc(sizeof({env_name}));\n    lx_gc_keep((void *)_e);\n{inits}    _e->_state = 0;\n{p_nulls}{flag_nulls}    lx_future *_f = (lx_future *)lx_gc_alloc({ret_size_c});\n    lx_gc_keep((void *)_f);\n    _f->fn = &lx_{name}_poll;\n    _f->env = (void *)_e;\n    _f->cancelled = 0;\n    _f->cancel = (void (*)(void *))0;\n    _f;\n}})"
        );
        (code, Some(CTy::Future(Box::new(ret))))
    }

    /// spawn 任务体是否需要任务化：块体顶层语句出现真挂起 await（sema
    /// 已保证真挂起 await 只能在语句位置、只能在 spawn 任务体，这里只认
    /// 顶层树根——嵌套位置 sema 报 E0408，到这里说明漏拦）
    fn spawn_body_suspends(&mut self, cb: &ClosureBody) -> bool {
        let ClosureBody::Block(b) = cb else {
            return false;
        };
        self.form_suspends_stmts(&b.stmts)
    }

    /// 任务体顶层的形态判据（还没进任务体 env，拿不到类型，只能看 AST
    /// 形状）。语句位置的 `task_group` 展平后组体顶层就在同一层，递归进去看。
    fn form_suspends_stmts(&mut self, stmts: &[Stmt]) -> bool {
        for st in stmts {
            match &st.kind {
                StmtKind::Expr { expr, .. } if matches!(expr.kind, ExprKind::TaskGroup { .. }) => {
                    if let ExprKind::TaskGroup { body } = &expr.kind
                        && self.form_suspends_stmts(&body.stmts)
                    {
                        return true;
                    }
                }
                // M10：句柄 await 也只认形态——宁可把任务化多算一点：没有真
                // 边界的任务体就是单 case 状态机，语义不变。
                StmtKind::Let { init, .. } | StmtKind::Expr { expr: init, .. } => {
                    if matches!(init.kind, ExprKind::Await { .. })
                        && self.is_suspending_base_by_init(init)
                    {
                        return true;
                    }
                    if is_handle_await_init(init) {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn is_suspending_base_by_init(&mut self, init: &Expr) -> bool {
        if let ExprKind::Await { base } = &init.kind {
            return self.is_suspending_base(base);
        }
        false
    }

    /// M7：spawn 任务体任务化——任务体编译成 poll 状态机闭包
    /// `int lx_tsm_N(void *_env, void *_ret, void *_w)`（与 poll 协议同形），
    /// env = 捕获 + `_state` + `_pK` + 提升局部量。返回（closure 表达式，
    /// 任务体结果类型）。
    fn gen_spawn_taskified(
        &mut self,
        cb: &ClosureBody,
        ann: &Option<Type>,
        span: Span,
    ) -> (String, Option<CTy>) {
        self.lambda_id += 1;
        let id = self.lambda_id;
        let name = format!("lx_tsm_{id}");
        let env_name = format!("lx_tenv_{id}");
        let rty = match (ann, cb) {
            (Some(t), _) => match self.cty_of(t) {
                Some(x) => x,
                None => {
                    self.err("LX0251", "代码生成无法推断任务体类型", span);
                    return ("0".into(), None);
                }
            },
            (None, ClosureBody::Expr(e)) => self.peek_ty(e).unwrap_or(CTy::Unit),
            (None, ClosureBody::Block(b)) => self.peek_block_tail(b).unwrap_or(CTy::Unit),
        };
        // 捕获收集（与 closure() 同口径：自由变量查当前环境）
        let mut bound = Vec::new();
        let mut free = Vec::new();
        match cb {
            ClosureBody::Expr(e) => self.free_vars(e, &mut bound, &mut free),
            ClosureBody::Block(b) => self.free_vars_block(b, &mut bound, &mut free),
        }
        let mut captures: Vec<(String, CTy)> = Vec::new();
        for n in &free {
            if let Some(t) = self.env.get(n) {
                if !captures.iter().any(|(x, _)| x == n) {
                    captures.push((n.clone(), t.clone()));
                }
            }
        }
        let saved_env = std::mem::take(&mut self.env);
        let saved_caps = self.cap_map.clone();
        let saved_ret = self.ret.clone();
        let saved_fn_ret = self.fn_ret.clone();
        let saved_depth = self.depth;
        let saved_defers = std::mem::take(&mut self.defers);
        let saved_cleanups = std::mem::take(&mut self.cleanups);
        let saved_loops = std::mem::take(&mut self.loop_defers);
        let saved_loop_cleanups = std::mem::take(&mut self.loop_cleanups);
        let saved_breaks = std::mem::take(&mut self.break_lvals);
        let saved_tg = std::mem::take(&mut self.task_groups);
        let saved_fg = std::mem::take(&mut self.flat_groups);
        let saved_captured = std::mem::take(&mut self.captured_now);
        let saved_var_expr = std::mem::take(&mut self.var_expr);
        let saved_var_cell = std::mem::take(&mut self.var_cell);
        let saved_sm = self.sm.take();
        let saved_unwind = self.unwind_depth;
        let saved_fr = std::mem::take(&mut self.fr_stack);
        let saved_loop_unwind = std::mem::take(&mut self.loop_unwind);
        let saved_sm_flags = std::mem::take(&mut self.sm_flags);
        let saved_block_flags = std::mem::take(&mut self.block_flags);
        self.ret = rty.clone();
        self.fn_ret = rty.clone();
        self.depth = 1;
        self.unwind_depth = 1;
        self.cleanups.push(Vec::new());
        // ③ §5.1：任务体自己那一层也要预扫描（同 `gen_async_poll`：`gen_sm_block`
        // 里的 defer 在发射时与 `unwind_byval` 对账，缺了就是拿陈旧集合比）。
        // 任务体局部量同样提升进 env 字段，不受 C11 7.13.2.1 约束。
        let saved_byval = std::mem::take(&mut self.unwind_byval);
        let saved_addr = std::mem::take(&mut self.unwind_addr);
        let saved_vol = self.unwind_vol.replace(HashSet::new());
        let saved_seen = std::mem::take(&mut self.seen_byval);
        let saved_in_defer = std::mem::replace(&mut self.in_defer_body, false);
        match cb {
            ClosureBody::Block(b) => self.prescan_unwind(b),
            ClosureBody::Expr(_) => {
                self.unwind_byval.clear();
                self.unwind_addr.clear();
            }
        }
        // 捕获绑定到 env 字段（体内经 ((tenv)->n) 访问）
        for (n, t) in &captures {
            self.env.insert(n.clone(), t.clone());
            let ptr = format!("(({env_name}*)_env)->{n}");
            self.cap_map
                .insert(n.clone(), (format!("(*{ptr})"), t.clone()));
            self.var_cell.insert(n.clone(), ptr.clone());
            self.var_expr.insert(n.clone(), format!("(*{ptr})"));
        }
        let mut sm = SmCtx {
            env_name: env_name.clone(),
            fields: Vec::new(),
            p_slots: 0,
        };
        for (n, t) in &captures {
            sm.fields.push((n.clone(), t.clone()));
        }
        sm.fields.push(("_state".into(), CTy::I32));
        self.sm = Some(sm);
        // GC 配对同 gen_async_poll：push 在 switch 前（每次调用/恢复重入都
        // 执行）、注册 GC_POP defer（体内 return 出口自动还原）、Pending 出口
        // 在边界内 pop、Ready 出口走 switch 后统一尾部
        self.defers.push(vec![DeferItem {
            site: 0,
            text: GC_POP.to_string(),
            is_error: false,
        }]);
        let mut body = String::new();
        match cb {
            ClosureBody::Block(b) => {
                self.gen_sm_block(b, rty.clone(), &name, &mut body);
                body.push_str(
                    "    }
",
                );
            }
            ClosureBody::Expr(e) => {
                // 表达式体无挂起边界（spawn_body_suspends 只认块体），防御性
                // 地包进 case 0 保持 switch 结构完整
                let _ = writeln!(body, "    case 0: {{");
                let (x, t) = self.expr_expect(e, Some(rty.clone()));
                if rty != CTy::Unit {
                    let x = coerce(&t, &rty, x);
                    let _ = writeln!(body, "    {{ {} _rv = ({x});", rty.c());
                    let _ = writeln!(
                        body,
                        "    if (_ret) {{ memcpy(_ret, &_rv, sizeof({})); }} }}",
                        rty.c()
                    );
                } else {
                    let _ = writeln!(body, "    {};", x);
                }
                let _ = writeln!(body, "    }}");
            }
        }
        let sm = self.sm.take().expect("任务体状态机上下文仍在");
        let p_slots = sm.p_slots;
        let sm_flags_here = std::mem::take(&mut self.sm_flags);
        // 错误路径设计稿 §5.2：任务体状态机顶层的 `errdefer` 只在 panic 展开时跑
        let sm_has_err = self
            .defers
            .last()
            .is_some_and(|sc| sc.iter().any(|d| d.is_error));
        // Ready 出口统一尾部：defer（GC_POP）+ 局部量析构（env 字段槽）
        let mut ready_tail = String::new();
        self.finish_defer_scope(
            &mut ready_tail,
            None,
            if sm_has_err { Some("_lx_esm") } else { None },
        );
        // 恢复上下文（typedef/lambda 收集要引用恢复前的自有数据，先拼好）
        let mut td = String::new();
        let _ = writeln!(td, "typedef struct {env_name} {{");
        for (fname, t) in &sm.fields {
            // `()` 字段也只能是 1 字节占位（`void` 字段是 incomplete type）
            let _ = writeln!(td, "    {} {};", t.c_slot(), fname);
        }
        let _ = writeln!(td, "}} {env_name};\n");
        self.closure_types.push(td);
        let err_decl = if sm_has_err {
            "    volatile unsigned char _lx_esm = 0;\n"
        } else {
            ""
        };
        let err_set = if sm_has_err { " _lx_esm = 1; " } else { "" };
        let switch_body = format!(
            "    {env_name} *e = ({env_name} *)_env;\n    lx_cleanup_report _lx_rep = {{0}};\n{err_decl}    (void)_w;\n    lx_unwind_frame _lx_usm;\n    _lx_usm.prev = lx_unwind_top;\n    lx_unwind_top = &_lx_usm;\n    lx_gc_scope_push();\n    if (lx_setjmp(_lx_usm.jb) != 0) {{ lx_panic_note(&_lx_rep);{err_set}goto _lx_clean_sm; }}\n    switch (e->_state) {{\n{body}    }}\n    _lx_clean_sm:;\n    lx_unwind_top = _lx_usm.prev;\n{ready_tail}    return 0;\n"
        );
        self.push_lambda(
            name.clone(),
            format!("int {name}(void *_env, void *_ret, void *_w)"),
            switch_body,
        );
        self.env = saved_env;
        self.cap_map = saved_caps;
        self.ret = saved_ret;
        self.fn_ret = saved_fn_ret;
        self.depth = saved_depth;
        self.defers = saved_defers;
        self.cleanups = saved_cleanups;
        self.loop_defers = saved_loops;
        self.loop_cleanups = saved_loop_cleanups;
        self.break_lvals = saved_breaks;
        self.task_groups = saved_tg;
        self.flat_groups = saved_fg;
        self.captured_now = saved_captured;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        self.sm = saved_sm;
        self.unwind_depth = saved_unwind;
        self.fr_stack = saved_fr;
        self.loop_unwind = saved_loop_unwind;
        self.sm_flags = saved_sm_flags;
        self.block_flags = saved_block_flags;
        self.unwind_byval = saved_byval;
        self.unwind_addr = saved_addr;
        self.unwind_vol = RefCell::new(saved_vol);
        self.seen_byval = saved_seen;
        self.in_defer_body = saved_in_defer;
        // 构造端：捕获填充 + state=0 + p 槽 NULL（上下文已恢复，cell 名仍在）
        let mut assigns = String::new();
        for (n, _) in &captures {
            let cell = self
                .var_cell
                .get(n)
                .cloned()
                .unwrap_or_else(|| format!("&v_{n}"));
            let _ = writeln!(assigns, "    e->{n} = {cell};");
        }
        let mut p_nulls = String::new();
        for k in 0..p_slots {
            let _ = writeln!(p_nulls, "    e->_p{k} = (void *)0;");
        }
        // §5.1：env 由 lx_gc_alloc 分配，不清零；标志必须显式置 0
        let mut flag_nulls = String::new();
        for fname in &sm_flags_here {
            let _ = writeln!(flag_nulls, "    e->{fname} = 0;");
        }
        let lit = format!(
            "__extension__ ({{ {env_name} *e = ({env_name}*)lx_gc_alloc(sizeof({env_name}));\n    lx_gc_keep(e);\n{assigns}    e->_state = 0;\n{p_nulls}{flag_nulls}    (lx_closure){{ .fn = (void*)&{name}, .env = e }}; }})"
        );
        (lit, Some(rty))
    }

    /// §7.3：`drop()` 体内 move 出的字段会成为普通局部量，规范要求
    /// 「`drop()` 体发生 Panic 时，这些局部量在展开过程中照常释放」。
    ///
    /// 普通 `let` 的释放只在正常出口发射，而 Panic 走 longjmp 会直接跳过它。
    /// 这里把函数体顶层需要释放的局部量 hoist 到函数顶部声明，用 setjmp 兜住
    /// 整个函数体，让正常与展开两条路径汇合到同一段清理（§7.2、§7.3）。
    fn gen_drop_body(&mut self, body: &Block) -> String {
        // 第一遍按原样生成，只为拿到「函数体顶层需要释放哪些局部量」
        let saved_env = self.env.clone();
        let saved_var_expr = self.var_expr.clone();
        let saved_var_cell = self.var_cell.clone();
        let saved_block = self.block_id;
        self.defers.push(Vec::new());
        self.cleanups.push(Vec::new());
        for st in &body.stmts {
            let _ = self.gen_stmt(st);
        }
        let defers = self.defers.pop().unwrap_or_default();
        let drops = self.cleanups.pop().unwrap_or_default();
        let has_err = defers.iter().any(|d| d.is_error);
        drop(defers);
        self.env = saved_env;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        self.block_id = saved_block;

        // 栈数组无法「先声明后整体赋值」，含数组时保持原样；其余按初始化顺序 hoist
        if drops.is_empty() || drops.iter().any(|ld| matches!(ld.ty, CTy::Array(..))) {
            return self.gen_block(body);
        }
        let hoisted: Vec<LocalDrop> = drops;

        let mut out = String::new();
        for (i, ld) in hoisted.iter().enumerate() {
            let _ = writeln!(out, "    {};", self.drop_slot_decl(&ld.ty, &ld.slot));
            let _ = writeln!(out, "    unsigned char _lx_h{i} = 0;");
        }
        if has_err {
            let _ = writeln!(out, "    volatile unsigned char _lx_drop_panicked = 0;");
        }

        // 第二遍：hoist 模式下生成函数体（`let` 落成「赋值 + 置标志」）。
        // §7.3：每条语句各自一层保护边界——Panic 被捕获并延迟，随后跳到出口
        // 统一释放：既不会漏掉局部量，也不让后续语句带伤继续执行。
        let mut hoist: HashMap<String, usize> = HashMap::new();
        for (i, ld) in hoisted.iter().enumerate() {
            hoist.insert(ld.slot.clone(), i);
        }
        self.drop_hoist = Some(hoist);
        self.drop_ret_label = Some("_lx_drop_cleanup".to_string());
        self.defers.push(Vec::new());
        self.cleanups.push(Vec::new());
        self.gc_scope(&mut out);
        for st in &body.stmts {
            let code = self.gen_stmt(st);
            // §7.3 的语句级保护边界：站点按语句位置登记（`note = drop-stmt`）
            let site = self.site_label(st.span.start, "", "", "drop-stmt");
            let _ = writeln!(out, "    LX_GUARD(_lx_rep, {site}, {{");
            for line in code.lines() {
                let _ = writeln!(out, "        {line}");
            }
            out.push_str("    };);\n");
            if has_err {
                out.push_str(
                    "    if (lx_panicking) { _lx_drop_panicked = 1; goto _lx_drop_cleanup; }\n",
                );
            } else {
                out.push_str("    if (lx_panicking) goto _lx_drop_cleanup;\n");
            }
        }
        let body_defers = self.defers.pop().unwrap_or_default();
        let _ = self.cleanups.pop();
        self.drop_hoist = None;
        self.drop_ret_label = None;

        out.push_str("_lx_drop_cleanup: ;\n");
        out.push_str("    lx_gc_scope_pop();\n");
        // §6.5：顶层 defer 在正常与展开两条路径汇合后执行
        for d in body_defers.iter().rev() {
            if d.is_error || d.text == GC_POP {
                continue;
            }
            let _ = writeln!(out, "    {}", Self::guard_call("_lx_rep", d.site, &d.text));
        }
        if has_err && body_defers.iter().any(|d| d.is_error) {
            let _ = writeln!(out, "    if (_lx_drop_panicked) {{");
            for d in body_defers.iter().rev().filter(|d| d.is_error) {
                let _ = writeln!(out, "    {}", Self::guard_call("_lx_rep", d.site, &d.text));
            }
            let _ = writeln!(out, "    }}");
        }
        // §7.3：hoist 的局部量按逆序释放，每个都先看「是否已初始化」
        for (i, ld) in hoisted.iter().enumerate().rev() {
            if ld.whole {
                continue;
            }
            let mut one = Vec::new();
            self.emit_drop_of(&mut one, &ld.slot, "", &ld.ty, &ld.moved, "&_lx_rep");
            if one.is_empty() {
                continue;
            }
            let _ = writeln!(out, "    if (_lx_h{i}) {{");
            for line in &one {
                let _ = writeln!(
                    out,
                    "    {}",
                    Self::guard_call("_lx_rep", line.site, &line.text)
                );
            }
            let _ = writeln!(out, "    }}");
        }
        out.push_str("    LX_RETHROW_IF_PANICKING();\n");
        out
    }

    /// hoist 局部量的声明（不带初始化）：`()` 用 1 字节占位，闭包是结构体
    fn drop_slot_decl(&self, t: &CTy, slot: &str) -> String {
        match t {
            CTy::Closure { .. } => format!("lx_closure {slot}"),
            _ => format!("{}{} {slot}", self.decl_q(slot, t), t.c_slot()),
        }
    }

    /// `impl` 目标拆成 `(表键, C 符号前缀, self 的 C 类型)`。
    /// 用户类型三者都用类型名；内建类型表键是内建名（`str`），
    /// 符号前缀加 `lx_impl_` 以区分内建分派用的 `lx_str_*` helper。
    fn impl_target_parts(&mut self, target: &Type) -> Option<(String, String, CTy)> {
        if let Some(CTy::Named(n)) = self.cty_of(target) {
            return Some((n.clone(), n.clone(), CTy::Named(n)));
        }
        if let Type::Path { path, args } = target
            && args.is_empty()
            && let Some(name) = path.last()
            && let Some(c) = builtin_impl_cty(name)
        {
            return Some((name.clone(), format!("lx_impl_{name}"), c));
        }
        None
    }

    fn gen_method(&mut self, key: &str, sym: &str, self_cty: &CTy, m: &FnDecl) -> String {
        // `extern fn` 没有函数体（FFI 稿 v1.2）：这里只生成定义，声明另有通路，
        // 无体直接产出空串，避免把 None 当块去生成。
        let Some(body) = &m.body else {
            return String::new();
        };
        let sig = self.methods[&(key.to_string(), m.name.clone())].clone();
        let saved_fn_ret = self.fn_ret.clone();
        let saved_defers = std::mem::take(&mut self.defers);
        let saved_cleanups = std::mem::take(&mut self.cleanups);
        let saved_loops = std::mem::take(&mut self.loop_defers);
        let saved_loop_cleanups = std::mem::take(&mut self.loop_cleanups);
        let saved_breaks = std::mem::take(&mut self.break_lvals);
        let saved_tg = std::mem::take(&mut self.task_groups);
        let saved_fg = std::mem::take(&mut self.flat_groups);
        let saved_captured = std::mem::take(&mut self.captured_now);
        let saved_var_expr = std::mem::take(&mut self.var_expr);
        let saved_var_cell = std::mem::take(&mut self.var_cell);
        let saved_unwind = self.unwind_depth;
        let saved_fr = std::mem::take(&mut self.fr_stack);
        let saved_site = self.site_span.replace(m.span.start);
        self.env.clear();
        self.ret = sig.ret.clone();
        self.fn_ret = sig.ret.clone();
        self.depth = 1;
        // ② §5.1：`unwind_depth` 必须从 0 起算。方法体自己那一层降落垫由
        // `gen_block_impl` 累加，这里若继承调用者（例如上一个函数体里递归生成
        // 出来时的 1）就会多退一层 `lx_unwind_top`，在 `return` 上直接踩空。
        self.unwind_depth = 0;
        // ③ §5.1：进函数体先预扫描（defer 按值读 / 取地址两个集合），生成期间只查表。
        // 递归进来的单态化与闭包会覆盖这几项，退出时还原。
        let saved_byval = std::mem::take(&mut self.unwind_byval);
        let saved_addr = std::mem::take(&mut self.unwind_addr);
        let saved_vol = self.unwind_vol.replace(HashSet::new());
        let saved_seen = std::mem::take(&mut self.seen_byval);
        let saved_in_defer = std::mem::replace(&mut self.in_defer_body, false);
        self.prescan_unwind(body);
        self.captured_now = self.captured_in_block(&m.params, body);
        self.cleanups.push(Vec::new());
        let mut s = String::new();
        let _ = writeln!(
            s,
            "{}{} {}_{}({}) {{",
            self.vis(),
            sig.ret.c(),
            sym,
            m.name,
            method_params(&sig.self_ty, &sig)
        );
        s.push_str("    lx_cleanup_report _lx_rep = {0};\n");
        let self_recv = match sig.self_kind {
            SelfKind::Value => Some(self_cty.clone()),
            SelfKind::Static => None,
            _ => Some(CTy::Ref(Box::new(self_cty.clone()), true)),
        };
        if let Some(t) = self_recv {
            self.env.insert("self".into(), t);
        }
        // ③ §9 阶段 5 收口：方法形参声明段推迟到函数级帧装配时发射（口径同
        // `gen_fn_named`：单帧启用走值槽，否则带 `volatile` 的栈槽）
        let mut param_info: Vec<(String, CTy, String)> = Vec::new();
        let mut idx = 0;
        for p in &m.params {
            if p.self_kind.is_some() {
                continue;
            }
            let Some(name) = &p.name else { continue };
            let t = sig.params[idx].clone();
            self.env.insert(name.clone(), t.clone());
            if self.captured_now.contains(name) {
                self.cell_id += 1;
                let cell = format!("_cell_{}_{}", name, self.cell_id);
                self.var_expr.insert(name.clone(), format!("(*{cell})"));
                self.var_cell.insert(name.clone(), cell.clone());
                self.alloc_cell(&mut s, &t, name, &cell, &format!("a{idx}"));
            } else {
                param_info.push((name.clone(), t.clone(), format!("a{idx}")));
            }
            let _ = self.register_drop_local(name, &format!("v_{name}"), &t);
            idx += 1;
        }
        // ③ §9 阶段 5：方法体同样走函数级单帧
        let ff = self.fn_frame_begin();
        // 形参值槽映射先预设（块体生成期的断言要查），无单帧时回退
        self.preset_param_slots(&param_info);
        let mut fbody = String::new();
        if m.name == "drop" {
            // §7.3：`drop()` 体的语句级保护边界（`LX_GUARD`）里不能有 `goto`
            // 跳进去，这一整段保持逐块压栈
            fbody.push_str(&self.in_stmt_expr(|cg| cg.gen_drop_body(body)));
        } else {
            fbody.push_str(&self.gen_block(body));
        }
        let one_frame = !self.fn_frame.cases.is_empty();
        if !one_frame {
            self.reset_param_slots(&param_info);
        }
        let param_decls = self.emit_param_decls(&param_info, one_frame);
        s.push_str(&self.fn_frame_finish(ff, fbody, param_decls));
        if let Some(scope) = self.cleanups.pop() {
            self.emit_drops_rooted(&[scope.as_slice()], &mut s, "    ");
        }
        // §9.4：函数骨架作用域（接收者 + 形参）的清理也要进边界报告
        s.push_str("    lx_cleanup_flush(&_lx_rep);\n");
        if sig.ret != CTy::Unit {
            s.push_str("    lx_unreachable_end();\n");
        }
        s.push_str("}\n\n");
        self.defers = saved_defers;
        self.cleanups = saved_cleanups;
        self.loop_defers = saved_loops;
        self.loop_cleanups = saved_loop_cleanups;
        self.break_lvals = saved_breaks;
        self.task_groups = saved_tg;
        self.flat_groups = saved_fg;
        self.captured_now = saved_captured;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        self.unwind_byval = saved_byval;
        self.unwind_addr = saved_addr;
        self.unwind_vol = RefCell::new(saved_vol);
        self.seen_byval = saved_seen;
        self.in_defer_body = saved_in_defer;
        self.fn_ret = saved_fn_ret;
        self.unwind_depth = saved_unwind;
        self.fr_stack = saved_fr;
        self.site_span.set(saved_site);
        s
    }

    // ---- 泛型单态化 ------------------------------------------------------

    fn ensure_slice(&mut self, elem: &CTy) -> String {
        let name = format!("lx_slice_{}", self.mangle(elem));
        if self.slices.insert(name.clone()) {
            self.slice_order.push(elem.clone());
        }
        name
    }

    /// 登记一个元组类型，返回它的 C 结构体名
    fn ensure_tuple(&mut self, items: &[CTy]) -> String {
        let name = tuple_name(items);
        if self.tuples.insert(name.clone()) {
            self.tuple_order.push(items.to_vec());
        }
        name
    }

    /// B9.2b：不生成代码就判断表达式是否产出迭代器句柄。
    /// `for x in ...` 需要先定分支，否则表达式会被展开两遍。
    fn is_iter_expr(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Group(i) => self.is_iter_expr(i),
            ExprKind::Path(p) if p.len() == 1 => {
                let t = self
                    .env
                    .get(&p[0])
                    .or_else(|| self.cap_map.get(&p[0]).map(|(_, t)| t));
                matches!(t, Some(CTy::Named(n)) if n.starts_with("lx_iter_"))
            }
            ExprKind::Call { callee, args } => match &callee.kind {
                ExprKind::Field { base, name } => match name.as_str() {
                    // `iter()` / `iter_mut()` 无形参，这里只认方法名
                    // （接收者是否 Vec 交给语义层判）
                    "iter" | "iter_mut" | "keys" | "values" | "pairs" | "values_mut" => {
                        args.is_empty()
                    }
                    "map" | "filter" | "take" | "skip" | "enumerate" | "zip" | "chain"
                    | "step_by" | "flat_map" | "rev" => self.is_iter_expr(base),
                    _ => false,
                },
                _ => false,
            },
            _ => false,
        }
    }

    /// B9.2b：注册一个惰性迭代器句柄类型，返回 C 类型名。
    /// 句柄只是 `{状态指针, next 函数指针}`，复制句柄等于共享同一个游标。
    fn ensure_iter(&mut self, elem: &CTy) -> String {
        let name = format!("lx_iter_{}", self.mangle(elem));
        if self.iters.insert(name.clone()) {
            self.iter_order.push(elem.clone());
        }
        self.iter_elem.insert(name.clone(), elem.clone());
        name
    }

    /// B9.2b：为一次迭代器适配器调用生成状态结构与 `next` 函数，并返回
    /// 「堆分配状态 + 初始化 + 组装句柄」的语句表达式。
    /// 状态走 `lx_gc_alloc`，因此里面存的闭包/上游状态指针能被扫描到。
    /// 切分模式下用户可见的函数定义不带 `static`
    fn vis(&self) -> &'static str {
        if self.split { "" } else { "static " }
    }

    /// 记一条闭包 / 任务体 / trampoline 定义，同时记住它所属的切分单元。
    ///
    /// 这些定义是在生成某个函数体的途中冒出来的，落段要看「当前在给谁生成
    /// 函数体」，而不是看定义自己的名字（§6.19.6）。
    fn push_lambda(&mut self, name: String, sig: String, body: String) {
        self.lambdas.push((name, sig, body));
        let unit = self.cur_unit.clone();
        self.lambda_units.push(unit);
    }

    /// 两个同类 lvalue 表达式的三态比较（负/零/正），供 `lx_ord_*` 逐字段串联。
    /// 浮点的 NaN 会一律得到 0，与 `sort_by` 里用 `<`、`>` 判断的行为一致。
    fn ord_cmp_expr(&self, a: &str, b: &str, t: &CTy) -> Option<String> {
        match t {
            CTy::Str => Some(format!("lx_str_cmp({a}, {b})")),
            t if t.is_num() || matches!(t, CTy::Char | CTy::Bool) => {
                Some(format!("(({a} < {b}) ? -1 : (({a} > {b}) ? 1 : 0))"))
            }
            CTy::Named(n) if self.ord_types.contains(n) => Some(format!("lx_ord_{n}(&{a}, &{b})")),
            _ => None,
        }
    }

    fn iter_state_expr(
        &mut self,
        id: usize,
        fields: &str,
        pre: &str,
        inits: &str,
        out_elem: &CTy,
        body: &str,
    ) -> String {
        let st = format!("lx_is{id}");
        // 成员列表必须以分号收尾，否则 C 报 "expected ';' at end of declaration list"
        let fields = if fields.trim_end().ends_with(';') {
            fields.to_string()
        } else {
            format!("{fields};")
        };
        let hname = self.ensure_iter(out_elem);
        let o = out_elem.c();
        // 状态结构体要能在函数体里 sizeof，故 typedef 与 next 前置声明进前导区，
        // 定义本身仍交给 mono_bodies（函数体之后）
        // C14：切分模式下定义落在 `*inst` 单元、调用点在用户单元，不能带 static
        let vis = self.vis();
        self.iter_states.push(format!(
            "typedef struct {{ {fields} }} {st};\n\
             {vis}bool {st}_nx(void *p, {o} *out);\n"
        ));
        self.mono_bodies.push(format!(
            "{vis}bool {st}_nx(void *p, {o} *out) {{ {st} *s = ({st} *)p; {body} }}\n"
        ));
        format!(
            "__extension__ ({{ {pre} {st} *_sp{id} = ({st} *)lx_gc_alloc(sizeof({st})); \
             lx_gc_keep(_sp{id}); {inits} {hname} _r{id} = {{ (void *)_sp{id}, &{st}_nx }}; \
             _r{id}; }})"
        )
    }

    /// 序列上的组合子（急切 + `iter` 惰性入口），`Vec<T>` / `&[T]` / `&mut [T]` 共用。
    ///
    /// 三种句柄的字段名都是 `{ data, len }`，所以循环展开可以完全复用，唯一差别是
    /// 源句柄的类型名（`src_ty`）与接收者表达式（`recv`）。切片上的 `map`/`filter`/
    /// `take` 之类**产出 `Vec`** 而不是切片——切片只是借用，没有独立存储可返回。
    /// 命中返回 `Some`；未命中返回 `None`，交给调用方继续分派。
    fn seq_combinator(
        &mut self,
        name: &str,
        args: &[Expr],
        elem: &CTy,
        src_ty: &str,
        recv: &str,
        span: Span,
    ) -> Option<(String, Option<CTy>)> {
        let elem = elem.clone();
        let e = elem.c();
        // 结果向量：filter/take/skip/enumerate/zip/map 都落回 Vec
        let vname = self.ensure_vec(&elem);
        let src = format!("{src_ty} _src{{id}} = {recv};");
        let src = |id: usize| src.replace("{id}", &id.to_string());
        match name {
            "for_each" | "any" | "all" | "filter" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", format!("`{name}` 需要 1 个闭包参数"), span);
                    return Some(("0".into(), Some(CTy::Unit)));
                };
                let cret = if name == "for_each" {
                    CTy::Unit
                } else {
                    CTy::Bool
                };
                let (fc, ft) = self.expr_expect(
                    a,
                    Some(CTy::Closure {
                        params: vec![elem.clone()],
                        ret: Box::new(cret),
                    }),
                );
                self.block_id += 1;
                let id = self.block_id;
                let loop_call = self.closure_call(
                    &format!("_f{id}"),
                    &ft,
                    std::slice::from_ref(&elem),
                    "bool",
                    &[format!("_x{id}")],
                );
                let (pre, inner, post, ret_ty) = match name {
                    "for_each" => (
                        String::new(),
                        format!(" {loop_call};"),
                        "(void)0;".to_string(),
                        Some(CTy::Unit),
                    ),
                    "any" => (
                        "bool _r = false;".into(),
                        format!(" if ({loop_call}) {{ _r = true; break; }}"),
                        "_r;".into(),
                        Some(CTy::Bool),
                    ),
                    "all" => (
                        "bool _r = true;".into(),
                        format!(" if (!{loop_call}) {{ _r = false; break; }}"),
                        "_r;".into(),
                        Some(CTy::Bool),
                    ),
                    _ => (
                        format!("{vname} _out{id} = {vname}_new();"),
                        format!(" if ({loop_call}) {vname}_push(&_out{id}, _x{id});"),
                        format!("_out{id};"),
                        Some(CTy::Vec(Box::new(elem.clone()))),
                    ),
                };
                Some((
                    format!(
                        "__extension__ ({{ lx_closure _f{id} = {fc}; {s} {pre} \
                         for (int64_t _i{id} = 0; _i{id} < _src{id}.len; _i{id} += 1) {{ \
                         {e} _x{id} = (({e} *)_src{id}.data)[_i{id}];{inner} }} {post} }})",
                        s = src(id)
                    ),
                    ret_ty,
                ))
            }
            // map 的元素类型是闭包体的返回类型，不是容器元素类型：
            // 传入的期望 ret 只是占位，字面量生成时会用推断出的真实类型
            "map" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", "`map` 需要 1 个闭包参数", span);
                    return Some(("0".into(), Some(CTy::Vec(Box::new(elem.clone())))));
                };
                let (fc, ft) = self.expr_expect(
                    a,
                    Some(CTy::Closure {
                        params: vec![elem.clone()],
                        ret: Box::new(CTy::Unit),
                    }),
                );
                let out = match &ft {
                    Some(CTy::Closure { ret, .. }) => (**ret).clone(),
                    _ => CTy::Unit,
                };
                let oname = self.ensure_vec(&out);
                self.block_id += 1;
                let id = self.block_id;
                let call = self.closure_call(
                    &format!("_f{id}"),
                    &ft,
                    std::slice::from_ref(&elem),
                    &out.c(),
                    &[format!("_x{id}")],
                );
                Some((
                    format!(
                        "__extension__ ({{ lx_closure _f{id} = {fc}; {s} \
                         {oname} _out{id} = {oname}_new(); \
                         for (int64_t _i{id} = 0; _i{id} < _src{id}.len; _i{id} += 1) {{ \
                         {e} _x{id} = (({e} *)_src{id}.data)[_i{id}]; \
                         {oname}_push(&_out{id}, {call}); }} _out{id}; }})",
                        s = src(id)
                    ),
                    Some(CTy::Vec(Box::new(out))),
                ))
            }
            "take" | "skip" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", format!("`{name}` 需要 1 个数量参数"), span);
                    return Some(("0".into(), Some(CTy::Vec(Box::new(elem.clone())))));
                };
                let (nc, _nt) = self.expr(a);
                self.block_id += 1;
                let id = self.block_id;
                let clamp = format!(
                    "int64_t _n{id} = (int64_t)({nc}); if (_n{id} < 0) _n{id} = 0; \
                     if (_n{id} > _src{id}.len) _n{id} = _src{id}.len;"
                );
                let (lo, hi) = if name == "take" {
                    (format!("0"), format!("_n{id}"))
                } else {
                    (format!("_n{id}"), format!("_src{id}.len"))
                };
                Some((
                    format!(
                        "__extension__ ({{ {s} {clamp} \
                         {vname} _out{id} = {vname}_new(); \
                         for (int64_t _i{id} = {lo}; _i{id} < {hi}; _i{id} += 1) {{ \
                         {vname}_push(&_out{id}, (({e} *)_src{id}.data)[_i{id}]); }} \
                         _out{id}; }})",
                        s = src(id)
                    ),
                    Some(CTy::Vec(Box::new(elem.clone()))),
                ))
            }
            "enumerate" => {
                if !args.is_empty() {
                    self.err("LX0251", "`enumerate` 不接受参数", span);
                }
                // usize 在代码生成里落地成 int64_t（与标量映射表一致）
                let pt = vec![CTy::I64, elem.clone()];
                let pname = self.ensure_tuple(&pt);
                let oname = self.ensure_vec(&CTy::Tuple(pt.clone()));
                self.block_id += 1;
                let id = self.block_id;
                Some((
                    format!(
                        "__extension__ ({{ {s} {oname} _out{id} = {oname}_new(); \
                         for (int64_t _i{id} = 0; _i{id} < _src{id}.len; _i{id} += 1) {{ \
                         {pname} _p{id} = (({pname}){{ .f0 = _i{id}, .f1 = (({e} *)_src{id}.data)[_i{id}] }}); \
                         {oname}_push(&_out{id}, _p{id}); }} _out{id}; }})",
                        s = src(id)
                    ),
                    Some(CTy::Vec(Box::new(CTy::Tuple(pt)))),
                ))
            }
            "zip" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", "`zip` 需要 1 个向量或切片参数", span);
                    return Some(("0".into(), Some(CTy::Unit)));
                };
                let (oc, ot) = self.expr(a);
                // 另一方可以是 Vec，也可以是切片：句柄字段同名，取元素方式一致
                let (other, osrc_ty) = match &ot {
                    Some(CTy::Vec(t)) => ((**t).clone(), format!("lx_vec_{}", self.mangle(t))),
                    Some(CTy::Slice(t)) => ((**t).clone(), format!("lx_slice_{}", self.mangle(t))),
                    _ => {
                        self.err("LX0251", "`zip` 只支持 `Vec` 或切片作为参数", span);
                        return Some(("0".into(), Some(CTy::Unit)));
                    }
                };
                let pt = vec![elem.clone(), other.clone()];
                let pname = self.ensure_tuple(&pt);
                let oname = self.ensure_vec(&CTy::Tuple(pt.clone()));
                let o = other.c();
                self.block_id += 1;
                let id = self.block_id;
                Some((
                    format!(
                        "__extension__ ({{ {s} {osrc_ty} _osrc{id} = {oc}; \
                         int64_t _n{id} = _src{id}.len < _osrc{id}.len ? _src{id}.len : _osrc{id}.len; \
                         {oname} _out{id} = {oname}_new(); \
                         for (int64_t _i{id} = 0; _i{id} < _n{id}; _i{id} += 1) {{ \
                         {pname} _p{id} = (({pname}){{ .f0 = (({e} *)_src{id}.data)[_i{id}], \
                         .f1 = (({o} *)_osrc{id}.data)[_i{id}] }}); \
                         {oname}_push(&_out{id}, _p{id}); }} _out{id}; }})",
                        s = src(id)
                    ),
                    Some(CTy::Vec(Box::new(CTy::Tuple(pt)))),
                ))
            }
            "reduce" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", "`reduce` 需要 1 个闭包参数", span);
                    return Some(("0".into(), Some(CTy::Unit)));
                };
                let params = vec![elem.clone(), elem.clone()];
                let (fc, ft) = self.expr_expect(
                    a,
                    Some(CTy::Closure {
                        params: params.clone(),
                        ret: Box::new(elem.clone()),
                    }),
                );
                let Some(opt) = self.instantiate_enum("Option", &[elem.clone()]) else {
                    self.err("LX0251", "`reduce` 需要内建 `Option`", span);
                    return Some(("0".into(), Some(CTy::Unit)));
                };
                let def = self.enums.get(&opt).cloned();
                let some = def
                    .as_ref()
                    .and_then(|d| d.variants.iter().position(|v| v.name == "Some"))
                    .unwrap_or(0);
                let none = def
                    .as_ref()
                    .and_then(|d| d.variants.iter().position(|v| v.name == "None"))
                    .unwrap_or(1);
                self.block_id += 1;
                let id = self.block_id;
                let call = self.closure_call(
                    &format!("_f{id}"),
                    &ft,
                    &params,
                    &e,
                    &[format!("_acc{id}"), format!("_x{id}")],
                );
                Some((
                    format!(
                        "__extension__ ({{ lx_closure _f{id} = {fc}; {s} \
                         {e} _acc{id}; bool _has{id} = false; \
                         for (int64_t _i{id} = 0; _i{id} < _src{id}.len; _i{id} += 1) {{ \
                         {e} _x{id} = (({e} *)_src{id}.data)[_i{id}]; \
                         if (!_has{id}) {{ _acc{id} = _x{id}; _has{id} = true; }} \
                         else {{ _acc{id} = {call}; }} }} \
                         {opt} _r{id}; if (_has{id}) {{ _r{id}.tag = {some}; _r{id}.u.Some.f0 = _acc{id}; }} \
                         else {{ _r{id}.tag = {none}; }} _r{id}; }})",
                        s = src(id)
                    ),
                    Some(CTy::Named(opt)),
                ))
            }
            "fold" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", "`fold` 需要 2 个参数", span);
                    return Some(("0".into(), Some(CTy::Unit)));
                };
                let (ac, at) = self.expr(a);
                let acc_ty = at.unwrap_or(CTy::I32);
                let ac_c = acc_ty.c();
                let params = vec![acc_ty.clone(), elem.clone()];
                let Some(b2) = args.get(1) else {
                    self.err("LX0251", "`fold` 需要 2 个参数", span);
                    return Some(("0".into(), Some(acc_ty.clone())));
                };
                let (fc, _ft) = self.expr_expect(
                    b2,
                    Some(CTy::Closure {
                        params: params.clone(),
                        ret: Box::new(acc_ty.clone()),
                    }),
                );
                self.block_id += 1;
                let id = self.block_id;
                let loop_call = self.closure_call(
                    &format!("_f{id}"),
                    &Some(CTy::Closure {
                        params: params.clone(),
                        ret: Box::new(acc_ty.clone()),
                    }),
                    &params,
                    &ac_c,
                    &[format!("_acc{id}"), format!("_x{id}")],
                );
                Some((
                    format!(
                        "__extension__ ({{ lx_closure _f{id} = {fc}; {s} {ac_c} _acc{id} = {ac}; \
                         for (int64_t _i{id} = 0; _i{id} < _src{id}.len; _i{id} += 1) {{ \
                         {e} _x{id} = (({e} *)_src{id}.data)[_i{id}]; _acc{id} = {loop_call}; }} \
                         _acc{id}; }})",
                        s = src(id)
                    ),
                    Some(acc_ty),
                ))
            }
            // ---- 可变迭代器入口：`next` 写的是元素地址 ----
            // 元素类型取 `&mut T`，句柄里 `{o} *out` 自然变成 `T **`，
            // `for` 展开成 `T *__x` 后 `*x = …` 就地落回缓冲区，循环代码不用改。
            "iter_mut" => {
                if !args.is_empty() {
                    self.err("LX0251", "`iter_mut` 不接受参数", span);
                }
                self.block_id += 1;
                let id = self.block_id;
                let ref_elem = CTy::Ref(Box::new(elem.clone()), true);
                let hname = self.ensure_iter(&ref_elem);
                let expr = self.iter_state_expr(
                    id,
                    &format!("{src_ty} src; int64_t i;"),
                    &src(id),
                    &format!("_sp{id}->src = _src{id}; _sp{id}->i = 0;"),
                    &ref_elem,
                    &format!(
                        "if (s->i >= s->src.len) return false; \
                         *out = &(({e} *)s->src.data)[s->i]; s->i += 1; return true;"
                    ),
                );
                Some((expr, Some(CTy::Named(hname))))
            }
            // ---- B9.2b：惰性迭代器入口 ----
            "iter" => {
                if !args.is_empty() {
                    self.err("LX0251", "`iter` 不接受参数", span);
                }
                self.block_id += 1;
                let id = self.block_id;
                let hname = self.ensure_iter(&elem);
                let expr = self.iter_state_expr(
                    id,
                    &format!("{src_ty} src; int64_t i;"),
                    &src(id),
                    &format!("_sp{id}->src = _src{id}; _sp{id}->i = 0;"),
                    &elem,
                    &format!(
                        "if (s->i >= s->src.len) return false; \
                         *out = (({e} *)s->src.data)[s->i]; s->i += 1; return true;"
                    ),
                );
                Some((expr, Some(CTy::Named(hname))))
            }
            _ => None,
        }
    }

    fn ensure_vec(&mut self, elem: &CTy) -> String {
        let name = format!("lx_vec_{}", self.mangle(elem));
        if self.vecs.insert(name.clone()) {
            self.vec_order.push(elem.clone());
        }
        name
    }

    /// 登记一个哈希表实例（Set 走 (k, Bool)），返回 C 句柄名
    /// 生成一次闭包调用：`((ret(*)(void*, params…))fvar.fn)(fvar.env, args…)`。
    /// `ft` 为闭包表达式的推导类型；不可用时回退到 `fallback_params`/`fallback_ret`。
    /// 把一个实参表达式落成「闭包值」：裸函数名（`bump`）要包成
    /// `((lx_closure){ .fn = &lx_bump, .env = NULL })`（泛型函数先过 thunk），
    /// 其余（闭包字面量、持有闭包的变量）原样用。
    fn closure_arg_value(&mut self, a: &Expr, x: String) -> String {
        if let ExprKind::Path(p) = &a.kind {
            if p.len() == 1
                && !self.env.contains_key(&p[0])
                && !self.cap_map.contains_key(&p[0])
                && self.fns.contains_key(&p[0])
            {
                return self.fn_closure_thunk(&p[0]).unwrap_or_else(|| {
                    format!("((lx_closure){{ .fn = (void*)&lx_{}, .env = NULL }})", p[0])
                });
            }
        }
        x
    }

    fn closure_call(
        &self,
        fvar: &str,
        ft: &Option<CTy>,
        fallback_params: &[CTy],
        fallback_ret: &str,
        args: &[String],
    ) -> String {
        let (rc, pcs) = match ft {
            Some(CTy::Closure { params, ret }) => (ret.c(), params.clone()),
            _ => (fallback_ret.to_string(), fallback_params.to_vec()),
        };
        let mut cp = vec!["void*".to_string()];
        for p in &pcs {
            cp.push(p.c());
        }
        // 外层再包一层括号：这个结果可能直接进 `if (…)` / `while (…)`，
        // 少了它 `((T (*)(…))f.fn)(…)` 会被解析成两块
        let mut s = format!("((({} (*)({})){fvar}.fn)({fvar}.env", rc, cp.join(", "));
        for a in args {
            s.push_str(", ");
            s.push_str(a);
        }
        s.push_str("))");
        s
    }

    fn ensure_map(&mut self, k: &CTy, v: &CTy) -> String {
        let name = format!("lx_map_{}_{}", self.mangle(k), self.mangle(v));
        if self.maps.insert(name.clone()) {
            self.map_order.push((k.clone(), v.clone()));
        }
        name
    }

    /// 为某个键类型生成一次性哈希/相等 helper（按 mangle 去重）。
    /// 只覆盖整数 / bool / char / str；其它键类型在语义层前不会走到这里。
    fn emit_key_helpers(&mut self, k: &CTy) {
        let mk = mangle_ty(k);
        if !self.key_helpers.insert(mk.clone()) {
            return;
        }
        let kc = k.c();
        // 具名键类型（Map/Set 键设计 v1 §3）：哈希与相等都转调用户的方法
        // （`impl Hash` / `impl Eq`）。方法定义在后面的函数体段，这里先发原型——
        // C99 不允许隐式声明。
        if let CTy::Named(n) = k {
            self.emit_named_key_helpers(n, &mk, &kc);
            return;
        }
        let tpl: &str = if matches!(k, CTy::Str) {
            r#"
static uint64_t lx_hash___MK__(lx_str s) {
    return lx_str_hash_seeded(s, LX_HASH_SEED);
}
static int lx_eq___MK__(lx_str a, lx_str b) { return lx_str_eq(a, b); }
"#
        } else if matches!(k, CTy::F64) {
            // 浮点按位混合（设计稿 §12-3）：截断成整数会让 1.5 与 1.0 同桶。
            r#"
static uint64_t lx_hash___MK__(__KC__ k) {
    return lx_mix64(LX_HASH_SEED ^ lx_f64_bits(k));
}
static int lx_eq___MK__(__KC__ a, __KC__ b) { return a == b; }
"#
        } else {
            r#"
static uint64_t lx_hash___MK__(__KC__ k) {
    return lx_mix64(LX_HASH_SEED ^ (uint64_t)(k));
}
static int lx_eq___MK__(__KC__ a, __KC__ b) { return a == b; }
"#
        };
        let code = tpl.replace("__MK__", &mk).replace("__KC__", &kc);
        self.out.push_str(&code);
    }

    /// 具名键类型（struct / enum）的哈希与相等 helper。
    ///
    /// 哈希转调用户的 `impl Hash`（`T_hash`），相等转调 `impl Eq`（`T_eq`）；
    /// 只有 `impl Ord` 时相等走 `lx_ord_<T>` 判零（总序蕴含等价）。
    /// 方法体在后面的函数体段，这里先发原型——C99 不允许隐式声明。
    fn emit_named_key_helpers(&mut self, n: &str, mk: &str, kc: &str) {
        let Some(hash_sig) = self
            .methods
            .get(&(n.to_string(), "hash".to_string()))
            .cloned()
        else {
            // 语义层已经报过 LX0313（缺 Hash），这里兜底免得生成非法 C。
            self.err(
                "LX0250",
                format!("`{n}` 没有 `hash` 方法，不能当 `Map`/`Set` 的键"),
                Span::default(),
            );
            return;
        };
        let eq_sig = self
            .methods
            .get(&(n.to_string(), "eq".to_string()))
            .cloned();
        let vis = self.vis();
        let hash_proto = format!(
            "{}{} {}_hash({});",
            vis,
            hash_sig.ret.c(),
            hash_sig.sym,
            method_params(&hash_sig.self_ty, &hash_sig)
        );
        let hash_self = if matches!(hash_sig.self_kind, SelfKind::Value) {
            "k".to_string()
        } else {
            "&k".to_string()
        };
        let mut code = format!(
            "{}\nstatic uint64_t lx_hash_{mk}({kc} k) {{ return {}_hash({}, LX_HASH_SEED); }}\n",
            hash_proto, hash_sig.sym, hash_self
        );
        match eq_sig {
            Some(eq_sig) => {
                let eq_proto = format!(
                    "{}{} {}_eq({});",
                    vis,
                    eq_sig.ret.c(),
                    eq_sig.sym,
                    method_params(&eq_sig.self_ty, &eq_sig)
                );
                let eq_self = if matches!(eq_sig.self_kind, SelfKind::Value) {
                    "a".to_string()
                } else {
                    "&a".to_string()
                };
                let eq_other = match eq_sig.params.first() {
                    Some(CTy::Ref(..)) => "&b".to_string(),
                    Some(want) => coerce(&Some(CTy::Named(n.to_string())), want, "b".to_string()),
                    None => "b".to_string(),
                };
                code.push_str(&format!(
                    "{}\nstatic int lx_eq_{mk}({kc} a, {kc} b) {{ return {}_eq({}, {}); }}\n",
                    eq_proto, eq_sig.sym, eq_self, eq_other
                ));
            }
            None => {
                if !self.ord_types.contains(n) {
                    self.err(
                        "LX0250",
                        format!("`{n}` 没有 `eq` 方法，不能当 `Map`/`Set` 的键"),
                        Span::default(),
                    );
                    return;
                }
                code.push_str(&format!(
                    "static int lx_eq_{mk}({kc} a, {kc} b) {{ return (lx_ord_{n}(&a, &b) == 0); }}\n"
                ));
            }
        }
        self.out.push_str(&code);
    }

    /// 生成一个 (K,V) 哈希表的 typedef 与全部运行期函数（Map/Set 共用）。
    fn emit_map_runtime(&mut self, k: &CTy, v: &CTy) {
        let mk = mangle_ty(k);
        let mv = mangle_ty(v);
        let name = format!("lx_map_{mk}_{mv}");
        let tpl = r#"
typedef struct __N__ { __KC__ *keys; __VC__ *vals; unsigned char *st; __KC__ *ord; int64_t ordlen; int64_t ordcap; int64_t len; int64_t filled; int64_t cap; } __N__;
static __N__ __N___new(void) { __N__ m; m.keys = 0; m.vals = 0; m.st = 0; m.ord = 0; m.ordlen = 0; m.ordcap = 0; m.len = 0; m.filled = 0; m.cap = 0; return m; }
/* §4.5：插入序账本，析构按逆插入序进行；表扩容只重排槽位，不影响这里的键序 */
static void __N___ord_push(__N__ *m, __KC__ k) {
    if (m->ordlen == m->ordcap) {
        int64_t nc = m->ordcap ? m->ordcap * 2 : 8;
        __KC__ *no = (__KC__ *)lx_gc_new((size_t)nc * sizeof(__KC__));
        if (!no) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
        for (int64_t i = 0; i < m->ordlen; i += 1) no[i] = m->ord[i];
        m->ord = no; m->ordcap = nc;
    }
    m->ord[m->ordlen] = k;
    m->ordlen += 1;
}
static void __N___ord_remove(__N__ *m, __KC__ k) {
    for (int64_t i = 0; i < m->ordlen; i += 1) {
        if (__EQ__(m->ord[i], k)) { m->ord[i] = m->ord[m->ordlen - 1]; m->ordlen -= 1; return; }
    }
}
static int64_t __N___slot(const __N__ *m, __KC__ k, int *found) {
    int64_t mask = m->cap - 1;
    int64_t i = (int64_t)(__HH__(k) & (uint64_t)mask);
    int64_t tomb = -1;
    for (;;) {
        int s = m->st[i];
        if (s == 1) { if (__EQ__(m->keys[i], k)) { *found = 1; return i; } }
        else if (s == 2) { if (tomb < 0) tomb = i; }
        else { *found = 0; return tomb >= 0 ? tomb : i; }
        i = (i + 1) & mask;
    }
}
static void __N___grow(__N__ *m) {
    int64_t nc = m->cap ? m->cap * 2 : 8;
    __KC__ *nk = (__KC__ *)lx_gc_new((size_t)nc * sizeof(__KC__));
    __VC__ *nv = (__VC__ *)lx_gc_new((size_t)nc * sizeof(__VC__));
    unsigned char *ns = (unsigned char *)lx_gc_new((size_t)nc);
    if (!nk || !nv || !ns) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    int64_t oldcap = m->cap; __KC__ *ok = m->keys; __VC__ *ov = m->vals; unsigned char *os = m->st;
    m->keys = nk; m->vals = nv; m->st = ns; m->cap = nc;
    int64_t filled = 0;
    if (oldcap > 0) {
        int64_t mask = nc - 1;
        for (int64_t j = 0; j < oldcap; j += 1) {
            if (os[j] == 1) {
                int64_t i = (int64_t)(__HH__(ok[j]) & (uint64_t)mask);
                while (ns[i] == 1) i = (i + 1) & mask;
                ns[i] = 1; nk[i] = ok[j]; nv[i] = ov[j]; filled += 1;
            }
        }
        /* 托管模式下旧表不 free：还被句柄副本或视图引用的，二分索引会把
           它们标成存活；没人引用的留给下一轮回收。GC 关闭时行为同修前。 */
        if (!LX_GC_ON) { free(ok); free(ov); free(os); }
    }
    m->filled = filled;
}
static int __N___insert(__N__ *m, __KC__ k, __VC__ v) {
    if (m->cap == 0) __N___grow(m);
    if ((m->filled + 1) * 4 >= m->cap * 3) __N___grow(m);
    int found = 0;
    int64_t i = __N___slot(m, k, &found);
    if (m->st[i] == 0) m->filled += 1;
    m->st[i] = 1; m->keys[i] = k; m->vals[i] = v;
    if (!found) { m->len += 1; __N___ord_push(m, k); }
    return found ? 0 : 1;
}
static __VC__ __N___get_or(const __N__ *m, __KC__ k, __VC__ d) {
    if (m->cap == 0) return d;
    int found = 0; int64_t i = __N___slot(m, k, &found);
    return found ? m->vals[i] : d;
}
static int __N___contains(const __N__ *m, __KC__ k) {
    if (m->cap == 0) return 0;
    int found = 0; __N___slot(m, k, &found); return found;
}
static int __N___remove(__N__ *m, __KC__ k) {
    if (m->cap == 0) return 0;
    int found = 0; int64_t i = __N___slot(m, k, &found);
    if (!found) return 0;
    m->st[i] = 2; m->len -= 1;
    __N___ord_remove(m, k);
    return 1;
}
static int64_t __N___len(const __N__ *m) { return m->len; }
static void __N___clear(__N__ *m) {
    if (!LX_GC_ON) { free(m->keys); free(m->vals); free(m->st); free(m->ord); }
    m->keys = 0; m->vals = 0; m->st = 0; m->ord = 0; m->ordlen = 0; m->ordcap = 0;
    m->len = 0; m->filled = 0; m->cap = 0;
}
"#;
        let code = tpl
            .replace("__N__", &name)
            .replace("__KC__", &k.c())
            .replace("__VC__", &v.c())
            .replace("__HH__", &format!("lx_hash_{mk}"))
            .replace("__EQ__", &format!("lx_eq_{mk}"));
        self.out.push_str(&code);
    }

    fn mangle(&self, t: &CTy) -> String {
        mangle_ty(t)
    }

    /// 把一个 `struct Pair<T>` 按具体类型实参生成独立 typedef
    fn instantiate_struct(&mut self, base: &str, args: &[CTy]) -> Option<String> {
        let g = self.generic_structs.get(base)?.clone();
        if g.generics.len() != args.len() {
            self.err(
                "LX0250",
                format!(
                    "泛型 struct `{base}` 需要 {} 个类型实参，实际 {}",
                    g.generics.len(),
                    args.len()
                ),
                g.span,
            );
            return None;
        }
        let cname = impl_key_fingerprint(base, args);
        if self.structs.contains_key(&cname) {
            return Some(cname);
        }
        let map: HashMap<String, CTy> = g
            .generics
            .iter()
            .map(|p| p.name.clone())
            .zip(args.iter().cloned())
            .collect();
        let saved = std::mem::replace(&mut self.subst, map);
        let mut fields = Vec::new();
        let mut ok = true;
        for f in &g.fields {
            match self.cty_of(&f.ty) {
                Some(t) => fields.push((f.name.clone(), t)),
                None => {
                    self.err(
                        "LX0250",
                        format!("泛型 struct `{base}` 的字段 `{}` 无法落到 C 类型", f.name),
                        g.span,
                    );
                    ok = false;
                    break;
                }
            }
        }
        self.subst = saved;
        if !ok {
            return None;
        }
        self.structs.insert(cname.clone(), fields);
        self.inst_args.insert(cname.clone(), args.to_vec());
        self.inst_base.insert(cname.clone(), base.to_string());
        self.struct_order.push(cname.clone());
        Some(cname)
    }

    /// 为某次方法调用实例化泛型方法（目标类型实参 + 方法自身实参）
    /// 把普通函数（签名不带 `void*`）包成 `lx_closure` 可调用的 thunk
    fn fn_closure_thunk(&mut self, name: &str) -> Option<String> {
        let sig = self.fns.get(name)?.clone();
        let id = format!("lx_fnwrap{}", self.lambda_id);
        self.lambda_id += 1;
        let mut params = vec!["void *_env".to_string()];
        let mut args = Vec::new();
        for (i, t) in sig.params.iter().enumerate() {
            params.push(format!("{} a{i}", t.c()));
            args.push(format!("a{i}"));
        }
        let call = format!("lx_{name}({})", args.join(", "));
        let body = if sig.ret == CTy::Unit {
            format!("    {call};\n")
        } else {
            format!("    return {call};\n")
        };
        self.push_lambda(
            id.clone(),
            format!("{} {id}({})", sig.ret.c(), params.join(", ")),
            body,
        );
        Some(format!(
            "((lx_closure){{ .fn = (void*)&{id}, .env = NULL }})"
        ))
    }

    /// 实参落在闭包形参上、而实参是普通函数名时，需要包一层带 `void *env` 的 thunk；
    /// 否则 C 侧会把 `int32_t (int32_t)` 直接塞进 `lx_closure`。其余情况走常规 coerce。
    fn closure_arg(&mut self, a: &Expr, x: String, at: &Option<CTy>, want: &CTy) -> String {
        if matches!(want, CTy::Closure { .. }) {
            if let ExprKind::Path(p) = &a.kind {
                if p.len() == 1
                    && !self.env.contains_key(&p[0])
                    && !self.cap_map.contains_key(&p[0])
                    && self.fns.contains_key(&p[0])
                {
                    if let Some(thunk) = self.fn_closure_thunk(&p[0]) {
                        return thunk;
                    }
                }
            }
        }
        coerce(at, want, x)
    }

    fn instantiate_generic_method(
        &mut self,
        ty: &str,
        name: &str,
        args: &[Expr],
        span: Span,
    ) -> Option<String> {
        let Some(base) = self.inst_base.get(ty).cloned() else {
            // 普通 impl 目标（`impl Holder`）：目标没有类型参数，
            // 方法自己的泛型参数只能从实参推断
            let (self_cty, f) = self
                .generic_methods_plain
                .get(&(ty.to_string(), name.to_string()))?
                .clone();
            let self_ty = self_cty.c();
            // 内建目标（`impl str { fn tag<U>(..) }`）的 C 符号是 `lx_impl_str_*`，
            // 与声明侧的 `impl_target_parts` 同名；普通目标符号就是类型名
            let sym_base = if builtin_impl_key_cty(&self_cty).is_some() {
                format!("lx_impl_{ty}")
            } else {
                ty.to_string()
            };
            return self.instantiate_with_own(
                ty,
                &sym_base,
                &self_ty,
                &self_cty,
                &f,
                HashMap::new(),
                args,
                span,
            );
        };
        // Impl 键设计 v1 §5.2：先查具体实例指纹键（`impl Pair<i32>` 的专属方法体），
        // 未命中回落裸名键（`impl<T> Pair<T>` 的泛型方法体）。具体实例的 gens 已置空，
        // `iargs` 不再替换签名——签名在注册期已按实参保存在 `methods` 表里。
        let (tgens, f) = self
            .generic_methods
            .get(&(ty.to_string(), name.to_string()))
            .or_else(|| self.generic_methods.get(&(base, name.to_string())))?
            .clone();
        let iargs = self.inst_args.get(ty).cloned().unwrap_or_default();
        let map: HashMap<String, CTy> = tgens.iter().cloned().zip(iargs).collect();
        self.instantiate_with_own(ty, ty, ty, &CTy::Named(ty.to_string()), &f, map, args, span)
    }

    /// 方法自带泛型参数时的公共尾巴：先从实参推断 `f.generics` 的具体类型，
    /// 把推断结果 mangle 进前缀，再按 `(前缀, 接收者) `单态化出一个方法。
    ///
    /// `prefix_base` 是前缀里已经确定的部分——泛型 impl 目标是接收者类型名，
    /// 内建容器是 `Vec__i32`，普通目标是 `Holder`；`self_cty` 是接收者在 C 里的真实类型
    /// （`str` 这类内建目标是 `CTy::Str`，不是 `Named`）。
    #[allow(clippy::too_many_arguments)]
    fn instantiate_with_own(
        &mut self,
        prefix_base: &str,
        sym_base: &str,
        self_ty: &str,
        self_cty: &CTy,
        f: &FnDecl,
        map: HashMap<String, CTy>,
        args: &[Expr],
        span: Span,
    ) -> Option<String> {
        let mut map = map;
        let own: Vec<String> = f.generics.iter().map(|g| g.name.clone()).collect();
        if own.is_empty() {
            self.instantiate_method_cty(
                prefix_base,
                sym_base,
                self_ty.to_string(),
                self_cty.clone(),
                f,
                map,
            );
            return Some(prefix_base.to_string());
        }
        let mut arg_tys: Vec<Option<CTy>> = args.iter().map(|a| self.peek_ty(a)).collect();
        let decl_params: Vec<&Type> = f
            .params
            .iter()
            .filter(|p| p.self_kind.is_none())
            .filter_map(|p| p.ty.as_ref())
            .collect();
        // 闭包字面量：按声明形参（`fn(T): U`）绑定参数类型，再窥探体类型得到 U
        for (i, a) in args.iter().enumerate() {
            if arg_tys[i].is_some() {
                continue;
            }
            let ExprKind::Closure { params, body, .. } = &a.kind else {
                continue;
            };
            let Some(Type::Fn { params: tys, .. }) = decl_params.get(i) else {
                continue;
            };
            let saved_subst = std::mem::replace(&mut self.subst, map.clone());
            let mut ptys = Vec::new();
            for t in tys {
                match self.cty_of(t) {
                    Some(c) => ptys.push(c),
                    None => {
                        ptys.clear();
                        break;
                    }
                }
            }
            self.subst = saved_subst;
            if ptys.len() != params.len() {
                continue;
            }
            let saved_env = self.env.clone();
            for (p, t) in params.iter().zip(ptys.iter()) {
                if let Some(n) = &p.name {
                    self.env.insert(n.clone(), t.clone());
                }
            }
            let rt = match body {
                ClosureBody::Expr(e) => self.peek_ty(e),
                ClosureBody::Block(b) => self.peek_block_tail(b),
            };
            self.env = saved_env;
            if let Some(rt) = rt {
                arg_tys[i] = Some(CTy::Closure {
                    params: ptys,
                    ret: Box::new(rt),
                });
            }
        }
        for (pt, at) in decl_params.iter().zip(arg_tys.iter()) {
            if let Some(at) = at {
                self.unify_type(pt, at, &own, &mut map);
            }
        }
        let mut prefix = prefix_base.to_string();
        let mut sym = sym_base.to_string();
        for g in &own {
            match map.get(g) {
                Some(t) => {
                    let m = self.mangle(t);
                    prefix.push_str("__");
                    prefix.push_str(&m);
                    sym.push_str("__");
                    sym.push_str(&m);
                }
                None => {
                    self.err(
                        "LX0250",
                        format!("无法从实参推断方法 `{}` 的泛型参数 `{g}`", f.name),
                        span,
                    );
                    return None;
                }
            }
        }
        self.instantiate_method_cty(&prefix, &sym, self_ty.to_string(), self_cty.clone(), f, map);
        Some(prefix)
    }

    /// 内建容器（`Vec`/`Map`/`Set`）的 impl 方法：接收者的 C 类型不是 `CTy::Named`，
    /// 要原样传进来，方法体里的 `self[i]` / `self.len()` 才能落到容器分支。
    fn instantiate_method_cty(
        &mut self,
        prefix: &str,
        sym: &str,
        self_ty: String,
        self_cty: CTy,
        f: &FnDecl,
        map: HashMap<String, CTy>,
    ) {
        if self
            .methods
            .contains_key(&(prefix.to_string(), f.name.clone()))
        {
            return;
        }
        let saved_subst = std::mem::replace(&mut self.subst, map);
        let saved_env = std::mem::take(&mut self.env);
        let saved_ret = self.ret.clone();
        let saved_depth = self.depth;

        let mut self_kind = f
            .params
            .iter()
            .find_map(|p| p.self_kind)
            .unwrap_or(SelfKind::Static);
        // 内建标量（str/char/bool/整数/浮点）的接收者是值：它们是 C 里的标量/可复制视图，
        // C 里也不能对右值取地址。这条与声明阶段的 `builtin_self` 判断口径一致。
        //
        // 内建容器（Vec/Map/Set）不在此列：句柄本身是 `{ 指针, len, cap }` 结构体，
        // `len`/`cap` 就在句柄里，按值传副本会让方法体里的写入落在副本上（`&mut self`
        // 静默失效、扩容后调用方还拿着旧指针）。所以容器的 `&self` / `&mut self`
        // 按声明走指针，正好对上运行期函数的 `const T*` / `T*` 形参。
        if builtin_impl_key_cty(&self_cty).is_some() && !matches!(self_kind, SelfKind::Static) {
            self_kind = SelfKind::Value;
        }
        let mut params = Vec::new();
        let mut ok = true;
        for p in &f.params {
            if p.self_kind.is_some() {
                continue;
            }
            match p.ty.as_ref().and_then(|t| self.cty_of(t)) {
                Some(t) => params.push(t),
                None => {
                    self.err(
                        "LX0250",
                        format!("泛型方法 `{}.{}` 的参数类型无法落到 C 类型", prefix, f.name),
                        f.span,
                    );
                    ok = false;
                    break;
                }
            }
        }
        let ret = match &f.ret {
            Some(t) => self.cty_of(t).unwrap_or(CTy::Unit),
            None => CTy::Unit,
        };
        if ok {
            self.methods.insert(
                (prefix.to_string(), f.name.clone()),
                MethodSig {
                    self_ty: self_ty.clone(),
                    sym: sym.to_string(),
                    decl: f.span.start,
                    self_kind,
                    params,
                    ret,
                },
            );
            let saved_unit = std::mem::replace(&mut self.cur_unit, "*inst".to_string());
            let body = self.gen_method(prefix, sym, &self_cty, f);
            self.cur_unit = saved_unit;
            self.mono_bodies.push(body);
        }

        self.subst = saved_subst;
        self.env = saved_env;
        self.ret = saved_ret;
        self.depth = saved_depth;
    }

    /// `impl Vec<T> { … }` / `impl Map<K,V> { … }` / `impl Set<T> { … }`（S5）：
    /// 接收者已经带具体类型实参，按它实例化一份方法即可。
    fn instantiate_container_method(
        &mut self,
        recv: &CTy,
        name: &str,
        args: &[Expr],
        span: Span,
    ) -> Option<(String, MethodSig)> {
        // `Set<T>` 在代码生成里没有自己的 CTy——它就是「值恒为 bool 的 Map」。
        // 所以先看名字有没有注册成 `impl Set<T>` 的方法，有就按 Set 单态化
        // （前缀 `Set__<T>`），否则照旧按 Map 走。
        let is_set = matches!(recv, CTy::Map(_, v) if **v == CTy::Bool)
            && self
                .generic_methods
                .contains_key(&("Set".to_string(), name.to_string()));
        let (base, iargs): (&str, Vec<CTy>) = match recv {
            CTy::Vec(e) => ("Vec", vec![(**e).clone()]),
            CTy::Map(k, v) if is_set => ("Set", vec![(**k).clone()]),
            CTy::Map(k, v) => ("Map", vec![(**k).clone(), (**v).clone()]),
            _ => return None,
        };
        // 指纹键：与 `instantiate_struct` 的 cname 同构（`Vec__s` / `Map__i64__b`）。
        let fp = impl_key_fingerprint(base, &iargs);
        // Impl 键设计 v1 §5.2：先查具体实例（`impl Vec<i32>` / `impl Vec<str>`），
        // 未命中回落裸名（`impl<T> Vec<T>`）。具体实例的 gens 已置空，签名在注册期
        // 已按实参落好，不能再做 tgens.zip(iargs) 替换。
        let (tgens, f) = if let Some(found) = self
            .generic_methods
            .get(&(fp.clone(), name.to_string()))
            .cloned()
        {
            found
        } else {
            let found = self
                .generic_methods
                .get(&(base.to_string(), name.to_string()))?
                .clone();
            if found.0.len() != iargs.len() {
                self.err(
                    "LX0250",
                    format!(
                        "`impl {base}` 需要 {} 个类型参数，实际是 {}",
                        found.0.len(),
                        iargs.len()
                    ),
                    span,
                );
                return None;
            }
            found
        };
        let prefix = fp;
        let map: HashMap<String, CTy> = tgens.iter().cloned().zip(iargs.iter().cloned()).collect();
        // 方法自带泛型参数（`impl<T: Ord> Vec<T> { fn sort_by_key<K: Ord>(..) }`）：
        // 元素类型先定 `Vec__i32`，方法自己的泛型再从实参推断、拼在后面
        let prefix =
            self.instantiate_with_own(&prefix, &prefix, &recv.c(), recv, &f, map, args, span)?;
        self.methods
            .get(&(prefix.clone(), name.to_string()))
            .cloned()
            .map(|sig| (prefix, sig))
    }

    /// 生成一次用户方法调用（内建容器与具名类型共用）
    #[allow(clippy::too_many_arguments)]
    fn emit_method_call(
        &mut self,
        prefix: &str,
        name: &str,
        sig: &MethodSig,
        ty: &CTy,
        base: &Expr,
        b: &str,
        base_ref: bool,
        args: &[Expr],
    ) -> String {
        let tyname = ty.c();
        let recv = if matches!(sig.self_kind, SelfKind::Value) {
            // §7.2：按值接收者把整个值搬进方法，释放责任随之转移；
            // 调用点必须把它记为已移出，否则方法出口与这里各释放一次
            if let Some((root, path)) = place_root(base) {
                self.mark_field_moved(&root, path);
            }
            b.to_string()
        } else if base_ref {
            // 接收者本身就是引用（`&mut self` 里再调 `&self` 方法），`b` 已经是指针
            b.to_string()
        } else if is_place_expr(base) {
            format!("&{b}")
        } else {
            // C 不能对右值取地址；用复合字面量数组造一个左值再取址
            format!("&(({tyname}[]){{ {b} }})[0]")
        };
        let mut out = format!("{prefix}_{name}({recv}");
        for (i, a) in args.iter().enumerate() {
            let want = sig.params.get(i).cloned().unwrap_or(CTy::I32);
            let (x, at) = self.expr_expect(a, Some(want.clone()));
            out.push_str(", ");
            let x = match (&want, &a.kind) {
                (CTy::Closure { .. }, ExprKind::Path(p))
                    if p.len() == 1
                        && !self.env.contains_key(&p[0])
                        && !self.cap_map.contains_key(&p[0])
                        && self.fns.contains_key(&p[0]) =>
                {
                    self.fn_closure_thunk(&p[0]).unwrap_or_else(|| {
                        format!("((lx_closure){{ .fn = (void*)&lx_{}, .env = NULL }})", p[0])
                    })
                }
                _ => coerce(&at, &want, x),
            };
            out.push_str(&x);
        }
        out.push(')');
        out
    }

    fn instantiate_enum(&mut self, base: &str, args: &[CTy]) -> Option<String> {
        let g = self.generic_enums.get(base)?.clone();
        if g.generics.len() != args.len() {
            self.err(
                "LX0250",
                format!(
                    "泛型 enum `{base}` 需要 {} 个类型实参，实际 {}",
                    g.generics.len(),
                    args.len()
                ),
                g.span,
            );
            return None;
        }
        let mut cname = sanitize(base);
        for a in args {
            cname.push_str("__");
            cname.push_str(&self.mangle(a));
        }
        if self.enums.contains_key(&cname) {
            return Some(cname);
        }
        let map: HashMap<String, CTy> = g
            .generics
            .iter()
            .map(|p| p.name.clone())
            .zip(args.iter().cloned())
            .collect();
        let saved = std::mem::replace(&mut self.subst, map);
        let mut variants = Vec::new();
        let mut ok = true;
        for v in &g.variants {
            let mut tuple = Vec::new();
            let mut named = Vec::new();
            match &v.fields {
                VariantFields::Unit => {}
                VariantFields::Tuple(ts) => {
                    for t in ts {
                        match self.cty_of(t) {
                            Some(c) => tuple.push(c),
                            None => {
                                self.err(
                                    "LX0250",
                                    format!(
                                        "泛型 enum `{base}` 的变体 `{}` 载荷无法落到 C 类型",
                                        v.name
                                    ),
                                    g.span,
                                );
                                ok = false;
                                break;
                            }
                        }
                    }
                }
                VariantFields::Struct(fs) => {
                    for f in fs {
                        match self.cty_of(&f.ty) {
                            Some(c) => named.push((f.name.clone(), c)),
                            None => {
                                self.err(
                                    "LX0250",
                                    format!(
                                        "泛型 enum `{base}` 的变体 `{}` 字段无法落到 C 类型",
                                        v.name
                                    ),
                                    g.span,
                                );
                                ok = false;
                                break;
                            }
                        }
                    }
                }
            }
            if !ok {
                break;
            }
            variants.push(VariantDef {
                name: v.name.clone(),
                tuple,
                named,
            });
        }
        self.subst = saved;
        if !ok {
            return None;
        }
        self.enums.insert(cname.clone(), EnumDef { variants });
        self.inst_args.insert(cname.clone(), args.to_vec());
        self.inst_base.insert(cname.clone(), base.to_string());
        self.enum_order.push(cname.clone());
        Some(cname)
    }

    /// 把声明里的 `T` 和实参类型对上；v0 只做参数位置的一层/嵌套推断
    fn unify_type(&self, t: &Type, a: &CTy, generics: &[String], map: &mut HashMap<String, CTy>) {
        match (t, a) {
            (Type::Path { path, args }, _)
                if args.is_empty() && path.len() == 1 && generics.iter().any(|g| *g == path[0]) =>
            {
                map.entry(path[0].clone()).or_insert_with(|| a.clone());
            }
            (Type::Path { path, args: targs }, CTy::Named(cname))
                if !targs.is_empty() && path.len() == 1 =>
            {
                if let Some(inst) = self.inst_args.get(cname) {
                    for (t, a) in targs.iter().zip(inst.iter()) {
                        self.unify_type(t, a, generics, map);
                    }
                }
            }
            (Type::Ref { inner, .. }, CTy::Ref(ai, _)) => {
                self.unify_type(inner, ai, generics, map);
            }
            (Type::Array { elem, .. }, CTy::Array(e, _)) => {
                self.unify_type(elem, e, generics, map);
            }
            (Type::Fn { params, ret, .. }, CTy::Closure { params: ps, ret: r }) => {
                for (pt, at) in params.iter().zip(ps) {
                    self.unify_type(pt, at, generics, map);
                }
                if let Some(rt) = ret {
                    self.unify_type(rt, r, generics, map);
                }
            }
            _ => {}
        }
    }

    fn infer_generic(&self, f: &FnDecl, arg_tys: &[Option<CTy>]) -> HashMap<String, CTy> {
        let gens: Vec<String> = f.generics.iter().map(|g| g.name.clone()).collect();
        let mut map = HashMap::new();
        for (i, p) in f.params.iter().enumerate() {
            let Some(pt) = p.ty.as_ref() else { continue };
            let Some(Some(at)) = arg_tys.get(i) else {
                continue;
            };
            self.unify_type(pt, at, &gens, &mut map);
        }
        map
    }

    /// 首次见到某个具体类型组合时生成一份特化函数，返回调用名
    fn instantiate_generic(
        &mut self,
        name: &str,
        map: &HashMap<String, CTy>,
        span: Span,
    ) -> Option<String> {
        let Some(f) = self.generic_fns.get(name).cloned() else {
            return None;
        };
        for g in &f.generics {
            if !map.contains_key(&g.name) {
                self.err(
                    "LX0250",
                    format!(
                        "无法从实参推断泛型参数 `{}`（v0 单态化需要参数可推断）",
                        g.name
                    ),
                    span,
                );
                return None;
            }
        }
        let mut cname = name.to_string();
        for g in &f.generics {
            cname.push_str("__");
            cname.push_str(&self.mangle(&map[&g.name]));
        }
        if self.instantiated.contains(&cname) {
            return Some(cname);
        }
        let saved = std::mem::replace(&mut self.subst, map.clone());
        let mut params = Vec::new();
        let mut ok = true;
        for p in &f.params {
            match p.ty.as_ref().and_then(|t| self.cty_of(t)) {
                Some(t) => params.push(t),
                None => {
                    self.err(
                        "LX0250",
                        format!("泛型实例 `{cname}` 的参数类型无法落到 C 类型"),
                        span,
                    );
                    ok = false;
                    break;
                }
            }
        }
        let ret = match &f.ret {
            Some(t) => match self.cty_of(t) {
                Some(c) => c,
                None => {
                    self.err(
                        "LX0250",
                        format!("泛型实例 `{cname}` 的返回类型无法落到 C 类型"),
                        span,
                    );
                    ok = false;
                    CTy::Unit
                }
            },
            None => CTy::Unit,
        };
        if !ok {
            self.subst = saved;
            return None;
        }
        let sig = FnSig { params, ret };
        self.instantiated.insert(cname.clone());
        self.fns.insert(cname.clone(), sig.clone());
        self.fn_order.push(cname.clone());
        // 实例不属于任何源码模块：里面的闭包 / 任务体定义跟实例体一起进 `*inst`
        let saved_unit = std::mem::replace(&mut self.cur_unit, "*inst".to_string());
        let body = self.gen_fn_named(&cname, &f, &sig);
        self.cur_unit = saved_unit;
        self.mono_bodies.push(body);
        self.subst = saved;
        Some(cname)
    }

    /// 被捕获变量的堆单元声明：数组用 `T (*cell)[n]`，其余 `T *cell`。
    ///
    /// ④ §5.1：单元指针自己也是自动存储期的局部量，`longjmp` 之后它的值同样
    /// 「不确定」（C11 7.13.2.1p3）——而闭包体常常要到 defer 体里（展开路径上）
    /// 才被调用。所以指针本身也要 `volatile`，判据与普通槽位一致（defer 体里
    /// 按值读到、且没取过地址）。限定符必须夹在 `*` 与名字之间：写成
    /// `volatile T *cell` 限定的是被指对象，指针照旧会被编译器缓进寄存器。
    fn cell_decl(&self, t: &CTy, name: &str, cell: &str) -> String {
        let q = if is_unwind_scalar(t)
            && self.unwind_byval.contains(name)
            && !self.unwind_addr.contains(name)
        {
            self.unwind_vol.borrow_mut().insert(cell.to_string());
            "volatile "
        } else {
            ""
        };
        match t {
            CTy::Array(elem, Some(n)) => format!("{} (*{}{})[{}]", elem.c(), q, cell, n),
            _ => format!("{} *{}{}", t.c(), q, cell),
        }
    }

    /// 闭包环境里保存指向捕获存储的指针；数组需要保持数组指针类型
    /// 块进入时取一次根栈标记，并把它作为该作用域**最先**登记的清理动作，
    /// 于是既有的 defer 机制会在块尾 / return / break / continue / `?` 每条
    /// 出口上还原根栈——漏还原只会超额存活，不会悬垂、不会提前释放。
    fn gc_scope(&mut self, s: &mut String) {
        self.gc_id += 1;
        let _ = writeln!(s, "{}lx_gc_scope_push();", self.indent());
        if let Some(top) = self.defers.last_mut() {
            top.push(DeferItem {
                site: 0,
                text: GC_POP.to_string(),
                is_error: false,
            });
        }
    }

    /// 同上，但还原动作由调用方显式安排（`__extension__ ({ ... })` 的取值
    /// 规则是"最后一个表达式语句"，把 pop 留到块尾会把块值变成 void）。
    /// ② 块级降落垫：GC 作用域的 `push` 必须落在 `if (lx_setjmp(...))` **外面**，
    /// 这样 Panic 展开路径与正常路径都只 pop 一次（配对关系不由展开改变）。
    /// 这里只登记 GC_POP 清理项，`push` 由调用方自己写。
    fn gc_scope_outer(&mut self) {
        self.gc_id += 1;
        if let Some(top) = self.defers.last_mut() {
            top.push(DeferItem {
                site: 0,
                text: GC_POP.to_string(),
                is_error: false,
            });
        }
    }

    fn gc_scope_anon(&mut self, s: &mut String) {
        self.gc_id += 1;
        let _ = writeln!(s, "{}lx_gc_scope_push();", self.indent());
    }

    fn gc_scope_close(&mut self, s: &mut String) {
        let _ = writeln!(s, "{}{GC_POP};", self.indent());
    }

    /// 把一段栈槽登记成根：这个局部/形参的槽位里可能出现托管指针
    fn gc_root(&mut self, s: &mut String, t: &CTy, slot: &str) {
        if !self.needs_root(t) {
            return;
        }
        let _ = writeln!(
            s,
            "{}lx_gc_push(&{slot}, sizeof({slot}) / sizeof(void *));",
            self.indent()
        );
    }

    /// C11：该类型的值里是否可能出现托管指针（闭包环境 / 捕获单元地址）。
    /// 栈上这类槽位要登记成根；若它会藏进未追踪的堆缓冲，则整体停用 GC。
    fn holds_ptr(&self, t: &CTy, seen: &mut Vec<String>) -> bool {
        match t {
            CTy::Closure { params, ret } => {
                params.iter().any(|p| self.holds_ptr(p, seen)) || self.holds_ptr(ret, seen) || true
            }
            // 句柄的 task.env 指向闭包环境，必须登记成根（GC 扫描才能保住环境）
            CTy::ThreadHandle(_) => true,
            CTy::Ref(inner, _) | CTy::Slice(inner) | CTy::Vec(inner) | CTy::Array(inner, _) => {
                self.holds_ptr(inner, seen)
            }
            CTy::Map(k, v) => self.holds_ptr(k, seen) || self.holds_ptr(v, seen),
            CTy::Tuple(ts) => ts.iter().any(|x| self.holds_ptr(x, seen)),
            CTy::Named(n) => {
                // 迭代器句柄的 st 指向含闭包的状态结构体，必须登记成根
                if n.starts_with("lx_iter_") {
                    return true;
                }
                if seen.iter().any(|x| x == n) {
                    return false;
                }
                seen.push(n.clone());
                if let Some(fs) = self.structs.get(n) {
                    if fs.iter().any(|(_, t)| self.holds_ptr(t, seen)) {
                        return true;
                    }
                }
                if let Some(def) = self.enums.get(n) {
                    for v in &def.variants {
                        if v.tuple.iter().any(|t| self.holds_ptr(t, seen)) {
                            return true;
                        }
                        if v.named.iter().any(|(_, t)| self.holds_ptr(t, seen)) {
                            return true;
                        }
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn may_hold_ptr(&self, t: &CTy) -> bool {
        self.holds_ptr(t, &mut Vec::new())
    }

    /// C11.2：该类型的槽位里可能出现 *任何* 指向 GC 对象的指针——闭包环境、
    /// 字符串缓冲、`Vec`/`Map` 的数据区、迭代器状态。凡是的局部与临时都要登记
    /// 成根，否则缓冲被回收之后句柄里就是悬垂指针。与 `holds_ptr` 的区别：
    /// `holds_ptr` 只关心"闭包指针"，用来判断能否被藏进未扫描的缓冲。
    fn needs_root(&self, t: &CTy) -> bool {
        self.root_scan(t, &mut Vec::new())
    }

    fn root_scan(&self, t: &CTy, seen: &mut Vec<String>) -> bool {
        match t {
            CTy::Closure { .. }
            | CTy::Str
            | CTy::Vec(_)
            | CTy::Map(..)
            | CTy::Slice(_)
            | CTy::Ref(..)
            | CTy::ThreadHandle(_)
            | CTy::Future(_) => true,
            CTy::Array(e, _) => self.root_scan(e, seen),
            CTy::Tuple(ts) => ts.iter().any(|x| self.root_scan(x, seen)),
            CTy::Named(n) => {
                if n.starts_with("lx_iter_") {
                    return true;
                }
                if seen.iter().any(|x| x == n) {
                    return false;
                }
                seen.push(n.clone());
                if let Some(fs) = self.structs.get(n) {
                    if fs.iter().any(|(_, ft)| self.root_scan(ft, seen)) {
                        return true;
                    }
                }
                if let Some(def) = self.enums.get(n) {
                    for v in &def.variants {
                        if v.tuple.iter().any(|t| self.root_scan(t, seen)) {
                            return true;
                        }
                        if v.named.iter().any(|(_, t)| self.root_scan(t, seen)) {
                            return true;
                        }
                    }
                }
                false
            }
            _ => false,
        }
    }

    /// C11.1 里，闭包指针一旦进了 `Vec`/`Map`/切片的数据区就扫不到，只能整体
    /// 停用 GC。C11.2 把这些缓冲本身变成被扫描、被回收的对象（`lx_gc_scan` 逐字
    /// 遍历 payload，指针照原样能被认出来），所以这条兜底不再需要。
    /// 保留判定入口：将来出现真正扫不到的存放位置时在这里加回。
    fn gc_blocked(&self) -> bool {
        let _ = &self.vec_order;
        let _ = &self.slice_order;
        let _ = &self.map_order;
        false
    }

    fn capture_field_decl(&self, t: &CTy, name: &str) -> String {
        match t {
            CTy::Array(elem, Some(n)) => format!("{} (*{})[{}];", elem.c(), name, n),
            _ => format!("{} *{};", t.c(), name),
        }
    }

    fn alloc_cell(&mut self, s: &mut String, t: &CTy, name: &str, cell: &str, init: &str) {
        let decl = self.cell_decl(t, name, cell);
        let _ = writeln!(s, "    {} = lx_gc_alloc(sizeof(*{}));", decl, cell);
        match t {
            CTy::Array(..) => {
                let _ = writeln!(s, "    memcpy(*{}, {}, sizeof(*{}));", cell, init, cell);
            }
            _ => {
                let _ = writeln!(s, "    *{} = {};", cell, init);
            }
        }
        // 捕获单元是托管对象，落进环境之前先按值兜住
        let _ = writeln!(s, "    lx_gc_keep({cell});");
    }

    /// 若变量被内层闭包捕获，就在当前位置分配堆单元并登记映射；
    /// 返回 true 表示已经生成声明，调用方不要再生成普通 `v_name`。
    /// M7：状态机体里局部量已提升进 env（槽位是 `e->v_*` 字段表达式），
    /// 没有 C 声明可写。匹配/解构绑定统一走这里：有状态机体时只赋值，
    /// 否则带类型声明。
    fn decl_assign(&mut self, indent: &str, ty: &CTy, slot: &str, value: &str) -> String {
        if let Some(pre) = self.unit_pre_stmt(indent, ty, value) {
            return format!("{pre}{indent}{slot} = 0;\n");
        }
        if self.sm.is_some() {
            return format!("{indent}{slot} = {value};\n");
        }
        // ③ §9 阶段 2：标量也进帧值槽——`match` / `if let` / 解构绑定直接写静态
        // 存储期的槽位；读侧 `var_expr` 同步换成 `_fr{fid}->v_x`。
        let payload = slot_source_name(slot).and_then(|name| {
            self.payload_home(name, slot, ty)
                .map(|pe| (name.to_string(), pe))
        });
        if let Some((name, pe)) = payload {
            self.var_expr.insert(name, pe.clone());
            // C 里数组不能整体赋值，值槽也只能 memcpy（复合字面量可以当源指针）
            if let CTy::Array(..) = ty {
                return format!("{indent}memcpy({pe}, {value}, sizeof {pe});\n");
            }
            return format!("{indent}{pe} = {value};\n");
        }
        // C 里数组不能整体赋值：字面量用花括号初始化，变量/字段值只能先声明再 memcpy
        if let CTy::Array(elem, Some(n)) = ty {
            if let Some(init) = array_init_brace(value, elem, *n) {
                return format!("{indent}{} {slot}[{n}] = {init};\n", elem.c());
            }
            return format!(
                "{indent}{} {slot}[{n}];\n{indent}memcpy({slot}, {value}, sizeof {slot});\n",
                elem.c()
            );
        }
        format!(
            "{indent}{}{} {slot} = {value};\n",
            self.decl_q(slot, ty),
            ty.c_slot()
        )
    }

    /// `()` 落槽：`()` 值的 C 表达式是 void（`lx_nothing()`、`((void)lx_task_wait(..))`），
    /// 不能当初始化器或右值；但存储侧是 1 字节占位（见 `c_slot`）。这里把它降级成一条
    /// 前置语句以保住副作用，槽位另置 0。返回 None = 类型不是 `()`，调用点照原样把值
    /// 写进槽位。
    fn unit_pre_stmt(&self, indent: &str, ty: &CTy, value: &str) -> Option<String> {
        if *ty != CTy::Unit {
            return None;
        }
        Some(format!("{indent}{value};\n"))
    }

    fn bind_captured(
        &mut self,
        out: &mut String,
        indent: &str,
        name: &str,
        t: &CTy,
        init: &str,
    ) -> bool {
        if !self.captured_now.contains(name) {
            return false;
        }
        self.cell_id += 1;
        let cell = format!("_cell_{}_{}", name, self.cell_id);
        let decl = self.cell_decl(t, name, &cell);
        let _ = writeln!(out, "{indent}{decl} = lx_gc_alloc(sizeof(*{cell}));");
        match t {
            CTy::Array(..) => {
                let _ = writeln!(out, "{indent}memcpy(*{cell}, {init}, sizeof(*{cell}));");
            }
            _ => {
                let _ = writeln!(out, "{indent}*{cell} = {init};");
            }
        }
        let _ = writeln!(out, "{indent}lx_gc_keep({cell});");
        self.var_expr.insert(name.to_string(), format!("(*{cell})"));
        self.var_cell.insert(name.to_string(), cell);
        true
    }

    /// `for` 循环的绑定展开。单绑定必须走 `bind_slot_decl` 的 `payload_home`
    /// （TLS 帧链值槽）路径，不能换成 `bind_pat_at` 的 `declare_slot`；元组按
    /// `.f{i}` 递归拆包，每个叶子绑定仍走同一条路径。返回 false 表示模式不受
    /// 支持（调用点据此提前退出，与原「遇到复杂模式直接 return s」一致）。
    fn bind_for_pat(
        &mut self,
        s: &mut String,
        pat: &Pat,
        ty: &CTy,
        init: &str,
        indent: &str,
        span: Span,
    ) -> bool {
        match pat {
            Pat::Wild => true,
            Pat::Binding(name) => {
                self.env.insert(name.clone(), ty.clone());
                if !self.bind_captured(s, indent, name, ty, init) {
                    self.bind_slot_decl(s, indent, name, ty, &ty.c(), init);
                }
                true
            }
            Pat::Tuple(ps) => {
                let dty = ty.deref();
                let CTy::Tuple(items) = dty else {
                    self.err(
                        "LX0241",
                        format!("元组模式的目标不是元组：{}", ty.c()),
                        span,
                    );
                    return false;
                };
                if items.len() != ps.len() {
                    self.err(
                        "LX0241",
                        format!("元组模式 {} 项，元素有 {} 项", ps.len(), items.len()),
                        span,
                    );
                    return false;
                }
                for (i, p) in ps.iter().enumerate() {
                    let sub = format!("({init}).f{i}");
                    if !self.bind_for_pat(s, p, &items[i], &sub, indent, span) {
                        return false;
                    }
                }
                true
            }
            _ => {
                self.err("LX0251", "代码生成暂不支持复杂 for 模式", span);
                false
            }
        }
    }

    fn collect_pat_names(pat: &Pat, out: &mut Vec<String>) {
        match pat {
            Pat::Binding(n) => out.push(n.clone()),
            Pat::Tuple(ps) | Pat::Or(ps) => {
                for p in ps {
                    Self::collect_pat_names(p, out);
                }
            }
            Pat::Array { items, .. } => {
                for p in items {
                    Self::collect_pat_names(p, out);
                }
            }
            Pat::Variant {
                fields: Some(ps), ..
            } => {
                for p in ps {
                    Self::collect_pat_names(p, out);
                }
            }
            _ => {}
        }
    }

    /// 给一次绑定分配 C 变量名并登记类型。
    ///
    /// 同一作用域里重复绑定（shadow）**不能**复用 `v_{name}`：哪怕类型完全相同，
    /// C 里同一个块内出现两次 `int32_t v_a` 也是 redefinition。这里给重复绑定换一个
    /// 带序号的名字，并记进 `var_expr`——读侧本来就是先查 `var_expr` 再退回 `v_{name}`，
    /// 于是后续读写自动落到新槽位；旧的那个 C 变量仍在原地，只是被遮住了。
    /// ③ §5.1：声明处要不要加 `volatile`。
    ///
    /// 判据三条，缺一不可：槽位是标量、函数里有 defer 体按值读它、全函数没取过它的地址。
    /// 第三条不能松（见 `is_unwind_scalar`）。
    ///
    /// ③ §9 阶段 2 起这是**残留路径**：块里的局部量已经先被 `payload_home` 收走，
    /// 走到这里的只剩形参（函数/方法/闭包）与 `drop` hoist 槽位——它们在块帧
    /// `enter` 之前发射，函数级帧是阶段 4 的活。
    fn decl_q(&self, slot: &str, ty: &CTy) -> &'static str {
        if !is_unwind_scalar(ty) {
            return "";
        }
        let Some(name) = slot_source_name(slot) else {
            return "";
        };
        if !self.unwind_byval.contains(name) || self.unwind_addr.contains(name) {
            return "";
        }
        self.unwind_vol.borrow_mut().insert(slot.to_string());
        "volatile "
    }

    /// ③ §9 阶段 2：循环 / 解构绑定的槽位声明。进值槽就写静态存储期，
    /// 否则退回带 `volatile` 的普通 C 局部量。
    fn bind_slot_decl(
        &mut self,
        s: &mut String,
        indent: &str,
        name: &str,
        ty: &CTy,
        cty: &str,
        init: &str,
    ) {
        let slot = format!("v_{name}");
        if let Some(pe) = self.payload_home(name, &slot, ty) {
            self.var_expr.insert(name.to_string(), pe.clone());
            let _ = writeln!(s, "{indent}{pe} = {init};");
            return;
        }
        let _ = writeln!(
            s,
            "{indent}{}{} {slot} = {init};",
            self.decl_q(&slot, ty),
            cty
        );
    }

    /// ③ §5.1：进入函数体前先把整棵树扫一遍，定下 byval / addr 两个集合。
    /// 生成期间只查表，不再重扫。
    fn prescan_unwind(&mut self, b: &Block) {
        self.unwind_byval.clear();
        self.unwind_addr.clear();
        self.unwind_vol = RefCell::new(HashSet::new());
        self.seen_byval.clear();
        self.in_defer_body = false;
        let mut reads = UnwindReads::default();
        unwind_block(b, false, &mut reads);
        self.unwind_byval = reads.byval;
        self.unwind_addr = reads.addr;
    }

    /// ③ §5.1 发射期校验（只开 `debug_assertions`）。第一条：defer 体里真正按值读
    /// 到的名字，预扫描必须全都收过——走查器与发射器是同一份 AST 的两个视角，这条
    /// 守的是「发射器多了新读法、走查器没跟上」。第二条：其中「标量 + 没取过地址 +
    /// 不是捕获单元」的槽位，声明必须真的拿到了 `volatile`——守的是「某个声明点没
    /// 经过 `decl_q`」。
    ///
    /// 它不构成证明：两边同时漏同一个 `ExprKind` 时断言照旧会过，真正兜底的是
    /// 回归用例里 `-O1`/`-O2` 跑出来的值。
    fn check_defer_reads(&self) {
        for name in &self.seen_byval {
            debug_assert!(
                self.unwind_byval.contains(name),
                "③ §5.1：defer 体按值读了 `{name}`，预扫描却没有它——读法走查器漏了 AST 形态"
            );
            let Some(t) = self.env.get(name) else {
                continue;
            };
            if self.cap_map.contains_key(name) {
                continue; // 闭包形参走 env 字段（`((env*)x)->n`），限定符加不到
            }
            // ③ §9 阶段 3：取过地址的槽位必须进值槽——留在栈上的话，`longjmp`
            // 回来读到的是寄存器残值（-O2 实测 4484040919）。只放行走不了块帧的
            // 三处残留：状态机字段、drop-hoist、捕获堆单元。
            if self.unwind_addr.contains(name) {
                if self.sm.is_some() || self.drop_hoist.is_some() {
                    continue;
                }
                if self.var_cell.contains_key(name) {
                    continue;
                }
                let slot = self
                    .var_expr
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| format!("v_{name}"));
                if slot.starts_with('(') {
                    continue; // M7 状态机 env 字段
                }
                debug_assert!(
                    slot.starts_with("_fr"),
                    "③ §9 阶段 3：`{name}`（槽位 `{slot}`）取了地址却没进值槽"
                );
                continue;
            }
            if !is_unwind_scalar(t) {
                continue;
            }
            if let Some(cell) = self.var_cell.get(name) {
                // ④ §5.1：捕获堆单元本身是自动存储期的指针局部量，跨 setjmp
                // 存活同样得靠 volatile（限定符夹在 `*` 与名字之间）。
                debug_assert!(
                    self.unwind_vol.borrow().contains(cell),
                    "④ §5.1：`{name}` 的捕获单元 `{cell}` 在 defer 体里被按值读，声明却没加 volatile"
                );
                continue;
            }
            let slot = self
                .var_expr
                .get(name)
                .cloned()
                .unwrap_or_else(|| format!("v_{name}"));
            if slot.starts_with('(') {
                continue; // M7 状态机 env 字段：本轮不加限定符（已知边界）
            }
            // ③ §9 阶段 2：标量也进帧值槽了——进链的槽位是静态存储期，不需要
            // `volatile`；走到这里的只剩形参 / drop-hoist 这类残留路径。
            // ③ §9 阶段 5 收口：形参值槽形态（`(*v_n)`）也是静态存储期（函数级
            // 帧值槽），同样不需要 volatile。
            debug_assert!(
                slot.starts_with("_fr")
                    || slot.starts_with("(*v_")
                    || self.unwind_vol.borrow().contains(&slot),
                "③ §9 阶段 2：`{name}`（槽位 `{slot}`）在 defer 体里被按值读，既没进值槽也没加 volatile"
            );
        }
    }

    fn declare_slot(&mut self, name: &str, ty: &CTy) -> String {
        // M7：状态机体——局部量提升进 env 结构，slot 是 `e->v_*` 字段表达式
        //（无 C 声明；GC 保守扫描覆盖 env，无需栈根登记）
        if let Some(sm) = self.sm.as_mut() {
            let dup = self.env.contains_key(name);
            self.env.insert(name.to_string(), ty.clone());
            self.var_expr.remove(name);
            self.var_cell.remove(name);
            let field = if dup {
                format!("v_{name}_r{}", sm.fields.len())
            } else {
                format!("v_{name}")
            };
            sm.fields.push((field.clone(), ty.clone()));
            let expr = format!("(e->{field})");
            self.var_expr.insert(name.to_string(), expr.clone());
            return expr;
        }
        let dup = self.env.contains_key(name);
        self.env.insert(name.to_string(), ty.clone());
        // 新绑定一律清掉上一个槽位的间接映射（捕获堆单元/改名），否则会串到新变量上
        self.var_expr.remove(name);
        self.var_cell.remove(name);
        if dup {
            self.block_id += 1;
            let slot = format!("v_{name}_r{}", self.block_id);
            self.var_expr.insert(name.to_string(), slot.clone());
            slot
        } else {
            format!("v_{name}")
        }
    }

    fn bind_param(&mut self, s: &mut String, t: &CTy, name: &str, arg: &str) {
        match t {
            CTy::Closure { .. } => {
                let _ = writeln!(s, "    lx_closure v_{} = {};", name, arg);
            }
            CTy::Array(elem, len) => {
                let _ = writeln!(s, "    {} v_{}[{}];", elem.c(), name, len.unwrap_or(1));
                let _ = writeln!(s, "    memcpy(v_{}, {}, sizeof(v_{}));", name, arg, name);
            }
            _ => {
                let slot = format!("v_{name}");
                let _ = writeln!(s, "    {}{} {slot} = {arg};", self.decl_q(&slot, t), t.c());
            }
        }
        let slot = format!("v_{name}");
        self.gc_root(s, t, &slot);
    }

    // ---- 析构代码生成（规范 §3、§4、§7.2）--------------------------------

    fn has_user_drop(&self, ty: &str) -> bool {
        self.methods
            .contains_key(&(ty.to_string(), "drop".to_string()))
    }

    /// 类型是否拥有需要释放的资源（§3.4 的 NeedsRelease）。引用、容器与标量不拥有：
    /// v1 的堆内存回收仍归 GC，drop 只负责作用域退出时的确定性清理动作。
    fn cty_needs_release(&self, t: &CTy, seen: &mut Vec<String>) -> bool {
        match t {
            CTy::Named(name) => {
                if self.has_user_drop(name) {
                    return true;
                }
                if seen.iter().any(|n| n == name) {
                    return false;
                }
                seen.push(name.clone());
                let r = if let Some(fields) = self.structs.get(name) {
                    let fields = fields.clone();
                    fields.iter().any(|(_, f)| self.cty_needs_release(f, seen))
                } else if let Some(def) = self.enums.get(name) {
                    // §3.5：只有当前活跃变体的载荷需要释放，但保守地看任一载荷
                    let def = def.clone();
                    def.variants.iter().any(|v| {
                        v.tuple.iter().any(|t| self.cty_needs_release(t, seen))
                            || v.named.iter().any(|(_, t)| self.cty_needs_release(t, seen))
                    })
                } else {
                    false
                };
                seen.pop();
                r
            }
            CTy::Array(elem, _) => self.cty_needs_release(elem, seen),
            CTy::Vec(elem) => self.cty_needs_release(elem, seen),
            // §17.4：句柄离开作用域要自动 join（等待而非取消）
            CTy::ThreadHandle(_) => true,
            // §17.3：任务句柄离开作用域要等待任务完成并归还组引用
            //（句柄本体是 malloc 的纯 C 结构，不需要 GC 根）
            CTy::TaskHandle(_) => true,
            CTy::Map(k, v) => self.cty_needs_release(k, seen) || self.cty_needs_release(v, seen),
            CTy::Tuple(items) => items.iter().any(|i| self.cty_needs_release(i, seen)),
            _ => false,
        }
    }

    fn needs_release(&self, t: &CTy) -> bool {
        let mut seen = Vec::new();
        self.cty_needs_release(t, &mut seen)
    }

    /// 用户 drop() 体内 move 出 self 的字段路径（§7.2 的 moved-out 集合）。
    fn drop_moved_paths(&self, ty: &str) -> Vec<Vec<String>> {
        let body = self.drop_bodies.get(ty).or_else(|| {
            // 泛型实例 `Holder__L` 的 drop 体登记在基名 `Holder` 上
            self.inst_base.get(ty).and_then(|b| self.drop_bodies.get(b))
        });
        let Some(f) = body else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(body) = &f.body {
            collect_self_moves_block(body, &mut out);
        }
        out
    }

    /// ③ §9 阶段 3：清理路径按值读一个槽位。进了帧值槽的槽位是 `__thread`
    /// 静态存储期对象，`longjmp` 回来读到的一定是最后写进去的值，直接读；
    /// 没进链的（形参 / 捕获单元 / 状态机字段）仍走 `LX_RELOAD`——`volatile`
    /// 重载逼编译器回内存取，这是阶段 4 之前剩下的兼容层。
    fn unwind_read(&self, base: &str) -> String {
        // ③ §9 阶段 5 收口：值槽形态（`_fr…` 帧字段、形参值槽指针 `(*v_n)`）
        // 都在静态存储期，longjmp 回来直接读，不用 `LX_RELOAD` 包一层
        if base.starts_with("_fr") || base.starts_with("(*v_") {
            base.to_string()
        } else {
            format!("LX_RELOAD({base})")
        }
    }

    /// 生成左值 `base` 的析构动作，跳过 `moved` 中的路径（§4.4 逆声明顺序、§7.2）。
    ///
    /// 每条语句都带回自己的站点编号（§9.3：`SiteId` 指向静态站点表），调用方只负责
    /// 套保护边界。`path` 是给人看的字段路径——C 表达式（`v_p.a`、`p->a`）只用于
    /// 生成代码，不进报告，否则报告会带上无法跨编译单元还原的废话。
    fn emit_drop_of(
        &self,
        out: &mut Vec<DropLine>,
        base: &str,
        path: &str,
        ty: &CTy,
        moved: &[Vec<String>],
        rep: &str,
    ) {
        match ty {
            // §17.4：句柄离开作用域 = 等待而非取消（OS 线程不可强杀）
            CTy::ThreadHandle(_) => {
                let text = format!("lx_thread_ensure_join({});", self.unwind_read(base));
                self.push_drop(out, ty, path, "release", text);
            }
            // §17.3：任务句柄离开作用域 = 等待任务完成 + 归还组引用
            //（块退出 drain 已兜底，这里是句柄先于块结束离开作用域的情形）
            CTy::TaskHandle(_) => {
                let text = format!("lx_task_handle_release({});", self.unwind_read(base));
                self.push_drop(out, ty, path, "release", text);
            }
            CTy::Named(name) => {
                // §3.5 / §4.5：枚举只有当前活跃变体的载荷存在，释放动作必须按 tag
                // 分派，因此统一走 glue，而不是在这里逐字段展开
                if self.enums.contains_key(name) {
                    if self.needs_release(ty) {
                        // 已移出的载荷交给绑定变量释放，这里用掩码让位（§7.2）
                        let mask = self.enum_skip_mask(name, moved);
                        let text = if mask == 0 {
                            format!("lx_drop_{name}(&{base}, {rep});")
                        } else {
                            format!("lx_drop_{name}_skip(&{base}, {rep}, {mask}ull);")
                        };
                        self.push_drop(out, ty, path, "release", text);
                    }
                    return;
                }
                // 有用户析构：字段释放写在 glue 里，已移出的字段用掩码让位（§7.2）。
                // 掩码只能表达「整个字段让位」，遇到字段链（`self.cfg.backend`）必须
                // 就地展开：否则会把同级的兄弟字段一起跳过，造成泄漏。
                let nested = moved.iter().any(|p| p.len() > 1);
                if self.has_user_drop(name) && !nested {
                    let mask = self.struct_skip_mask(name, moved);
                    let text = if mask == 0 {
                        format!("lx_drop_{name}(&{base}, {rep});")
                    } else {
                        format!("lx_drop_{name}_skip(&{base}, {rep}, {mask}ull);")
                    };
                    self.push_drop(out, ty, path, "release", text);
                    return;
                }
                let Some(fields) = self.structs.get(name) else {
                    return;
                };
                let fields = fields.clone();
                if self.has_user_drop(name) {
                    // §3.2 阶段 1：用户析构先跑，随后逐字段递归（子路径继续下传）
                    self.push_drop(out, ty, path, "user-drop", format!("{name}_drop(&{base});"));
                }
                // `[]` 表示整体移出，全部字段让位
                let whole_moved = moved.iter().any(|p| p.is_empty());
                for (fname, fty) in fields.iter().rev() {
                    if whole_moved || moved.iter().any(|p| p.len() == 1 && p[0] == *fname) {
                        continue;
                    }
                    let sub: Vec<Vec<String>> = moved
                        .iter()
                        .filter(|p| p.len() > 1 && p[0] == *fname)
                        .map(|p| p[1..].to_vec())
                        .collect();
                    self.emit_drop_of(
                        out,
                        &format!("{base}.{fname}"),
                        &field_path(path, fname),
                        fty,
                        &sub,
                        rep,
                    );
                }
            }
            CTy::Array(elem, Some(n)) => {
                for i in (0..*n).rev() {
                    self.emit_drop_of(
                        out,
                        &format!("{base}[{i}]"),
                        &format!("{path}[{i}]"),
                        elem,
                        &[],
                        rep,
                    );
                }
            }
            CTy::Tuple(items) => {
                let whole_moved = moved.iter().any(|p| p.is_empty());
                for (i, item) in items.iter().enumerate().rev() {
                    let fname = format!("f{i}");
                    if whole_moved || moved.iter().any(|p| p.len() == 1 && p[0] == fname) {
                        continue;
                    }
                    let sub: Vec<Vec<String>> = moved
                        .iter()
                        .filter(|p| p.len() > 1 && p[0] == fname)
                        .map(|p| p[1..].to_vec())
                        .collect();
                    self.emit_drop_of(
                        out,
                        &format!("{base}.{fname}"),
                        &field_path(path, &fname),
                        item,
                        &sub,
                        rep,
                    );
                }
            }
            CTy::Vec(elem) => {
                // §4.5：元素按逆插入序析构；push 追加到尾部，插入序即下标序
                let name = format!("lx_drop_vec_{}", self.mangle(elem));
                self.push_drop(out, ty, path, "release", format!("{name}({base}, {rep});"));
            }
            CTy::Map(k, v) => {
                let mk = self.mangle(k);
                let mv = self.mangle(v);
                self.push_drop(
                    out,
                    ty,
                    path,
                    "release",
                    format!("lx_drop_lx_map_{mk}_{mv}({base}, {rep});"),
                );
            }
            _ => {}
        }
    }

    fn push_drop(
        &self,
        out: &mut Vec<DropLine>,
        ty: &CTy,
        path: &str,
        note: &'static str,
        text: String,
    ) {
        out.push(DropLine {
            site: self.site(ty, path, note),
            text,
        });
    }

    /// glue 里释放站点的锚点：类型声明所在偏移（泛型实例回落到基名）
    fn type_site_span(&self, ty: &str) -> usize {
        self.type_span
            .get(ty)
            .or_else(|| self.inst_base.get(ty).and_then(|b| self.type_span.get(b)))
            .copied()
            .unwrap_or(0)
    }

    /// 一个类型的 drop_in_place glue（§8.3）：用户析构 → 逆序字段释放，moved-out 跳过。
    ///
    /// 另生成 `_skip` 版本（与枚举同形）：`match` 把载荷搬进绑定变量后，被匹配值这边
    /// 必须让位，掩码位按声明顺序对应字段（§7.2）。
    fn emit_drop_glue(&self, ty: &str) -> String {
        let mut s = String::new();
        let moved = self.drop_moved_paths(ty);
        // §9.3：glue 是「类型级」代码，释放站点归到类型声明那一行
        self.site_span.set(self.type_site_span(ty));
        let _ = writeln!(
            s,
            "static void lx_drop_{ty}_skip({ty} *p, lx_cleanup_report *r, uint64_t _skip) {{"
        );
        if self.has_user_drop(ty) {
            let site = self.site_label(self.type_site_span(ty), ty, "", "user-drop");
            let _ = writeln!(
                s,
                "    {}   /* §3.2 阶段 1：用户析构 */",
                Self::guard_call("(*r)", site, &format!("{ty}_drop(p);"))
            );
        }
        let fields = self.structs.get(ty).cloned().unwrap_or_default();
        let mut any = false;
        let mut body = String::new();
        // §7.2：moved-out 集合是**路径**，不是字段名。字段链（`self.cfg.backend`）
        // 只让位 `backend`，同级字段照常释放——直接按首段跳过会连 `cache` 一起漏掉。
        let whole_moved = moved.iter().any(|p| p.is_empty());
        for (k, (fname, fty)) in fields.iter().enumerate().rev() {
            if whole_moved || moved.iter().any(|p| p.len() == 1 && p[0] == *fname) {
                continue;
            }
            if !self.needs_release(fty) {
                continue;
            }
            let sub: Vec<Vec<String>> = moved
                .iter()
                .filter(|p| p.len() > 1 && p[0] == *fname)
                .map(|p| p[1..].to_vec())
                .collect();
            let mut one = Vec::new();
            self.emit_drop_of(&mut one, &format!("p->{fname}"), fname, fty, &sub, "r");
            if !one.is_empty() {
                any = true;
                let _ = writeln!(body, "    if (!(_skip & (1ull << {k}))) {{");
                for line in &one {
                    let _ = writeln!(
                        body,
                        "        {}",
                        Self::guard_call("(*r)", line.site, &line.text)
                    );
                }
                let _ = writeln!(body, "    }}");
            }
        }
        if !any && !self.has_user_drop(ty) {
            let _ = writeln!(s, "    (void)p; (void)r; (void)_skip;");
        }
        s.push_str(&body);
        // §5.2：字段全部处理完后，把延迟的 Panic 重抛给调用点
        let _ = writeln!(s, "    LX_RETHROW_IF_PANICKING();");
        s.push_str("}\n");
        let _ = writeln!(
            s,
            "static void lx_drop_{ty}({ty} *p, lx_cleanup_report *r) {{ lx_drop_{ty}_skip(p, r, 0); }}"
        );
        s
    }

    /// 结构体字段的 `_skip` 掩码：`moved` 里的顶层字段名 → 声明下标
    fn struct_skip_mask(&self, ty: &str, moved: &[Vec<String>]) -> u64 {
        let Some(fields) = self.structs.get(ty) else {
            return 0;
        };
        let mut mask = 0u64;
        for p in moved {
            let Some(head) = p.first() else { continue };
            if let Some(k) = fields
                .iter()
                .position(|(f, _)| f == head)
                .filter(|k| *k < 64)
            {
                mask |= 1u64 << k;
            }
        }
        mask
    }

    /// 该类型是否需要生成 glue：有用户 drop，或含需要释放的字段；泛型实例化暂不生成。
    fn glue_needed(&self, ty: &str) -> bool {
        if self.structs.get(ty).is_none() {
            return false;
        }
        if self.has_user_drop(ty) {
            return true;
        }
        self.structs[ty].iter().any(|(_, f)| self.needs_release(f))
    }

    /// 枚举是否需要 glue：有用户 drop，或任一变体带需要释放的载荷
    fn enum_glue_needed(&self, ty: &str) -> bool {
        if self.has_user_drop(ty) {
            return true;
        }
        let Some(def) = self.enums.get(ty) else {
            return false;
        };
        def.variants.iter().any(|v| {
            v.tuple.iter().any(|t| self.needs_release(t))
                || v.named.iter().any(|(_, t)| self.needs_release(t))
        })
    }

    /// 枚举的 drop_in_place glue（§3.5）：用户析构 → 按 `tag` 只释放活跃变体的载荷，
    /// 载荷内部仍按逆声明顺序递归（与 struct 一致）。
    ///
    /// 另生成 `_skip` 版本，用位掩码跳过已被 `match` 分支移出的载荷——`match` 里
    /// 载荷可能已经搬进绑定变量（由分支作用域释放），被匹配值这边必须让位（§7.2）。
    /// 同一时刻只有一个变体活跃，掩码按「变体内字段下标」解释即可。
    fn emit_enum_drop_glue(&self, ty: &str) -> String {
        let Some(def) = self.enums.get(ty).cloned() else {
            return String::new();
        };
        // §9.3：glue 的释放站点归到枚举声明那一行
        self.site_span.set(self.type_site_span(ty));
        let mut cases = String::new();
        let mut any = false;
        for (i, v) in def.variants.iter().enumerate() {
            let fields: Vec<(String, CTy)> = if !v.named.is_empty() {
                v.named.clone()
            } else {
                v.tuple
                    .iter()
                    .enumerate()
                    .map(|(k, t)| (format!("f{k}"), t.clone()))
                    .collect()
            };
            let mut one = String::new();
            for (k, (fname, fty)) in fields.iter().enumerate().rev() {
                if !self.needs_release(fty) {
                    continue;
                }
                let mut sub = Vec::new();
                self.emit_drop_of(
                    &mut sub,
                    &format!("p->u.{}.{fname}", v.name),
                    &format!("{}.{fname}", v.name),
                    fty,
                    &[],
                    "r",
                );
                let _ = write!(one, "        if (!(_skip & (1ull << {k}))) {{ ");
                for line in &sub {
                    let _ = write!(one, "{}", Self::guard_call("(*r)", line.site, &line.text));
                }
                let _ = writeln!(one, " }}");
            }
            if one.is_empty() {
                continue;
            }
            any = true;
            let _ = writeln!(cases, "    case {i}:");
            cases.push_str(&one);
            let _ = writeln!(cases, "        break;");
        }
        let mut s = format!(
            "static void lx_drop_{ty}_skip({ty} *p, lx_cleanup_report *r, uint64_t _skip) {{\n"
        );
        if self.has_user_drop(ty) {
            let site = self.site_label(self.type_site_span(ty), ty, "", "user-drop");
            let _ = writeln!(
                s,
                "    {}   /* §3.2 阶段 1：用户析构 */",
                Self::guard_call("(*r)", site, &format!("{ty}_drop(p);"))
            );
        }
        if !any {
            if !self.has_user_drop(ty) {
                s.push_str("    (void)p; (void)r; (void)_skip;\n");
            } else {
                s.push_str("    LX_RETHROW_IF_PANICKING();\n");
            }
            s.push_str("}\n");
            let _ = writeln!(
                s,
                "static void lx_drop_{ty}({ty} *p, lx_cleanup_report *r) {{ lx_drop_{ty}_skip(p, r, 0); }}"
            );
            return s;
        }
        // 无载荷变体落到 default，直接跳过
        s.push_str("    switch (p->tag) {\n");
        s.push_str(&cases);
        s.push_str("    default: break;\n    }\n");
        s.push_str("    (void)r;\n    LX_RETHROW_IF_PANICKING();\n}\n");
        let _ = writeln!(
            s,
            "static void lx_drop_{ty}({ty} *p, lx_cleanup_report *r) {{ lx_drop_{ty}_skip(p, r, 0); }}"
        );
        s
    }

    /// 把 `moved` 里「活跃变体的第 k 个字段」折成 `_skip` 掩码（见 `emit_enum_drop_glue`）。
    /// 只认顶层字段：更深的路径表示该字段已被部分搬走，整字段跳过是保守方向。
    fn enum_skip_mask(&self, ty: &str, moved: &[Vec<String>]) -> u64 {
        let Some(def) = self.enums.get(ty) else {
            return 0;
        };
        let mut mask = 0u64;
        for v in &def.variants {
            let fields: Vec<String> = if !v.named.is_empty() {
                v.named.iter().map(|(n, _)| n.clone()).collect()
            } else {
                (0..v.tuple.len()).map(|k| format!("f{k}")).collect()
            };
            for p in moved {
                let Some(head) = p.first() else { continue };
                if let Some(k) = fields.iter().position(|f| f == head).filter(|k| *k < 64) {
                    mask |= 1u64 << k;
                }
            }
        }
        mask
    }

    /// §4.5：Vec 元素按逆插入序（push 追加到尾部）释放
    fn vec_drop_helper(&self, elem: &CTy) -> String {
        let m = self.mangle(elem);
        let t = elem.c();
        // 容器 glue 没有单一源码位置（同一种元素类型可能来自多处），站点先落到 0
        self.site_span.set(0);
        let mut body = Vec::new();
        self.emit_drop_of(
            &mut body,
            &format!("(({t} *)v.data)[_i]"),
            "[_i]",
            elem,
            &[],
            "r",
        );
        let mut s = format!("static void lx_drop_vec_{m}(lx_vec_{m} v, lx_cleanup_report *r) {{\n");
        if body.is_empty() {
            s.push_str("    (void)v; (void)r;\n");
        } else {
            s.push_str("    for (int64_t _i = v.len - 1; _i >= 0; _i -= 1) {\n");
            for line in &body {
                s.push_str(&format!(
                    "        {}\n",
                    Self::guard_call("(*r)", line.site, &line.text)
                ));
            }
            s.push_str("    }\n");
        }
        s.push_str("    LX_RETHROW_IF_PANICKING();\n");
        s.push_str("}\n");
        s
    }

    /// §4.5：Map 元素按逆插入序释放；插入序由运行时的 ord 数组记录
    fn map_drop_helper(&self, k: &CTy, v: &CTy) -> String {
        let n = format!("lx_map_{}_{}", self.mangle(k), self.mangle(v));
        self.site_span.set(0);
        let mut body = Vec::new();
        self.emit_drop_of(&mut body, "m.keys[_s]", "[key]", k, &[], "r");
        self.emit_drop_of(&mut body, "m.vals[_s]", "[value]", v, &[], "r");
        let mut s = format!("static void lx_drop_{n}({n} m, lx_cleanup_report *r) {{\n");
        if body.is_empty() {
            s.push_str("    (void)m; (void)r;\n");
        } else {
            s.push_str("    for (int64_t _i = m.ordlen - 1; _i >= 0; _i -= 1) {\n");
            s.push_str("        int _f = 0;\n");
            s.push_str(&format!(
                "        int64_t _s = {n}_slot(&m, m.ord[_i], &_f);\n"
            ));
            s.push_str("        if (!_f) { continue; }\n");
            for line in &body {
                s.push_str(&format!(
                    "        {}\n",
                    Self::guard_call("(*r)", line.site, &line.text)
                ));
            }
            s.push_str("    }\n");
        }
        s.push_str("    LX_RETHROW_IF_PANICKING();\n");
        s.push_str("}\n");
        s
    }

    /// ② §5.1：新建一个「已初始化」标志，返回 C 侧表达式。
    ///
    /// 普通函数的标志是 C 块顶声明的 `unsigned char _lx_iN`；状态机的局部量在
    /// env 上跨 poll 存活，标志也必须跟着进 env（`e->_lx_iN`），否则挂起恢复后
    /// 标志归零会漏掉析构。`None` 表示当前没有可以声明标志的块（形参、
    /// `drop()` 体预扫这类场景），调用方按「无条件释放」处理。
    fn new_init_flag(&mut self) -> Option<String> {
        self.init_id += 1;
        let name = format!("_lx_i{}", self.init_id);
        if let Some(sm) = self.sm.as_mut() {
            sm.fields.push((name.clone(), CTy::I32));
            self.sm_flags.push(name.clone());
            return Some(format!("e->{name}"));
        }
        if self.block_flags.is_empty() {
            return None;
        }
        self.block_flags.last_mut().unwrap().push(name.clone());
        Some(name)
    }

    fn register_drop_local(&mut self, name: &str, slot: &str, ty: &CTy) {
        self.push_drop_local(name, slot, ty, false);
    }

    /// 带「已初始化」标志的登记（§5.1）：Panic 展开时跳过没初始化到的槽位。
    ///
    /// 形参与 `match` 绑定不用它：形参进入函数体时必然已初始化，绑定是分支
    /// 的第一条赋值，赋值之前不会有 Panic 点。
    fn register_drop_local_flag(&mut self, name: &str, slot: &str, ty: &CTy) -> Option<String> {
        self.push_drop_local(name, slot, ty, true)
    }

    fn push_drop_local(
        &mut self,
        name: &str,
        slot: &str,
        ty: &CTy,
        with_flag: bool,
    ) -> Option<String> {
        if !self.needs_release(ty) {
            return None;
        }
        if self.cleanups.is_empty() {
            return None;
        }
        let flag = if with_flag {
            self.new_init_flag()
        } else {
            None
        };
        let Some(scope) = self.cleanups.last_mut() else {
            return None;
        };
        scope.push(LocalDrop {
            name: name.to_string(),
            slot: slot.to_string(),
            ty: ty.clone(),
            moved: Vec::new(),
            whole: false,
            guard: flag.clone(),
        });
        flag
    }

    fn mark_field_moved(&mut self, name: &str, path: Vec<String>) {
        for scope in self.cleanups.iter_mut().rev() {
            for ld in scope.iter_mut().rev() {
                if ld.name == name {
                    if path.is_empty() {
                        ld.whole = true;
                    } else {
                        ld.moved.push(path);
                    }
                    return;
                }
            }
        }
    }

    /// 值位置的表达式里，若把某个局部量（或它的字段）整体搬走，就记为已移出（§7.2）。
    /// 保守方向：宁可少 drop 一次，也不重复 drop。
    fn mark_moves_in_expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Path(_) | ExprKind::Field { .. } => {
                if let Some((root, path)) = place_root(e) {
                    self.mark_field_moved(&root, path);
                }
            }
            ExprKind::Unary {
                op: UnOp::Ref | UnOp::RefMut,
                ..
            } => {}
            ExprKind::Unary { expr, .. } => self.mark_moves_in_expr(expr),
            ExprKind::Group(x) => self.mark_moves_in_expr(x),
            ExprKind::Cast { expr, .. } => self.mark_moves_in_expr(expr),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.mark_moves_in_expr(lhs);
                self.mark_moves_in_expr(rhs);
            }
            ExprKind::Call { callee, args } => {
                if !matches!(callee.kind, ExprKind::Field { .. }) {
                    self.mark_moves_in_expr(callee);
                }
                for a in args {
                    self.mark_moves_in_expr(a);
                }
            }
            ExprKind::StructLit { fields, rest, .. } => {
                for f in fields {
                    if let Some(v) = &f.value {
                        self.mark_moves_in_expr(v);
                    }
                }
                if let Some(r) = rest {
                    self.mark_moves_in_expr(r);
                }
            }
            ExprKind::Array(items) | ExprKind::Tuple(items) => {
                for i in items {
                    self.mark_moves_in_expr(i);
                }
            }
            ExprKind::Index { index, .. } => self.mark_moves_in_expr(index),
            _ => {}
        }
    }

    /// 从第 `from` 层作用域开始，逆序把局部量的析构写进 `out`（§8.4 的 locals 段）。
    ///
    /// 只读：登记的清理计划不能被「某一条出口」消费掉。同一条 `drop_plan` 会出现在
    /// 所有出口上（§8.4），而生成顺序上后出现的出口（例如函数尾部）仍然可达，
    /// 若在此处取空就会把后续出口的释放漏掉（§4.2 早退规则失效）。
    fn append_cleanups(&self, from: usize, out: &mut String) {
        let indent = self.indent();
        let scopes: Vec<&[LocalDrop]> = self
            .cleanups
            .iter()
            .skip(from)
            .map(|s| s.as_slice())
            .collect();
        self.emit_drops_rooted(&scopes, out, &indent);
    }

    /// 指定缩进版本的局部量析构发射：`match` 分支体固定缩进（语句表达式内部），
    /// 与 `self.depth` 无关
    fn append_cleanups_at(&self, from: usize, out: &mut String, indent: &str) {
        let scopes: Vec<&[LocalDrop]> = self
            .cleanups
            .iter()
            .skip(from)
            .map(|s| s.as_slice())
            .collect();
        self.emit_drops_rooted(&scopes, out, indent);
    }

    /// 一组作用域退出时的局部量析构，外面再套一层临时根作用域。
    ///
    /// 根栈按词法块还原，而块尾/`return`/`?` 的发射顺序要求 `lx_gc_scope_pop()`
    /// 排在尾表达式或 `return` 之前，于是**析构体开始跑时，被析构对象自己已经不在
    /// 根集合里**。析构体里只要分配（`println(`...${x}`)` 就分配）就可能触发回收，
    /// 把被析构对象自己的缓冲扫掉——实测会打印出复用块的垃圾。所以析构前把待析构的
    /// 槽位重新登记成根，析构跑完再还原：只允许超额存活，不会提前释放。
    ///
    /// `scopes` 按外层→内层排列；释放顺序仍是内层→外层、层内逆序（§4.4）。
    fn emit_drops_rooted(&self, scopes: &[&[LocalDrop]], out: &mut String, indent: &str) {
        if scopes.iter().all(|s| s.iter().all(|ld| ld.whole)) {
            return;
        }
        let _ = writeln!(out, "{indent}lx_gc_scope_push();");
        for scope in scopes {
            for ld in scope.iter() {
                if ld.whole || !self.needs_root(&ld.ty) {
                    continue;
                }
                // 没初始化到的槽位是垃圾内存，不能当根扫（§5.1）
                let _ = match &ld.guard {
                    Some(g) => writeln!(
                        out,
                        "{indent}if ({g}) lx_gc_push(&{}, sizeof({}) / sizeof(void *));",
                        ld.slot, ld.slot
                    ),
                    None => writeln!(
                        out,
                        "{indent}lx_gc_push(&{}, sizeof({}) / sizeof(void *));",
                        ld.slot, ld.slot
                    ),
                };
            }
        }
        for scope in scopes.iter().rev() {
            for ld in scope.iter().rev() {
                self.emit_local_drop(out, ld, indent);
            }
        }
        let _ = writeln!(out, "{indent}lx_gc_scope_pop();");
    }

    /// `match` 分支末尾的析构：分支绑定接管了载荷，加上临时被匹配值里没被绑定的
    /// 部分。place 被匹配值的其余部分仍归它自己在作用域退出时释放，这里不重复。
    /// 必须在分支的 cleanups 作用域还压在栈上时调用。
    fn arm_drops(
        &self,
        owns: bool,
        own_root: &Option<(String, Vec<String>)>,
        sty: &CTy,
        bound: &[Vec<String>],
        indent: &str,
    ) -> String {
        let mut out = String::new();
        if !owns {
            return out;
        }
        self.append_cleanups_at(self.cleanups.len() - 1, &mut out, indent);
        if own_root.is_none() && self.needs_release(sty) {
            let mut one = Vec::new();
            self.emit_drop_of(&mut one, "m_scrut", "", sty, bound, "&_lx_rep");
            // 同 `emit_drops_rooted`：分支末尾的根栈可能已经还原，析构期间重新登记
            let _ = writeln!(out, "{indent}lx_gc_scope_push();");
            if self.needs_root(sty) {
                let _ = writeln!(
                    out,
                    "{indent}lx_gc_push(&m_scrut, sizeof(m_scrut) / sizeof(void *));"
                );
            }
            for line in &one {
                let _ = writeln!(
                    out,
                    "{indent}{}",
                    Self::guard_call("_lx_rep", line.site, &line.text)
                );
            }
            let _ = writeln!(out, "{indent}lx_gc_scope_pop();");
        }
        if !out.is_empty() {
            // §5.2：分支的清理跑完后，延迟的 Panic 继续向上抛
            let _ = writeln!(out, "{indent}LX_RETHROW_IF_PANICKING();");
        }
        out
    }

    /// §6.5：`defer x.close()` 脱糖为
    /// `if let Err(e) = x.close() { record_cleanup_error(e) }`，
    /// 失败写进当前作用域的清理报告（`LX_CK_CLOSE`，§9.2）。
    ///
    /// 返回 `None` 表示这不是 `close()` 调用（或返回的不是 `Result`），按原样发射。
    fn defer_close_record(&self, e: &Expr, call: &str, ty: Option<&CTy>) -> Option<String> {
        let ExprKind::Call { callee, args } = &e.kind else {
            return None;
        };
        if !args.is_empty() {
            return None;
        }
        let ExprKind::Field { name, .. } = &callee.kind else {
            return None;
        };
        if name != "close" {
            return None;
        }
        let Some(CTy::Named(en)) = ty else {
            return None;
        };
        let def = self.enums.get(en)?;
        // `Result` 的 `Err`：`tag` 取变体序号；载荷只认两种常见形状——
        // 整数直接当 `code`，结构体取名为 `code` 的数值字段，其余记 0。
        let tag = def.variants.iter().position(|v| v.name == "Err")?;
        let err = def.variants.get(tag)?;
        let code = match err.tuple.first() {
            Some(CTy::I32) => "_lx_cl.u.Err.f0".to_string(),
            Some(CTy::Named(s)) => {
                let has_code = self
                    .structs
                    .get(s)
                    .is_some_and(|fs| fs.iter().any(|(n, t)| n == "code" && t.is_num()));
                if has_code {
                    "_lx_cl.u.Err.f0.code".to_string()
                } else {
                    "0".to_string()
                }
            }
            _ => "0".to_string(),
        };
        // §9.3：close 失败单独占一个站点（`note = close`），便于与同行的 defer 区分
        let site = self.site_label(e.span.start, "", "", "close");
        Some(format!(
            "do {{ {en} _lx_cl = {call}; \
             if (_lx_cl.tag == {tag}) {{ \
                 lx_cleanup_push(&_lx_rep, {site}, LX_CK_CLOSE, (int32_t)({code})); \
             }} }} while (0)"
        ))
    }

    /// 把一行释放语句包进 `LX_GUARD`；去掉行尾分号再补，避免生成 `;;`
    /// §16.6 / §17.7：从 `task_group` 块里提前离开（`return` / `?`）时先发组级取消。
    /// 子任务在下一个 .await / check_cancelled() 处看到标志后收尾，句柄归还
    ///（drain）才不会被长任务拖住；嵌套组靠 parent 链自然跟上。
    fn cancel_groups_on_exit(&mut self, out: &mut String) {
        for gname in self.task_groups.clone() {
            let _ = writeln!(out, "{}lx_task_group_cancel({gname});", self.indent());
        }
    }

    fn guard_call(rep: &str, site: u16, line: &str) -> String {
        let l = line.trim();
        let l = l.strip_suffix(';').unwrap_or(l);
        format!("LX_GUARD({rep}, {site}, {l};);")
    }

    /// §9.3：登记一个释放站点，返回静态表编号。同一位置 + 类型 + 路径 + 动作只占一格；
    /// 编号 0 保留给「未知站点」，表满（>65534 处）也退回 0——只丢诊断精度，不影响计数。
    fn site(&self, ty: &CTy, path: &str, note: &'static str) -> u16 {
        let label = self.ty_label(ty);
        self.site_label(self.site_span.get(), &label, path, note)
    }

    /// 同上，直接给定源码偏移与类型列；defer / close 这类动作没有「类型」可填。
    fn site_label(&self, span: usize, ty: &str, path: &str, note: &'static str) -> u16 {
        let key = format!("{span}|{ty}|{path}|{note}");
        if let Some(id) = self.site_keys.borrow().get(&key) {
            return *id;
        }
        let mut sites = self.sites.borrow_mut();
        if sites.len() >= usize::from(u16::MAX) {
            return 0;
        }
        let id = sites.len() as u16;
        sites.push(Site {
            span,
            ty: ty.to_string(),
            path: path.to_string(),
            note,
        });
        self.site_keys.borrow_mut().insert(key, id);
        id
    }

    /// 站点表里的类型列：用源码写法，而不是 C 侧的 mangle 名（`lx_vec_L` 没人看得懂）
    fn ty_label(&self, t: &CTy) -> String {
        match t {
            CTy::Named(n) => n.clone(),
            CTy::Vec(e) => format!("Vec<{}>", self.ty_label(e)),
            CTy::Map(k, v) => format!("Map<{}, {}>", self.ty_label(k), self.ty_label(v)),
            CTy::Array(e, Some(n)) => format!("[{}; {n}]", self.ty_label(e)),
            CTy::Array(e, None) => format!("[{}]", self.ty_label(e)),
            CTy::Slice(e) => format!("[{}]", self.ty_label(e)),
            CTy::Ref(e, true) => format!("&mut {}", self.ty_label(e)),
            CTy::Ref(e, false) => format!("&{}", self.ty_label(e)),
            CTy::Closure { .. } => "fn".into(),
            _ => t.c(),
        }
    }

    /// §9.3：站点表落地成 C 静态数组。只在编译期跑，运行期查表 O(1) 且不分配。
    fn render_site_table(&self, loc: &dyn Fn(usize) -> (String, usize)) -> String {
        fn esc(s: &str) -> String {
            s.replace('\\', "\\\\").replace('"', "\\\"")
        }
        let sites = self.sites.borrow();
        let mut s = String::from(
            "/* §9.3 站点表：编号 → 文件 / 行 / 类型 / 字段路径（记录里只存编号，无指针） */\n\
             static const lx_site lx_sites[] = {\n",
        );
        for st in sites.iter() {
            let (file, line) = loc(st.span);
            let _ = writeln!(
                s,
                "    {{ \"{}\", {}, \"{}\", \"{}\", \"{}\" }},",
                esc(&file),
                line,
                esc(&st.ty),
                esc(&st.path),
                st.note
            );
        }
        s.push_str("};\n");
        s.push_str("#define LX_SITE_COUNT ((uint32_t)(sizeof(lx_sites) / sizeof(lx_sites[0])))\n");
        s
    }

    fn emit_local_drop(&self, out: &mut String, ld: &LocalDrop, indent: &str) {
        if ld.whole {
            return;
        }
        let mut one = Vec::new();
        self.emit_drop_of(&mut one, &ld.slot, "", &ld.ty, &ld.moved, "&_lx_rep");
        if one.is_empty() {
            return;
        }
        let mut ind = indent.to_string();
        if let Some(g) = &ld.guard {
            let _ = writeln!(out, "{indent}if ({g}) {{");
            // 释放完就清标志：循环体反复进出同一块时，下一轮是全新的未初始化槽位
            let _ = writeln!(out, "{indent}    {g} = 0;");
            ind.push_str("    ");
        }
        // §5.1：每个释放都套一层保护边界，Panic 只记录、不中断后续释放。
        // 一行一条释放语句（嵌套结构/元组会被 emit_drop_of 展开成多行），
        // 逐行保护才能保证同层字段之间互不牵连。
        for line in &one {
            let _ = writeln!(
                out,
                "{ind}{}",
                Self::guard_call("_lx_rep", line.site, &line.text)
            );
        }
        if ld.guard.is_some() {
            let _ = writeln!(out, "{indent}}}");
        }
    }

    fn indent(&self) -> String {
        "    ".repeat(self.depth)
    }

    fn emit_defer_item(&self, d: &DeferItem, out: &mut String) {
        if d.text == GC_POP {
            let _ = writeln!(out, "{}{GC_POP};", self.indent());
            return;
        }
        // §5.1：defer 内的失败/panic 同样不得中断后续清理
        let _ = writeln!(out, "{}", Self::guard_call("_lx_rep", d.site, &d.text));
    }

    /// 从第 `from` 层作用域开始，逆序把 defer 清理写进 `out`。
    /// `include_error` 为真（`?` 早退）：每层先 normal 再 error，各段内部仍逆序，
    /// GC 作用域还原项仍排在该层最后；为假则跳过 `errdefer`。
    fn append_defers_impl(&self, from: usize, include_error: bool, out: &mut String) {
        for scope in self.defers.iter().skip(from).rev() {
            if !include_error || !scope.iter().any(|d| d.is_error) {
                for d in scope.iter().rev() {
                    if d.is_error {
                        continue;
                    }
                    self.emit_defer_item(d, out);
                }
                continue;
            }
            for d in scope.iter().rev() {
                if !d.is_error && d.text != GC_POP {
                    self.emit_defer_item(d, out);
                }
            }
            for d in scope.iter().rev() {
                if d.is_error {
                    self.emit_defer_item(d, out);
                }
            }
            for d in scope.iter().rev() {
                if !d.is_error && d.text == GC_POP {
                    self.emit_defer_item(d, out);
                }
            }
        }
    }

    /// 正常退出路径（块尾 / `return` / `break` / `continue`）：只发 normal defer。
    fn append_defers(&self, from: usize, out: &mut String) {
        self.append_defers_impl(from, false, out);
    }

    /// `?` 早退：normal 与 error 清理都发。
    fn append_defers_with_error(&self, from: usize, out: &mut String) {
        self.append_defers_impl(from, true, out);
    }

    /// 正常退出当前词法作用域：先执行 defer（§4.7），再逆序释放局部量，最后弹出该层。
    ///
    /// `err_flag` 为本块的「展开进入」标志（仅当本层登记了 `errdefer` 时传入）：
    /// 正常块尾该标志为 0，`errdefer` 不执行；panic 展开经降落垫进入时为 1，
    /// 在 normal defer 之后、局部量析构之前执行 `errdefer`（设计稿 §5.2）。
    fn finish_defer_scope(
        &mut self,
        out: &mut String,
        release: Option<&str>,
        err_flag: Option<&str>,
    ) {
        let scope = self.defers.pop().unwrap_or_default();
        for d in scope.iter().rev() {
            if d.is_error {
                continue;
            }
            self.emit_defer_item(d, out);
        }
        let errs: Vec<&DeferItem> = scope.iter().rev().filter(|d| d.is_error).collect();
        if let Some(flag) = err_flag
            && !errs.is_empty()
        {
            let indent = self.indent();
            let _ = writeln!(out, "{indent}if ({flag}) {{");
            for d in errs {
                if d.text == GC_POP {
                    let _ = writeln!(out, "{indent}    {GC_POP};");
                    continue;
                }
                let _ = writeln!(
                    out,
                    "{indent}    {}",
                    Self::guard_call("_lx_rep", d.site, &d.text)
                );
            }
            let _ = writeln!(out, "{indent}}}");
        }
        let drops = self.cleanups.pop().unwrap_or_default();
        let indent = self.indent();
        self.emit_drops_rooted(&[drops.as_slice()], out, &indent);
        // §5.2：本层清理跑完后，把延迟的 Panic 交给上层继续。
        // 必须无条件发：即使本层没有 defer/局部量，setjmp 还是把控制流送回到
        // 这里，不 rethrow 就会「展开后继续往下执行」（§5.1）。
        // §9.4：本层的清理失败（含展开期 Panic）先并进保护边界的报告——
        // longjmp 之后本帧的报告就没了，来不及再归并。
        let _ = writeln!(out, "{}lx_cleanup_flush(&_lx_rep);", indent);
        // ③ §9 阶段 1：清理全部跑完才回收本块的值槽（清理序列还要读它）
        if let Some(r) = release {
            let _ = writeln!(out, "{}{}", indent, r);
        }
        let _ = writeln!(out, "{}LX_RETHROW_IF_PANICKING();", indent);
        let _ = (drops, scope);
    }

    /// 生成带 defer 清理的 `return`
    /// 提前离开函数时逐层还原 GC 作用域标记（快速路径不走 defer 队列）
    fn gc_pops_for_return(&self, out: &mut String) {
        for _ in 0..self.gc_pending() {
            let _ = writeln!(out, "{}{GC_POP};", self.indent());
        }
    }

    fn gc_pending(&self) -> usize {
        self.defers
            .iter()
            .flatten()
            .filter(|e| e.text == GC_POP)
            .count()
    }

    /// ③ §9 阶段 1/2/3：这个槽位能不能搬进帧值槽。
    /// 收「清理路径触达、按值读的块内局部量」：`byval`、不是数组切片、不是
    /// 状态机 / drop-hoist 槽位、不在函数级那一层（形参留给阶段 4）。
    ///
    /// ③ §9 阶段 3：**取过地址的也收了**。阶段 1 把它们留在栈上，理由是
    /// `volatile T *` 会传染 GC 根与 drop 形参；值槽是静态存储期，没有限定符
    /// 这层顾虑。取址表达式 `&v_x` 走 `var_expr` 映射，链上之后自然变成
    /// `&_fr{fid}->v_x`，地址的有效期从「到块尾」变成「到帧回收（清理序列跑完）」，
    /// 恰好覆盖 defer 读槽的窗口。
    fn payload_ok(&self, name: &str, t: &CTy) -> bool {
        if self.sm.is_some() || self.drop_hoist.is_some() {
            return false;
        }
        // ③ §9 阶段 2：标量不再排除——值槽是静态存储期，C11 7.13.2.1
        // 只管自动存储期，longjmp 回来后读到的必定是最后写进去的值。
        if matches!(t, CTy::Array(_, None)) {
            return false;
        }
        if !self.unwind_byval.contains(name) {
            return false;
        }
        if let Some(f) = self.fr_stack.last() {
            // ③ §9 阶段 4：被裁成空帧的层不再有值槽落点。判据保证它连 `let` 都没有，
            // 能走到这里说明判据漏了一条——宁可在编译期炸掉，也不把槽位搬进不存在的帧。
            assert!(!f.frameless, "§9 阶段 4：被裁成空帧的块要登记值槽 `{name}`");
        }
        !self.fr_stack.is_empty()
    }

    /// ③ §9 阶段 1/2：登记并返回值槽的 C 表达式（`_fr{fid}->v_x`）；不进链时 None。
    fn payload_home(&mut self, name: &str, slot: &str, t: &CTy) -> Option<String> {
        if !self.payload_ok(name, t) {
            return None;
        }
        let fr = self.fr_stack.last_mut()?;
        let token = fr.token.clone();
        if !fr.fields.iter().any(|(f, _)| f == slot) {
            fr.fields.push((slot.to_string(), t.clone()));
        }
        Some(format!("_fr{token}->{slot}"))
    }

    /// ③ §9 阶段 1/2：当前函数里是否已有块把槽位搬进了帧值槽
    fn has_payload(&self) -> bool {
        self.fr_stack.iter().any(|f| !f.fields.is_empty())
    }

    /// ② §5.1：离开 `base` 以上的降落垫层时把 `lx_unwind_top` 退回去。
    /// 每层的 `prev` 就是外层，逐层退即可；`base` 等于当前深度时是空操作。
    fn restore_unwind_to(&self, base: usize, out: &mut String) {
        // ③ §9 阶段 1：值槽区帧必须走 `lx_frame_exit()`——先出链（控制流不再回本块），
        // 值槽挂进 retire 列表，等清理序列读完再回收。
        //
        // 逐层看：有值槽的层用原语，无值槽的层保持裸出链。两者不能混——
        // 裸压栈只写了 `prev`，`payload/water/on_heap` 是未初始化的栈垃圾，
        // 把它交给 `lx_frame_release` 会去 `free` 一个野指针。
        // ③ §9 阶段 4：被裁成空帧的层根本没压栈，出链也要跳过——少退一层会把外层
        // 帧顶掉，而清理序列还在接着跑，读到的是别人家的值槽。
        // ③ §9 阶段 5：函数级单帧的层（`!chained`）只退值槽，一个字节都不碰
        // `lx_unwind_top`——`_lx_fn` 从函数入口到出口只进出各一次。
        let lo = base.min(self.fr_stack.len());
        let levels: Vec<(bool, bool, bool, String)> = self.fr_stack[lo..]
            .iter()
            .map(|f| {
                (
                    !f.fields.is_empty(),
                    f.frameless,
                    f.chained,
                    f.token.clone(),
                )
            })
            .collect();
        for (payload, frameless, chained, token) in levels.iter().rev() {
            if *frameless {
                continue;
            }
            if *chained {
                if *payload {
                    let _ = writeln!(out, "{}lx_frame_exit();", self.indent());
                } else {
                    let _ = writeln!(out, "{}lx_unwind_top = lx_unwind_top->prev;", self.indent());
                }
            } else if *payload {
                let _ = writeln!(out, "{}lx_slot_exit(&_lx_u{token});", self.indent());
            }
        }
        if !self.fn_frame.single {
            return;
        }
        // 活层退回 `base` 之下最近的有帧层（没有了就是 0 = 不在任何块帧里）。
        // 返回路径清理期间如果再 Panic，rethrow 落到 `_lx_fn` 后必须走 `default:`
        // 到 `_lx_clean_fn`——留着内层号会把某块的清理跑第二遍。
        let st = self.fr_stack[..lo]
            .iter()
            .rev()
            .find(|f| !f.frameless && f.st != 0)
            .map(|f| f.st)
            .unwrap_or(0);
        let _ = writeln!(
            out,
            "{}{ST_SET_OPEN}_lx_st = {st};{ST_SET_CLOSE}",
            self.indent()
        );
        if base == 0 {
            // 函数出口：`_lx_fn` 也要弹掉（重复赋值是幂等的，展开路径不会多退）
            let _ = writeln!(out, "{}{POP_FN_TOKEN}", self.indent());
        }
    }

    fn gen_return(&mut self, e: Option<&Expr>, out: &mut String) {
        if let Some(e) = e {
            self.mark_moves_in_expr(e);
        }
        // §7.3：`drop()` 体内的 `return` 统一跳到出口——函数体顶层（已 hoist）
        // 的清理必须在出口执行，这里只收尾嵌套作用域（跳过形参与函数体两层）
        if let Some(label) = self.drop_ret_label.clone() {
            self.append_defers(2, out);
            self.append_cleanups(2, out);
            // 语句级保护边界与块级降落垫还压着栈，跳出去之前先还原（§7.3）
            self.restore_unwind_to(0, out);
            let _ = writeln!(out, "{}goto {label};", self.indent());
            return;
        }
        self.cancel_groups_on_exit(out);
        let has_defers = self
            .defers
            .iter()
            .any(|s| s.iter().any(|e| !e.is_error && e.text != GC_POP))
            || self.cleanups.iter().any(|s| !s.is_empty());
        // ③ §9 阶段 1：有帧值槽时先把返回值算进临时量。值槽在出链时挂进 retire
        // 列表、清理跑完才回收——返回表达式里如果还在读 `_frK->v_x`，
        // 必须在出链之前算完。
        let payload = self.has_payload();
        let mut payload_ret: Option<String> = None;
        if payload {
            match e {
                Some(e) if self.fn_ret != CTy::Unit => {
                    let r = self.fn_ret.clone();
                    let (v, vt) = self.expr_expect(e, Some(r.clone()));
                    let tmp = format!("_ret{}", self.block_id);
                    self.block_id += 1;
                    let _ = writeln!(
                        out,
                        "{}{} {} = {};",
                        self.indent(),
                        r.c(),
                        tmp,
                        coerce(&vt, &r, v)
                    );
                    payload_ret = Some(tmp);
                }
                Some(e) => {
                    let (v, _) = self.expr(e);
                    let _ = writeln!(out, "{}(void)({});", self.indent(), v);
                }
                None => {}
            }
        }
        // ② §5.1：清理序列跑在「降落垫已收」的状态上，先把 `lx_unwind_top` 退回函数入口
        self.restore_unwind_to(0, out);
        if !has_defers {
            let gc = self.gc_pending();
            if payload {
                if gc > 0 {
                    self.gc_pops_for_return(out);
                }
                let _ = writeln!(out, "{}lx_frame_retire_flush();", self.indent());
                match &payload_ret {
                    Some(t) => {
                        let _ = writeln!(out, "{}return {};", self.indent(), t);
                    }
                    None => {
                        let _ = writeln!(out, "{}return;", self.indent());
                    }
                }
                return;
            }
            match e {
                Some(e) if self.fn_ret != CTy::Unit => {
                    let r = self.fn_ret.clone();
                    let (v, vt) = self.expr_expect(e, Some(r.clone()));
                    if gc > 0 {
                        self.gc_pops_for_return(out);
                    }
                    let _ = writeln!(out, "{}return {};", self.indent(), coerce(&vt, &r, v));
                }
                Some(e) => {
                    // unit 函数的尾表达式只求值不取值：加 `(void)` 标掉丢弃，
                    // 否则 C 侧会报 -Wunused-value（`v_v;`）
                    let (v, _) = self.expr(e);
                    let _ = writeln!(out, "{}(void)({});", self.indent(), v);
                }
                None => {
                    if gc > 0 {
                        self.gc_pops_for_return(out);
                    }
                    let _ = writeln!(out, "{}return;", self.indent());
                }
            }
            return;
        }
        let r = self.fn_ret.clone();
        match e {
            Some(e) if r != CTy::Unit => {
                let tmp = if let Some(t) = payload_ret.clone() {
                    t
                } else {
                    let (v, vt) = self.expr_expect(e, Some(r.clone()));
                    let t = format!("_ret{}", self.block_id);
                    self.block_id += 1;
                    let _ = writeln!(
                        out,
                        "{}{} {} = {};",
                        self.indent(),
                        r.c(),
                        t,
                        coerce(&vt, &r, v)
                    );
                    t
                };
                self.append_defers(0, out);
                self.append_cleanups(0, out);
                if payload {
                    let _ = writeln!(out, "{}lx_frame_retire_flush();", self.indent());
                }
                // §5.2：清理期 Panic 优先于返回值，先把延迟的 Panic 继续抛
                let _ = writeln!(out, "{}lx_cleanup_flush(&_lx_rep);", self.indent());
                let _ = writeln!(out, "{}LX_RETHROW_IF_PANICKING();", self.indent());
                let _ = writeln!(out, "{}return {};", self.indent(), tmp);
            }
            Some(e) => {
                // 同上：unit 返回值的尾表达式加 `(void)` 标掉丢弃。
                // ③ §9 阶段 1：值槽路径下已经在外链前求过值，这里不重复求（免受双副作用）。
                if !payload {
                    let (v, _) = self.expr(e);
                    let _ = writeln!(out, "{}(void)({});", self.indent(), v);
                }
                self.append_defers(0, out);
                self.append_cleanups(0, out);
                if payload {
                    let _ = writeln!(out, "{}lx_frame_retire_flush();", self.indent());
                }
                let _ = writeln!(out, "{}lx_cleanup_flush(&_lx_rep);", self.indent());
                let _ = writeln!(out, "{}LX_RETHROW_IF_PANICKING();", self.indent());
                let _ = writeln!(out, "{}return;", self.indent());
            }
            None => {
                self.append_defers(0, out);
                self.append_cleanups(0, out);
                if payload {
                    let _ = writeln!(out, "{}lx_frame_retire_flush();", self.indent());
                }
                let _ = writeln!(out, "{}lx_cleanup_flush(&_lx_rep);", self.indent());
                let _ = writeln!(out, "{}LX_RETHROW_IF_PANICKING();", self.indent());
                let _ = writeln!(out, "{}return;", self.indent());
            }
        }
    }

    /// `for` 的迭代对象是否「可索引序列」：求值后类型是 `Vec<T>` / 切片才算，
    /// 返回 `(值表达式, 序列类型, 元素类型)`。
    ///
    /// 判定按类型而不是语法，所以方法返回值、字段、下标、切片借用、函数返回值
    /// 都能直接当循环对象；范围（`a..b`）留给范围分支处理。
    fn for_seq_operand(&mut self, iter: &Expr) -> Option<(String, CTy, CTy)> {
        if matches!(&iter.kind, ExprKind::Range { .. }) {
            return None;
        }
        let (code, ty) = self.expr(iter);
        let ty = ty?;
        match &ty {
            CTy::Vec(elem) | CTy::Slice(elem) => Some((code, ty.clone(), (**elem).clone())),
            _ => None,
        }
    }

    /// 循环体：块尾表达式不能当成函数返回值。
    ///
    /// 返回 `(体代码, 标签号)`；体末尾已经发好 `lx_cont_<id>: ;`，调用方在右花括号
    /// 之后补 `lx_brk_<id>: ;`。`break` / `continue` 一律走 `goto`，避免 `match`
    /// 的 `switch` 把 `break` 抢走（§13.x）。
    fn gen_loop_body(&mut self, b: &Block) -> (String, usize) {
        let id = self.label_seq;
        self.label_seq += 1;
        let saved = std::mem::replace(&mut self.ret, CTy::Unit);
        self.loop_defers.push(self.defers.len());
        self.loop_cleanups.push(self.cleanups.len());
        self.loop_unwind.push(self.unwind_depth);
        // 语句式 while/for/loop 不接带值 break
        self.break_lvals.push(None);
        self.loop_labels.push(id);
        let mut s = self.gen_block(b);
        // `continue` 跳到体尾：while / for 的重新求值、自增都在花括号之后，语义不变
        let _ = writeln!(s, "{}lx_cont_{}: ;", self.indent(), id);
        self.loop_labels.pop();
        self.break_lvals.pop();
        self.loop_defers.pop();
        self.loop_cleanups.pop();
        self.loop_unwind.pop();
        self.ret = saved;
        (s, id)
    }

    fn gen_block(&mut self, b: &Block) -> String {
        self.gen_block_impl(b, true)
    }

    /// 语句位置的块（if 分支、裸块语句）：块尾表达式求值后丢弃，
    /// 不能当成函数返回值。曾经这里共用 gen_block，`if c { v.push(1) }`
    /// 会生成 `return lx_vec_push(...)`：unit 函数里静默提前返回，非 unit 函数
    /// 直接 C 编译失败。
    fn gen_stmt_block(&mut self, b: &Block) -> String {
        self.gen_block_impl(b, false)
    }

    /// ③ §9 阶段 5：进入一个 C 函数体——后续块生成改走「函数级单帧」。
    /// 返回上一层的上下文（通常就是默认值），`fn_frame_finish` 负责还原。
    fn fn_frame_begin(&mut self) -> FnFrame {
        std::mem::replace(
            &mut self.fn_frame,
            FnFrame {
                single: true,
                region: 0,
                next_st: 0,
                cases: Vec::new(),
            },
        )
    }

    /// ③ §9 阶段 5 收口：块体生成前预设形参值槽映射（`check_defer_reads` 的
    /// 断言在块体生成期跑，那时声明段还没发射）。判据同 `emit_param_decls` 的
    /// hoist 分支——按 `single` 预判（函数级单帧默认启用）。
    fn preset_param_slots(&mut self, params: &[(String, CTy, String)]) {
        if !self.fn_frame.single {
            return;
        }
        for (name, t, _) in params {
            if matches!(t, CTy::Closure { .. }) || matches!(t, CTy::Array(..)) {
                continue;
            }
            let slot = format!("v_{name}");
            if !self.payload_ok_param(name, t)
                || !self.unwind_byval.contains(name)
                || self.unwind_addr.contains(name)
                || self.var_cell.contains_key(name)
            {
                continue;
            }
            self.var_expr.insert(name.clone(), format!("(*{slot})"));
        }
    }

    /// ③ §9 阶段 5 收口：无单帧（cases 空）时把预设的值槽映射回退成栈槽名
    fn reset_param_slots(&mut self, params: &[(String, CTy, String)]) {
        for (name, _, _) in params {
            self.var_expr.insert(name.clone(), format!("v_{name}"));
        }
    }

    /// ③ §9 阶段 5 收口：形参声明段。`one_frame`（本函数有块需帧、函数级
    /// 单帧启用）时收摄 `volatile`——形参搬进 `_lx_fn` 的值槽（`lx_slot_enter`
    /// 分槽，指针形态退回普通 `T *`，GC 根按值槽口径 `lx_gc_push(v_n, …)`）；
    /// 否则退回带 `volatile` 的栈槽（`decl_q`，setjmp 早于声明的老口径）。
    /// 收摄条件同 `decl_q`：标量 + defer 按值读 + 没取址 + 不是捕获单元。
    fn emit_param_decls(&mut self, params: &[(String, CTy, String)], one_frame: bool) -> String {
        let mut out = String::new();
        for (name, t, arg) in params {
            if matches!(t, CTy::Closure { .. }) || matches!(t, CTy::Array(..)) {
                // 闭包 / 数组形参不走值槽（闭包提升进 env，数组 memcpy 进栈槽）
                self.bind_param(&mut out, t, name, arg);
                continue;
            }
            let slot = format!("v_{name}");
            let hoist = one_frame
                && self.payload_ok_param(name, t)
                && self.unwind_byval.contains(name)
                && !self.unwind_addr.contains(name)
                && !self.var_cell.contains_key(name);
            if hoist {
                // 映射已在 `preset_param_slots` 预设过（块体生成期的断言要查）。
                // 指针本身要 `volatile`（同块帧值槽 `* volatile _fr{fid}`）：它是自动
                // 存储期的局部指针，longjmp 回来非 volatile 会被按 UB 优化掉。
                let _ = writeln!(
                    out,
                    "    {} * volatile {slot} = ({} *)lx_slot_enter(&_lx_fn, sizeof({}));",
                    t.c(),
                    t.c(),
                    t.c()
                );
                let _ = writeln!(out, "    *{slot} = {arg};");
                if self.needs_root(t) {
                    let _ = writeln!(
                        out,
                        "    lx_gc_push({slot}, sizeof({slot}) / sizeof(void *));",
                    );
                }
            } else {
                self.bind_param(&mut out, t, name, arg);
            }
        }
        out
    }

    /// ③ §9 阶段 5 收口：形参进值槽的判据（`sm` / `drop_hoist` / 数组排除；
    /// 标量口径同 `decl_q`，byval / 取址 / 捕获单元的检查在 `emit_param_decls`）。
    fn payload_ok_param(&self, _name: &str, t: &CTy) -> bool {
        if self.sm.is_some() || self.drop_hoist.is_some() {
            return false;
        }
        if matches!(t, CTy::Array(_, None)) {
            return false;
        }
        is_unwind_scalar(t)
    }

    /// ③ §9 阶段 5：收尾一个 C 函数体（`body` 是 `fn_frame_begin` 之后生成的
    /// 全部 C）。没有任何块真的需要降落垫时，占位符整段抹掉——生成的 C 与
    /// 阶段 4 逐字一致；有块需要时才在函数入口装单帧 + `switch` 展开分派表。
    fn fn_frame_finish(&mut self, saved: FnFrame, body: String, param_decls: String) -> String {
        let ff = std::mem::replace(&mut self.fn_frame, saved);
        debug_assert_eq!(ff.region, 0, "§9 阶段 5：语句表达式生成区 region 没配平");
        if ff.cases.is_empty() {
            // 无块需帧：函数级单帧整段抹掉，形参声明段按旧形态（volatile 栈槽）
            // 由调用方生成——接在 body 之前（形参声明必须在函数体前）
            return param_decls + &Self::strip_st_placeholders(&body).replace(POP_FN_TOKEN, "");
        }
        let mut out = String::new();
        // `volatile`：setjmp 早于块入口对它的赋值，C11 7.13.2.1 下非 volatile
        // 自动变量在 longjmp 之后值不确定（-O2 会把它回收成 setjmp 时的 0，
        // 于是展开路径跳到错误的块。-O0 反而"能跑"）。
        out.push_str("    volatile int _lx_st = 0;\n");
        // 错误路径 §5.2：`errdefer` 标志提到函数作用域，分派表才置得上它
        for (_, fid, err) in &ff.cases {
            if *err {
                out.push_str(&format!("    volatile unsigned char _lx_e{fid} = 0;\n"));
            }
        }
        out.push_str("    lx_unwind_frame _lx_fn;\n");
        out.push_str("    _lx_fn.prev = lx_unwind_top;\n");
        out.push_str("    lx_unwind_top = &_lx_fn;\n");
        out.push_str("    if (lx_setjmp(_lx_fn.jb) != 0) {\n");
        out.push_str("        lx_panic_note(&_lx_rep);\n");
        // 展开到哪一层由 `_lx_st` 记录：块入口赋本层号，块尾退回外层号
        out.push_str("        switch (_lx_st) {\n");
        for (st, fid, err) in &ff.cases {
            // 错误路径 §5.2：`errdefer` 只在展开来路上跑，标志只能在分派表里置位
            let set = if *err {
                format!("_lx_e{fid} = 1; ")
            } else {
                String::new()
            };
            out.push_str(&format!("        case {st}: {set}goto _lx_clean_{fid};\n"));
        }
        // 展开分派兜底（§9 阶段 5）：`_lx_st` 合法值只有两种——0（panic 打在
        // 函数体顶层，不在任何带帧块里）和某个 case 的号。落到别的号说明记录与
        // 分派表脱节，那是编译器 bug；以前这里默默 `goto _lx_clean_fn`，会把本该
        // 跑的那层清理整段跳过，出错现场一片安静。改成当场中止并报出函数名与号。
        // 不用 `assert`：release 构建（`NDEBUG`）下会被抹掉，兜底不能依赖它。
        out.push_str("        default:\n");
        out.push_str("            if (_lx_st == 0) goto _lx_clean_fn;\n");
        out.push_str("            goto _lx_bad_st;\n");
        out.push_str("        }\n");
        out.push_str("    }\n");
        // 形参声明段：单帧启用后搬进 `_lx_fn` 的值槽（收摄 volatile）
        out.push_str(&param_decls);
        out.push_str(&body.replace(ST_SET_OPEN, "").replace(ST_SET_CLOSE, ""));
        out = out.replace(POP_FN_TOKEN, "lx_unwind_top = _lx_fn.prev;");
        // 展开跑到函数出口：先把 `_lx_fn` 弹回去（重复赋值是幂等的），再交给调用者
        // 正常跑完的函数体直直落到这里，不能被下面的兜底块拦截
        out.push_str("    goto _lx_clean_fn;\n");
        out.push_str("_lx_bad_st:;\n");
        out.push_str("    fprintf(stderr, \"panic: 单帧展开分派号越界：%s 的 _lx_st=%d 不在分派表里（编译器 bug）\\n\", __func__, (int)_lx_st);\n");
        out.push_str("    abort();\n");
        out.push_str("_lx_clean_fn:;\n");
        out.push_str("    lx_unwind_top = _lx_fn.prev;\n");
        out.push_str("    LX_RETHROW_IF_PANICKING();\n");
        out
    }

    /// ③ §9 阶段 5：把 `ST_SET_OPEN`/`ST_SET_CLOSE` 之间的占位语句整段删掉
    /// （函数里没有 `_lx_st` 这个变量时用）。
    fn strip_st_placeholders(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(i) = rest.find(ST_SET_OPEN) {
            out.push_str(&rest[..i]);
            let after = &rest[i + ST_SET_OPEN.len()..];
            match after.find(ST_SET_CLOSE) {
                Some(j) => rest = &after[j + ST_SET_CLOSE.len()..],
                None => {
                    out.push_str(after);
                    return out;
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// ③ §9 阶段 5：进入一段「GNU 语句表达式」生成区。里面的块**不能**当 `goto`
    /// 目标——跳进去会跳过表达式自己的声明（`__extension__ ({ ... })` 的作用域），
    /// 所以这一整段仍走阶段 4 的「逐块压栈」形态。
    fn in_stmt_expr<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.fn_frame.region += 1;
        let r = f(self);
        self.fn_frame.region -= 1;
        r
    }

    fn gen_block_impl(&mut self, b: &Block, tail_is_return: bool) -> String {
        // ③ §9 阶段 4：空帧裁剪。判据只看块的语法形态（见 `block_needs_frame`），
        // 必须**在生成块体之前**定下来：块体里的 `return` / `break` / `continue` / `?`
        // 会在生成途中调 `restore_unwind_to`，它得知道本层到底压没压栈。
        let frameless = !block_needs_frame(b);
        // ③ §9 阶段 5：本层走不走「函数级单帧」。函数体默认走；被排除的生成区
        // （GNU 语句表达式内部：`goto` 不能跳进去）仍旧逐块压栈。
        let one_frame = self.fn_frame.single && self.fn_frame.region == 0;
        // 展开分派号：只给真需要帧的层发，函数内从 1 递增（0 = 不在任何块帧里）
        let st = if !frameless && one_frame {
            self.fn_frame.next_st += 1;
            self.fn_frame.next_st
        } else {
            0
        };
        // C 侧块本身有 `{ }` 作用域，但 self.env / var_expr / var_cell 是跨语句的表，
        // 必须一起存回。否则块内的同名绑定会在块结束后继续污染外层：
        // 名字解析到已出作用域的槽位，或者按块内的类型去打印块外的变量。
        let saved_env = self.env.clone();
        let saved_var_expr = self.var_expr.clone();
        let saved_var_cell = self.var_cell.clone();
        self.defers.push(Vec::new());
        self.cleanups.push(Vec::new());
        self.block_flags.push(Vec::new());
        self.unwind_depth += 1;
        // ③ §9 阶段 1：值槽区先要一个块内唯一的占位符——字段是边生成边登记的
        // （`let` 声明点才知道谁要进链），而编号必须等块体生成完再分配：
        // 阶段 0 的取号点就在那里，提前取号会让 `block_id` 整体偏移，
        // 所有生成的 C 名字（`_lx_u*` / `_ret*` / `m_loop*` / `_cell_*`）跟着变。
        // 块体里的占位符在块尾统一换成真编号。
        let fr_token = format!("\u{1}fr{}", self.fr_seq);
        self.fr_seq += 1;
        self.fr_stack.push(FrCtx {
            token: fr_token.clone(),
            fields: Vec::new(),
            frameless,
            chained: !one_frame,
            st,
        });
        let mut s = String::new();
        // ③ §9 阶段 4：裁掉的层连 GC 作用域一起省。展开路径不会再回到本块执行
        // `lx_gc_scope_pop()`，留着 push 就会在 `lx_gc_t.mstack` 上白留一格
        // （每展开一次长一格，长到把活根挤掉就是过度保活）；而判据保证本块不登记
        // 任何根，所以「当它不存在」与「push 了必定有人 pop」完全等价。
        if !frameless {
            self.gc_scope_outer();
        }
        let n = b.stmts.len();
        for (i, st) in b.stmts.iter().enumerate() {
            if tail_is_return && i + 1 == n && self.ret != CTy::Unit {
                if let StmtKind::Expr { expr, semi: false } = &st.kind {
                    if !matches!(expr.kind, ExprKind::Block(_)) {
                        self.gen_return(Some(expr), &mut s);
                        continue;
                    }
                }
            }
            s.push_str(&self.gen_stmt(st));
        }
        let fr = self.fr_stack.pop().unwrap_or(FrCtx {
            token: fr_token.clone(),
            fields: Vec::new(),
            frameless,
            chained: !one_frame,
            st,
        });
        let mut clean = String::new();
        let has_err = self
            .defers
            .last()
            .is_some_and(|sc| sc.iter().any(|d| d.is_error));
        if frameless {
            // ③ §9 阶段 4：复核「本块真的一条清理都没登记」。这是编译器自身的不变量，
            // 破了必须当场炸掉（release 版同样生效），而不是静默少跑清理。
            let scope = self.defers.pop().unwrap_or_default();
            assert!(
                scope.is_empty(),
                "§9 阶段 4：被裁成空帧的块登记了清理：{:?}",
                scope.iter().map(|d| d.text.as_str()).collect::<Vec<_>>()
            );
            let drops = self.cleanups.pop().unwrap_or_default();
            assert!(
                drops.is_empty(),
                "§9 阶段 4：被裁成空帧的块登记了 {} 条局部量释放",
                drops.len()
            );
            assert!(
                fr.fields.is_empty(),
                "§9 阶段 4：被裁成空帧的块登记了帧值槽：{:?}",
                fr.fields
                    .iter()
                    .map(|(n, _)| n.as_str())
                    .collect::<Vec<_>>()
            );
            // 收尾与不裁时是同一段代码：对「没有清理」的报告是空操作，
            // 只是本块没有帧要出链。
            let indent = self.indent();
            let _ = writeln!(clean, "{indent}lx_cleanup_flush(&_lx_rep);");
            let _ = writeln!(clean, "{indent}LX_RETHROW_IF_PANICKING();");
        } else {
            let rel = if fr.fields.is_empty() {
                None
            } else {
                Some(format!("lx_frame_release(&_lx_u{fr_token});"))
            };
            let err_flag = if has_err {
                Some(format!("_lx_e{fr_token}"))
            } else {
                None
            };
            self.finish_defer_scope(&mut clean, rel.as_deref(), err_flag.as_deref());
        }
        let flags = self.block_flags.pop().unwrap_or_default();
        if frameless {
            assert!(
                flags.is_empty(),
                "§9 阶段 4：被裁成空帧的块登记了已初始化标志：{flags:?}"
            );
        }
        self.unwind_depth -= 1;
        self.env = saved_env;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        // ③ §9 阶段 1：取号点与阶段 0 完全一致（块体之后、发前言之前）。
        // 没进链的块占位符不会出现在任何输出里，生成的 C 一字不改。
        let fid = self.block_id;
        self.block_id += 1;
        if !frameless && one_frame {
            // ③ §9 阶段 5：登记到函数入口的展开分派表
            self.fn_frame.cases.push((st, fid, has_err));
        }
        let s = s.replace(&fr_token, &fid.to_string());
        let clean = clean.replace(&fr_token, &fid.to_string());
        // ② §5.1 作用域降落垫：本块的清理序列只写一份，正常退出与 Panic 展开
        // 走同一段代码（C 层靠 if/else 自然落到清理序列，不需要 goto）。
        let indent = self.indent();
        let mut out = String::new();
        // ③ §9 阶段 4：被裁成空帧的层没有任何帧装置——没有声明、没有 prev/top、
        // 没有 GC 作用域、没有降落垫，块尾也没有 `_lx_clean_*` 与出链（判据见
        // `block_needs_frame`）。
        if !frameless {
            // §5.1：标志必须在 `goto _lx_clean_*` 之前初始化，否则跳过去拿到的是垃圾。
            // 声明放在块的 setjmp 装置前面，展开与正常退出共用同一批标志。
            // 必须 `volatile`：C 规定 setjmp 与 longjmp 之间被修改的非 volatile 自动
            // 变量，longjmp 之后值不确定（clang -O2 会把它回收成 setjmp 时的 0，
            // 于是展开路径漏掉全部析构；-O0 反而"能跑"，是最容易骗过测试的那种坑）。
            if !flags.is_empty() {
                let _ = writeln!(
                    out,
                    "{indent}volatile unsigned char {} = 0;",
                    flags.join(" = 0, ")
                );
            }
            // ③ §9 阶段 5 + 错误路径 §5.2：单帧下 `_lx_e{fid}` 要能被函数入口的分派表
            // 置位，只能提到函数作用域（声明见 `fn_frame_finish`）；块作用域版本在
            // 单帧函数里不声明，改用块入口复位。
            if has_err {
                if one_frame {
                    let _ = writeln!(out, "{indent}_lx_e{fid} = 0;");
                } else {
                    let _ = writeln!(out, "{indent}volatile unsigned char _lx_e{fid} = 0;");
                }
            }
            // ③ §9 阶段 5：函数级单帧下空负载块连帧头都不存
            if !one_frame || !fr.fields.is_empty() {
                let _ = writeln!(out, "{indent}lx_unwind_frame _lx_u{fid};");
            }
            if !one_frame && fr.fields.is_empty() {
                let _ = writeln!(out, "{indent}_lx_u{fid}.prev = lx_unwind_top;");
                let _ = writeln!(out, "{indent}lx_unwind_top = &_lx_u{fid};");
            } else if !fr.fields.is_empty() {
                // ③ §9 阶段 1：只含「本块要进链的槽位」的结构体，值槽落在帧 arena
                let _ = writeln!(out, "{indent}typedef struct lx_frg_{fid} {{");
                for (fname, ft) in &fr.fields {
                    let _ = writeln!(out, "{indent}    {};", payload_field_decl(ft, fname));
                }
                let _ = writeln!(out, "{indent}}} lx_frg_{fid};");
                // ③ §9 阶段 5：单帧形态只分值槽、不压链；指针本身必须 volatile
                // （函数入口的 setjmp 早于这次赋值，C11 7.13.2.1 下非 volatile 自动
                // 变量在 longjmp 后值不确定；指向的值槽在静态 arena 里，不受影响）。
                let ptr = if one_frame { "* volatile " } else { "*" };
                let enter = if one_frame {
                    "lx_slot_enter"
                } else {
                    "lx_frame_enter"
                };
                let _ = writeln!(
                    out,
                    "{indent}lx_frg_{fid} {ptr}_fr{fid} = (lx_frg_{fid} *){enter}(&_lx_u{fid}, sizeof(lx_frg_{fid}));"
                );
            }
            let _ = writeln!(out, "{indent}lx_gc_scope_push();");
            if one_frame {
                // ③ §9 阶段 5：降落垫与展开分派都在函数入口，这里只记「活在哪个层」
                let _ = writeln!(out, "{indent}_lx_st = {st};");
            } else {
                let _ = writeln!(out, "{indent}if (lx_setjmp(_lx_u{fid}.jb) != 0) {{");
                let _ = writeln!(out, "{indent}    lx_panic_note(&_lx_rep);");
                if has_err {
                    let _ = writeln!(out, "{indent}    _lx_e{fid} = 1;");
                }
                let _ = writeln!(out, "{indent}    goto _lx_clean_{fid};");
                let _ = writeln!(out, "{indent}}}");
            }
        }
        out.push_str(&s);
        if !frameless {
            let _ = writeln!(out, "{indent}_lx_clean_{fid}:;");
            // ③ §9 阶段 5：本块退出（正常或展开）后，活层回到外层最近的有帧层；
            // 外层没有了就是 0（= 不在任何块帧里）。
            let outer_st = self
                .fr_stack
                .iter()
                .rev()
                .find(|f| !f.frameless && f.st != 0)
                .map(|f| f.st)
                .unwrap_or(0);
            if one_frame {
                let _ = writeln!(out, "{indent}_lx_st = {outer_st};");
            } else if fr.fields.is_empty() {
                let _ = writeln!(out, "{indent}lx_unwind_top = _lx_u{fid}.prev;");
            } else {
                // 出链只动控制流；值槽留到清理跑完再回收（见 finish_defer_scope 的 release）
                let _ = writeln!(out, "{indent}lx_frame_pop();");
            }
        }
        out.push_str(&clean);
        out
    }

    /// `expr catch (e) { … }`（错误路径设计稿 §4.2）：自带降落垫的语句表达式。
    ///
    /// 生成形状：
    ///
    /// ```text
    /// __extension__ ({
    ///     <T> _v;                                  /* 结果槽，两条路径都先写后读 */
    ///     lx_unwind_frame _lx_cN;
    ///     _lx_cN.prev = lx_unwind_top;
    ///     lx_unwind_top = &_lx_cN;
    ///     if (lx_setjmp(_lx_cN.jb) == 0) {
    ///         _v = <左侧表达式>;
    ///         lx_unwind_top = _lx_cN.prev;
    ///     } else {
    ///         lx_panic_note(&_lx_rep);
    ///         lx_unwind_top = _lx_cN.prev;
    ///         lx_panicking = 0;                    /* 只在 catch 入口复位 */
    ///         _v = <catch 块>;
    ///     }
    ///     _v;
    /// })
    /// ```
    ///
    /// 三个踩准的点（§4.2）：`lx_panicking = 0` 只在 else 分支入口；结果槽不必
    /// `volatile`（长跳转后先赋值再读，不存在残值）；绑定 `e` 直接映到
    /// `lx_panic_msg`（GC 根持有、不复制、也不产生要登记根的栈槽）。
    fn gen_catch_value(
        &mut self,
        e: &Expr,
        operand: &Expr,
        bind: Option<&str>,
        block: &Block,
        expected: Option<CTy>,
    ) -> (String, Option<CTy>) {
        // 类型来源三选一：期望类型 → 左值静态类型 → catch 块的尾类型。
        // 最后一档兜的是「左侧发散」`{ return 5 } catch { 0 }`：左值没有值类型，
        // 而 sema 已按「发散时整体取块类型」定过口径（§4.1 规则 2）。
        let vt = match expected
            .clone()
            .or_else(|| self.peek_ty(operand))
            .or_else(|| self.peek_block_tail(block))
        {
            Some(t) => t,
            None => {
                self.err(
                    "LX0251",
                    "代码生成无法推断 `catch` 左值的类型（给 `let` 加类型标注）",
                    e.span,
                );
                CTy::I32
            }
        };
        let unit = matches!(vt, CTy::Unit);
        let arr = match &vt {
            CTy::Array(elem, Some(n)) => Some((elem.c(), *n)),
            _ => None,
        };
        let fid = self.block_id;
        self.block_id += 1;
        let ind = self.indent();
        let inner = format!("{ind}    ");
        let mut out = String::from("__extension__ ({\n");
        if !unit {
            match &arr {
                // 数组不能整体赋值：声明带维长，落值走 memcpy
                Some((elem, n)) => {
                    let _ = writeln!(out, "{inner}{elem} _v{fid}[{n}];");
                }
                None => {
                    let _ = writeln!(out, "{inner}{} _v{fid};", vt.c_slot());
                }
            }
        }
        let _ = writeln!(out, "{inner}lx_unwind_frame _lx_c{fid};");
        let _ = writeln!(out, "{inner}_lx_c{fid}.prev = lx_unwind_top;");
        let _ = writeln!(out, "{inner}lx_unwind_top = &_lx_c{fid};");
        let _ = writeln!(out, "{inner}if (lx_setjmp(_lx_c{fid}.jb) == 0) {{");
        // 左侧表达式按「本层已经压栈」生成：体内 `return` / `break` / `?`
        // 靠 `fr_stack` 里这一层把 `lx_unwind_top` 一起退掉，否则会把死帧
        // 留在链上，后续 panic 一跳就跳进已返回的栈。
        let saved_env = self.env.clone();
        let saved_var_expr = self.var_expr.clone();
        let saved_var_cell = self.var_cell.clone();
        self.fr_stack.push(FrCtx {
            token: String::new(),
            fields: Vec::new(),
            frameless: false,
            // `catch` 边界自带降落垫（上方 `_lx_c{fid}`），体内 `return` 直接退链，
            // 不进函数级单帧的分派表
            chained: true,
            st: 0,
        });
        self.depth += 1;
        let (x, xt) = self.expr_expect(operand, if unit { None } else { Some(vt.clone()) });
        self.depth -= 1;
        self.fr_stack.pop();
        self.depth += 1;
        if unit {
            let _ = writeln!(out, "{inner}    {x};");
        } else if let Some((elem, _)) = &arr {
            let _ = writeln!(
                out,
                "{inner}    memcpy((void *)_v{fid}, (const void *)({x}), sizeof(_v{fid}));"
            );
            let _ = elem;
        } else {
            let _ = writeln!(out, "{inner}    _v{fid} = {};", coerce(&xt, &vt, x));
        }
        let _ = writeln!(out, "{inner}    lx_unwind_top = _lx_c{fid}.prev;");
        let _ = writeln!(out, "{inner}}} else {{");
        let _ = writeln!(out, "{inner}    lx_panic_note(&_lx_rep);");
        let _ = writeln!(out, "{inner}    lx_unwind_top = _lx_c{fid}.prev;");
        let _ = writeln!(out, "{inner}    lx_panicking = 0;");
        if let Some(name) = bind {
            // 载荷直接借用 `lx_panic_msg`（GC 根持有，不复制、也没有新的栈槽要登记根）
            self.env.insert(name.to_string(), CTy::Str);
            self.var_expr
                .insert(name.to_string(), "lx_panic_msg".into());
        }
        let (bx, bt) =
            self.gen_block_value(block, if unit { None } else { Some(vt.clone()) }, e.span);
        if unit {
            let _ = writeln!(out, "{inner}    {bx};");
        } else if arr.is_some() {
            let _ = writeln!(
                out,
                "{inner}    memcpy((void *)_v{fid}, (const void *)({bx}), sizeof(_v{fid}));"
            );
        } else {
            let _ = writeln!(out, "{inner}    _v{fid} = {};", coerce(&bt, &vt, bx));
        }
        self.depth -= 1;
        self.env = saved_env;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        let _ = writeln!(out, "{inner}}}");
        if !unit {
            let _ = writeln!(out, "{inner}_v{fid};");
        }
        out.push_str(&format!("{ind}}})"));
        (out, Some(vt))
    }

    /// 把块当表达式求值（match 分支 `{ ... }` / 块值）
    /// 末尾未写分号的表达式作为值，整体是 GNU 语句表达式。
    fn gen_block_value(
        &mut self,
        b: &Block,
        expected: Option<CTy>,
        span: Span,
    ) -> (String, Option<CTy>) {
        self.in_stmt_expr(|cg| cg.gen_block_value_inner(b, expected, span))
    }

    fn gen_block_value_inner(
        &mut self,
        b: &Block,
        expected: Option<CTy>,
        span: Span,
    ) -> (String, Option<CTy>) {
        let saved_env = self.env.clone();
        let saved_var_expr = self.var_expr.clone();
        let saved_var_cell = self.var_cell.clone();
        self.defers.push(Vec::new());
        self.cleanups.push(Vec::new());
        let var = format!("m_blk{}", self.block_id);
        self.block_id += 1;
        let ret = expected.clone();
        let mut code = String::from("__extension__ ({\n");
        self.gc_scope_anon(&mut code);
        let mut gc_closed = false;
        if let Some(w) = &ret {
            let _ = writeln!(code, "    {} {};", w.c(), var);
        }
        self.depth += 1;
        let n = b.stmts.len();
        let mut val_ty = None;
        // 无期望类型时也把尾表达式收进临时量，供块尾清理之后交出（见下方）
        let mut tail_var = false;
        for (i, st) in b.stmts.iter().enumerate() {
            if i + 1 == n {
                if let StmtKind::Expr { expr, semi: false } = &st.kind {
                    self.gc_scope_close(&mut code);
                    gc_closed = true;
                    let (x, t) = self.expr_expect(expr, ret.clone());
                    if let Some(w) = &ret {
                        let _ = writeln!(code, "{} = {};", var, coerce(&t, w, x));
                        val_ty = Some(w.clone());
                    } else if let Some(ty) = t.clone().filter(|ty| *ty != CTy::Unit) {
                        // 没有期望类型时，块值类型就是尾表达式的类型，供外层 `let x = { .. }` 推断。
                        // 但块尾还会补 defer 清理与 rethrow（§5.1 / §9.4），尾表达式不再是
                        // 最后一句，整个语句表达式会降成 void（C 报 "initializing ... with void"），
                        // 所以先落到临时量，清理跑完再交出去。
                        let _ = writeln!(code, "{} {};", ty.c(), var);
                        let _ = writeln!(code, "{} = {};", var, x);
                        val_ty = Some(ty);
                        tail_var = true;
                    } else {
                        let _ = writeln!(code, "{}{};", self.indent(), x);
                        val_ty = t;
                    }
                    continue;
                }
            }
            code.push_str(&self.gen_stmt(st));
        }
        if !gc_closed {
            self.gc_scope_close(&mut code);
        }
        self.finish_defer_scope(&mut code, None, None);
        self.depth -= 1;
        // 块尾有清理（defer / 局部量释放）时，尾表达式的赋值不是语句表达式的最后一句，
        // 必须再补一次 `var;` 把值交出去（否则整个块降为 void）
        if ret.is_some() || tail_var {
            let _ = writeln!(code, "    {};", var);
        }
        code.push_str("})");
        self.env = saved_env;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        let _ = span;
        (code, val_ty)
    }

    fn gen_stmt(&mut self, st: &Stmt) -> String {
        // §9.3：语句内登记的释放站点（let 局部量、临时值）都按语句位置还原
        let saved_span = self.site_span.replace(st.span.start);
        let s = self.gen_stmt_inner(st);
        self.site_span.set(saved_span);
        s
    }

    fn gen_stmt_inner(&mut self, st: &Stmt) -> String {
        let mut s = String::new();
        match &st.kind {
            StmtKind::Let { pat, ty, init, .. } => {
                // 错误路径设计稿 §7.1 第 2 条：`let _ = expr` 只求值、不绑定。
                // 语义与语句位置的裸表达式完全一致（托管值照常受 GC 管、`_` 不产生
                // 绑定也不进借用表），所以合成一条带分号的表达式语句交给同一条路径，
                // 临时值释放 / GC 根 / 清理保护边界都不用再写一遍。
                // 类型标注（`let _: T = …`）在这里不参与推断——结果反正被丢弃。
                if matches!(pat, Pat::Wild) {
                    let synth = Stmt {
                        kind: StmtKind::Expr {
                            expr: init.clone(),
                            semi: true,
                        },
                        span: st.span,
                    };
                    return self.gen_stmt_inner(&synth);
                }
                let annotated = ty.as_ref().and_then(|t| self.cty_of(t));
                let (e, inferred) = self.expr_expect(init, annotated.clone());
                let want = annotated.or(inferred);
                let Some(t) = want else {
                    self.err("LX0251", "代码生成无法推断变量类型", st.span);
                    return s;
                };
                // `let (a, b) = expr`：先落到临时变量，再按模式拆开绑定
                if matches!(pat, Pat::Tuple(_) | Pat::Struct { .. }) {
                    self.block_id += 1;
                    let tmp = format!("__tup{}", self.block_id);
                    let _ = writeln!(s, "{}{} {} = {};", self.indent(), t.c(), tmp, e);
                    let indent = self.indent();
                    let (conds, binds) = self.bind_pat_at(&pat, &t, &tmp, &indent, st.span);
                    if !conds.is_empty() {
                        self.err(
                            "LX0251",
                            "`let` 模式必须对所有值成立，不能包含字面量判断",
                            st.span,
                        );
                    }
                    s.push_str(&binds);
                    self.gc_root(&mut s, &t, &tmp);
                    return s;
                }
                let Pat::Binding(name) = pat else {
                    self.err("LX0251", "代码生成暂不支持复杂 let 模式", st.span);
                    return s;
                };
                // M7：状态机体——局部量提升进 env，无 C 声明、无栈根登记；
                // drop 站点照常登记（引用 env 字段，Ready 尾统一发射）
                if self.sm.is_some() {
                    let slot = self.declare_slot(name, &t);
                    self.mark_moves_in_expr(init);
                    let flag = self.register_drop_local_flag(name, &slot, &t);
                    match self.unit_pre_stmt(&self.indent(), &t, &e) {
                        Some(pre) => {
                            s.push_str(&pre);
                            let _ = writeln!(s, "{}{} = 0;", self.indent(), slot);
                        }
                        None => {
                            let _ = writeln!(s, "{}{} = {};", self.indent(), slot, e);
                        }
                    }
                    if let Some(f) = &flag {
                        let _ = writeln!(s, "{}{} = 1;", self.indent(), f);
                    }
                    return s;
                }
                let slot = self.declare_slot(name, &t);
                if self.captured_now.contains(name) {
                    self.cell_id += 1;
                    let cell = format!("_cell_{}_{}", name, self.cell_id);
                    let decl = self.cell_decl(&t, name, &cell);
                    let _ = writeln!(
                        s,
                        "{}{} = lx_gc_alloc(sizeof(*{}));",
                        self.indent(),
                        decl,
                        cell
                    );
                    let _ = writeln!(s, "{}lx_gc_keep({});", self.indent(), cell);
                    match &t {
                        CTy::Array(..) => {
                            let _ = writeln!(
                                s,
                                "{}memcpy(*{}, {}, sizeof(*{}));",
                                self.indent(),
                                cell,
                                e,
                                cell
                            );
                        }
                        _ => {
                            let _ = writeln!(s, "{}*{} = {};", self.indent(), cell, e);
                        }
                    }
                    self.var_expr.insert(name.clone(), format!("(*{cell})"));
                    self.var_cell.insert(name.clone(), cell);
                    return s;
                }
                // ③ §9 阶段 1：清理路径触达的聚合量搬进帧值槽（静态存储期，
                // longjmp 之后读到的必定是最后写进去的值）。
                let payload = self.payload_home(name, &slot, &t);
                if let Some(pe) = &payload {
                    self.var_expr.insert(name.to_string(), pe.clone());
                }
                self.mark_moves_in_expr(init);
                // §7.3：`drop()` 体顶层的局部量已 hoist 到函数顶部声明，
                // 这里只做赋值并置「已初始化」标志，释放统一在出口执行
                if self.depth == 1
                    && let Some(i) = self.drop_hoist.as_ref().and_then(|h| h.get(&slot)).copied()
                {
                    match self.unit_pre_stmt(&self.indent(), &t, &e) {
                        Some(pre) => {
                            s.push_str(&pre);
                            let _ = writeln!(s, "{}{} = 0;", self.indent(), slot);
                        }
                        None => {
                            let _ = writeln!(s, "{}{} = {};", self.indent(), slot, e);
                        }
                    }
                    let _ = writeln!(s, "{}_lx_h{i} = 1;", self.indent());
                    self.gc_root(&mut s, &t, &slot);
                    return s;
                }
                let slot_ref = self
                    .var_expr
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| slot.clone());
                let flag = self.register_drop_local_flag(name, &slot_ref, &t);
                if let Some(pe) = &payload {
                    // 值槽：只赋值，不再声明 C 局部量
                    match &t {
                        CTy::Array(elem, Some(n)) => match array_init_brace(&e, elem, *n) {
                            // C 里数组不能整体赋值，值槽只能 memcpy
                            Some(init) => {
                                let _ = writeln!(
                                    s,
                                    "{}memcpy({pe}, ({}[{}]){}, sizeof {pe});",
                                    self.indent(),
                                    elem.c(),
                                    n,
                                    init
                                );
                            }
                            None => {
                                let _ = writeln!(
                                    s,
                                    "{}memcpy({pe}, {}, sizeof {pe});",
                                    self.indent(),
                                    e
                                );
                            }
                        },
                        _ => {
                            let _ = writeln!(s, "{}{} = {};", self.indent(), pe, e);
                        }
                    }
                    self.gc_root(&mut s, &t, pe);
                    if let Some(f) = &flag {
                        let _ = writeln!(s, "{}{} = 1;", self.indent(), f);
                    }
                    return s;
                }
                match &t {
                    CTy::Closure { .. } => {
                        let _ = writeln!(s, "{}lx_closure {slot} = {e};", self.indent());
                    }
                    CTy::Array(elem, Some(n)) => {
                        if let Some(init) = array_init_brace(&e, elem, *n) {
                            let _ =
                                writeln!(s, "{}{} {slot}[{n}] = {init};", self.indent(), elem.c());
                        } else {
                            let _ = writeln!(s, "{}{} {slot}[{n}];", self.indent(), elem.c());
                            let _ =
                                writeln!(s, "{}memcpy({slot}, {e}, sizeof {slot});", self.indent());
                        }
                    }
                    _ => match self.unit_pre_stmt(&self.indent(), &t, &e) {
                        Some(pre) => {
                            s.push_str(&pre);
                            let _ = writeln!(
                                s,
                                "{}{}{} {slot} = 0;",
                                self.indent(),
                                self.decl_q(&slot, &t),
                                t.c_slot()
                            );
                        }
                        None => {
                            let _ = writeln!(
                                s,
                                "{}{}{} {slot} = {e};",
                                self.indent(),
                                self.decl_q(&slot, &t),
                                t.c_slot()
                            );
                        }
                    },
                }
                self.gc_root(&mut s, &t, &slot);
                // §5.1：赋值落地才算「已初始化」，展开时只释放到这一步的槽位
                if let Some(f) = &flag {
                    let _ = writeln!(s, "{}{} = 1;", self.indent(), f);
                }
            }
            StmtKind::Assign { place, op, value } => {
                self.mark_moves_in_expr(value);
                let (l, lt) = self.expr(place);
                // 赋值的右侧按左侧类型取宽：`v[1] = 18446744073709551615` 字面量
                // 必须落成 `UINT64_C(...)`，否则在 C 里当有符号字面量报溢出警告
                let (r, _) = if lt.is_some() {
                    self.expr_expect(value, lt)
                } else {
                    self.expr(value)
                };
                let o = match op {
                    AssignOp::Assign => "=",
                    AssignOp::Add => "+=",
                    AssignOp::Sub => "-=",
                    AssignOp::Mul => "*=",
                    AssignOp::Div => "/=",
                };
                let _ = writeln!(s, "{}{} {} {};", self.indent(), l, o, r);
            }
            StmtKind::Defer(e) | StmtKind::ErrDefer(e) => {
                let is_error = matches!(&st.kind, StmtKind::ErrDefer(_));
                // §9.3：defer 也占一个站点——清理期记录要能指回 `defer` 那一行
                let site = self.site_label(
                    e.span.start,
                    "",
                    "",
                    if is_error { "errdefer" } else { "defer" },
                );
                // ③ §5.1：defer 体这一段决定槽位要不要 `volatile`，发射期在
                // 这里记「真正按值读了谁」，当场跟预扫描结果对账。
                let saved_in_defer = std::mem::replace(&mut self.in_defer_body, true);
                let saved_seen = std::mem::take(&mut self.seen_byval);
                let (mut x, ty) = self.expr(e);
                self.in_defer_body = saved_in_defer;
                self.check_defer_reads();
                self.seen_byval = saved_seen;
                // §6.5：`defer x.close()` 的失败写进当前作用域的清理报告
                if let Some(w) = self.defer_close_record(e, &x, ty.as_ref()) {
                    x = w;
                }
                if let Some(scope) = self.defers.last_mut() {
                    scope.push(DeferItem {
                        site,
                        text: x,
                        is_error,
                    });
                }
            }
            StmtKind::Return(e) => self.gen_return(e.as_ref(), &mut s),
            StmtKind::Expr { expr, .. } => {
                self.mark_moves_in_expr(expr);
                match &expr.kind {
                    ExprKind::If {
                        cond,
                        then_block,
                        else_,
                    } => s.push_str(&self.gen_if_chain(cond, then_block, else_.as_deref(), true)),
                    ExprKind::Block(b) => {
                        let _ = writeln!(s, "{}{{", self.indent());
                        self.depth += 1;
                        s.push_str(&self.gen_stmt_block(b));
                        self.depth -= 1;
                        let _ = writeln!(s, "{}}}", self.indent());
                    }
                    ExprKind::Match { .. } => {
                        let (c, _) = self.gen_match(expr, None, st.span);
                        let _ = writeln!(s, "{}{};", self.indent(), c);
                    }
                    _ => {
                        let (e, t) = self.expr(expr);
                        // 有值表达式作语句时结果被丢弃：非 void 转一次 void，
                        // 避免 cc 的 -Wunused-value 噪声（嵌套块里的结果被
                        // 语句表达式“用”了，展平进 case 后没有这个掩护）。
                        let non_void = t.as_ref().is_some_and(|t| !matches!(t, CTy::Unit));
                        // §4.3：语句结束时释放临时拥有值。place 表达式（局部量、字段、下标）
                        // 指向既有存储，不是临时值，不能被释放。
                        let mut bare = expr;
                        while let ExprKind::Group(inner) = &bare.kind {
                            bare = inner;
                        }
                        // `()` 的槽位读出来是 1 字节占位值（`v_x`、`e->v_x`），语言层
                        // 是 unit 但 C 侧是普通值，同样要转一次才不报 -Wunused-value；
                        // `()` 的函数调用本身是 void，不用转。
                        let unit_place =
                            matches!(t.as_ref(), Some(CTy::Unit)) && is_place_expr(bare);
                        let tmp_ty = t
                            .filter(|t| self.needs_release(t))
                            .filter(|_| !is_place_expr(bare));
                        if let Some(t) = tmp_ty {
                            self.block_id += 1;
                            let tmp = format!("_tmp{}", self.block_id);
                            let decl = match &t {
                                CTy::Closure { .. } => format!("lx_closure {tmp}"),
                                CTy::Array(elem, Some(n)) => format!("{} {tmp}[{n}]", elem.c()),
                                _ => format!("{} {tmp}", t.c()),
                            };
                            let _ = writeln!(s, "{}{decl} = {e};", self.indent());
                            let indent = self.indent();
                            let mut dropped = Vec::new();
                            self.emit_drop_of(&mut dropped, &tmp, "", &t, &[], "&_lx_rep");
                            // §4.3 语句末尾的临时值：登记成根再释放，理由同 `emit_drops_rooted`
                            let _ = writeln!(s, "{indent}lx_gc_scope_push();");
                            if self.needs_root(&t) {
                                let _ = writeln!(
                                    s,
                                    "{indent}lx_gc_push(&{tmp}, sizeof({tmp}) / sizeof(void *));"
                                );
                            }
                            // §5.1：临时值的释放同样套保护边界，Panic 不得吞掉后续清理
                            for line in &dropped {
                                let _ = writeln!(
                                    s,
                                    "{indent}{}",
                                    Self::guard_call("_lx_rep", line.site, &line.text)
                                );
                            }
                            let _ = writeln!(s, "{indent}lx_gc_scope_pop();");
                        } else {
                            // 块表达式（`?`、`match` 等）作语句时结果被丢弃，
                            // 显式转 void，避免 cc 的 -Wunused-value 噪声
                            let stmt = if non_void || unit_place || e.starts_with("__extension__") {
                                format!("(void)({e})")
                            } else {
                                e
                            };
                            let _ = writeln!(s, "{}{};", self.indent(), stmt);
                        }
                    }
                }
            }
            StmtKind::While { cond, body } => {
                let c = self.cond_string(cond);
                let _ = writeln!(s, "{}while {} {{", self.indent(), c);
                self.depth += 1;
                let (lb, brk_id) = self.gen_loop_body(body);
                s.push_str(&lb);
                self.depth -= 1;
                let _ = writeln!(s, "{}}}", self.indent());
                let _ = writeln!(s, "{}lx_brk_{}: ;", self.indent(), brk_id);
            }
            StmtKind::Loop(body) => {
                let _ = writeln!(s, "{}while (1) {{", self.indent());
                self.depth += 1;
                let (lb, brk_id) = self.gen_loop_body(body);
                s.push_str(&lb);
                self.depth -= 1;
                let _ = writeln!(s, "{}}}", self.indent());
                let _ = writeln!(s, "{}lx_brk_{}: ;", self.indent(), brk_id);
            }
            StmtKind::For {
                pat,
                index_pat,
                iter,
                body,
            } => {
                // `for k, v in m` / `for (k, v) in m` / `for pair in m`：Map 直接迭代。
                // 语义层已把元素定成 `pairs()` 的 `(K, V)`（双绑定 = 键、值），这里把
                // 源换成 `m.pairs()`、双绑定合成元组模式，再走下面既有的「迭代器」
                // 分支——不新增一条遍历生成路径，借用/GC/`break`/`continue` 全部复用。
                // Set 不走这里：它在 C 侧同样是 `lx_map_K_bool`，`peek_ty` 分不出
                // 两者，而 Set 的元素是裸键不是对；Set 继续用 `s.iter()`。
                if let Some(CTy::Map(..)) = self.peek_ty(iter) {
                    let pairs_call = Expr {
                        kind: ExprKind::Call {
                            callee: Box::new(Expr {
                                kind: ExprKind::Field {
                                    base: Box::new(iter.clone()),
                                    name: "pairs".into(),
                                },
                                span: iter.span,
                            }),
                            args: Vec::new(),
                        },
                        span: iter.span,
                    };
                    let synth = Stmt {
                        kind: StmtKind::For {
                            pat: match index_pat {
                                Some(ip) => Pat::Tuple(vec![ip.clone(), pat.clone()]),
                                None => pat.clone(),
                            },
                            index_pat: None,
                            iter: pairs_call,
                            body: body.clone(),
                        },
                        span: st.span,
                    };
                    return self.gen_stmt_inner(&synth);
                }
                // `for x in 数组`（含数组字面量）：长度编译期已知，数组表达式在 C 里退化为首元素指针
                if let Some(CTy::Array(elem, Some(n))) = self.peek_ty(iter) {
                    let elem = *elem;
                    self.block_id += 1;
                    let ptr = format!("__a{}", self.block_id);
                    let idx = format!("__i{}", self.block_id);
                    self.block_id += 1;
                    let (b, _) = self.expr(iter);
                    let _ = writeln!(s, "{}{} *{} = ({});", self.indent(), elem.c(), ptr, b);
                    let _ = writeln!(
                        s,
                        "{}for (int64_t {} = 0; {} < {}; {} += 1) {{",
                        self.indent(),
                        idx,
                        idx,
                        n,
                        idx
                    );
                    let saved_env = self.env.clone();
                    let saved_var_expr = self.var_expr.clone();
                    let saved_var_cell = self.var_cell.clone();
                    let init = format!("{}[{}]", ptr, idx);
                    let indent = format!("{}    ", self.indent());
                    // 双绑定：下标就是循环计数器的当前值（体内 `__i{id}` 即本轮序号）。
                    if let Some(ip) = index_pat {
                        if !self.bind_for_pat(&mut s, ip, &CTy::I64, &idx, &indent, st.span) {
                            return s;
                        }
                    }
                    if !self.bind_for_pat(&mut s, pat, &elem, &init, &indent, st.span) {
                        return s;
                    }
                    self.depth += 1;
                    let (lb, brk_id) = self.gen_loop_body(body);
                    s.push_str(&lb);
                    self.depth -= 1;
                    let _ = writeln!(s, "{}}}", self.indent());
                    let _ = writeln!(s, "{}lx_brk_{}: ;", self.indent(), brk_id);
                    self.env = saved_env;
                    self.var_expr = saved_var_expr;
                    self.var_cell = saved_var_cell;
                    return s;
                }
                // `for x in 迭代器`：句柄绑到临时，逐次 next 到耗尽为止
                if self.is_iter_expr(iter) {
                    let (b, bt) = self.expr(iter);
                    let hn = match &bt {
                        Some(CTy::Named(n)) if self.iter_elem.contains_key(n) => n.clone(),
                        _ => {
                            self.err("LX0251", "代码生成拿不到迭代器的元素类型", st.span);
                            return s;
                        }
                    };
                    let elem = self.iter_elem[&hn].clone();
                    self.block_id += 1;
                    let id = self.block_id;
                    let h = format!("__h{id}");
                    let e = elem.c();
                    let _ = writeln!(s, "{}{hn} {h} = {b};", self.indent());
                    // 迭代器本身不带序号，双绑定要另开一个计数器。
                    let idx = format!("__i{id}");
                    if index_pat.is_some() {
                        let _ = writeln!(s, "{}int64_t {idx} = 0;", self.indent());
                    }
                    let _ = writeln!(s, "{}for (;;) {{", self.indent());
                    let _ = writeln!(
                        s,
                        "{}    {e} __x{id}; if (!{h}.nx({h}.st, &__x{id})) break;",
                        self.indent()
                    );
                    let saved_env = self.env.clone();
                    let saved_var_expr = self.var_expr.clone();
                    let saved_var_cell = self.var_cell.clone();
                    let init = format!("__x{id}");
                    let indent = format!("{}    ", self.indent());
                    // 先绑下标（读到的是本轮序号），再推进计数器。
                    if let Some(ip) = index_pat {
                        if !self.bind_for_pat(&mut s, ip, &CTy::I64, &idx, &indent, st.span) {
                            return s;
                        }
                        let _ = writeln!(s, "{indent}{idx} += 1;");
                    }
                    if !self.bind_for_pat(&mut s, pat, &elem, &init, &indent, st.span) {
                        return s;
                    }
                    self.depth += 1;
                    let (lb, brk_id) = self.gen_loop_body(body);
                    s.push_str(&lb);
                    self.depth -= 1;
                    let _ = writeln!(s, "{}}}", self.indent());
                    let _ = writeln!(s, "{}lx_brk_{}: ;", self.indent(), brk_id);
                    self.env = saved_env;
                    self.var_expr = saved_var_expr;
                    self.var_cell = saved_var_cell;
                    return s;
                }
                // `for x in Vec / 切片`：按索引遍历，元素拷出后绑定。
                //
                // 迭代对象不再要求是裸变量名：按**求值后的类型**分派，`Vec<T>` 或切片
                // 就收。于是方法返回值（`for x in s.split(",")`）、字段（`b.items`）、
                // 下标（`vv[0]`）、切片借用（`&v[0..2]`）、函数返回值（`make()`）都能
                // 直接当循环对象，不必先 `let` 一行。
                if let Some((b, seq_ty, elem)) = self.for_seq_operand(iter) {
                    // place 表达式（局部量/字段/下标/切片）指向既有存储：这里只复制一份
                    // 不拥有缓冲区的头部，缓冲区仍归源对象，不登记根也不释放。
                    // 临时值（方法/函数返回值）自带所有权，按「循环前先 `let` 一行」
                    // 处理：登记 GC 根 + 当前作用域末释放，于是 return / `?` 的每条出口
                    // 都由既有清理机制统一收尾，既不漏释放也不漏根。
                    // （状态机里局部量不在栈上，按原样只落临时，不登记根与释放）
                    let owned = !is_place_expr(iter) && self.sm.is_none();
                    let is_vec = matches!(seq_ty, CTy::Vec(_));
                    self.block_id += 1;
                    let id = self.block_id;
                    let idx = format!("__i{id}");
                    let tmp = if is_vec {
                        format!("__v{id}")
                    } else {
                        format!("__s{id}")
                    };
                    let tname = if is_vec {
                        self.ensure_vec(&elem)
                    } else {
                        self.ensure_slice(&elem)
                    };
                    let _ = writeln!(s, "{}{} {} = {};", self.indent(), tname, tmp, b);
                    if owned {
                        self.gc_root(&mut s, &seq_ty, &tmp);
                        self.push_drop_local(&tmp, &tmp, &seq_ty, false);
                    }
                    let _ = writeln!(
                        s,
                        "{}for (int64_t {} = 0; {} < {}.len; {} += 1) {{",
                        self.indent(),
                        idx,
                        idx,
                        tmp,
                        idx
                    );
                    let saved_env = self.env.clone();
                    let saved_var_expr = self.var_expr.clone();
                    let saved_var_cell = self.var_cell.clone();
                    let init = format!("(({} *){}.data)[{}]", elem.c(), tmp, idx);
                    let indent = format!("{}    ", self.indent());
                    // 双绑定：下标就是循环计数器的当前值。
                    if let Some(ip) = index_pat {
                        if !self.bind_for_pat(&mut s, ip, &CTy::I64, &idx, &indent, st.span) {
                            return s;
                        }
                    }
                    if !self.bind_for_pat(&mut s, pat, &elem, &init, &indent, st.span) {
                        return s;
                    }
                    self.depth += 1;
                    let (lb, brk_id) = self.gen_loop_body(body);
                    s.push_str(&lb);
                    self.depth -= 1;
                    let _ = writeln!(s, "{}}}", self.indent());
                    let _ = writeln!(s, "{}lx_brk_{}: ;", self.indent(), brk_id);
                    self.env = saved_env;
                    self.var_expr = saved_var_expr;
                    self.var_cell = saved_var_cell;
                    return s;
                }
                // 范围只产生一个值，双绑定在语义阶段已报错（LX0241），这里兜一道。
                if index_pat.is_some() {
                    self.err(
                        "LX0251",
                        "代码生成暂不支持范围上的 `for i, v in` 双绑定",
                        st.span,
                    );
                    return s;
                }
                let (lo, hi, inclusive) = match &iter.kind {
                    ExprKind::Range { lo, hi, inclusive } => (lo, hi, inclusive),
                    _ => {
                        self.err(
                            "LX0251",
                            "代码生成只支持 `for i in a..b` 或 `for x in Vec`",
                            st.span,
                        );
                        return s;
                    }
                };
                // 无上界的 `for i in n..` 就是无限循环，靠 `break` 退出
                let name = match pat {
                    Pat::Binding(n) => n.clone(),
                    Pat::Wild => format!("__d{}", self.depth),
                    _ => {
                        self.err("LX0251", "代码生成暂不支持复杂 for 模式", st.span);
                        return s;
                    }
                };
                // `for i in ..n` 等价于 `0..n`
                let (l, lt) = match lo {
                    Some(e) => self.expr(e),
                    None => ("0".to_string(), Some(CTy::I32)),
                };
                let (h, ht) = match hi {
                    Some(e) => self.expr(e),
                    None => (String::new(), None),
                };
                // 两端类型不同时取更“宽”的那一边：`0..v.len()` 的循环变量应是 int64_t
                let it = match (lt.clone(), ht.clone()) {
                    (Some(a), Some(b)) if a.is_num() && b.is_num() => {
                        if a == b {
                            a
                        } else if a == CTy::I32 {
                            b
                        } else {
                            a
                        }
                    }
                    (Some(a), _) if a.is_num() => a,
                    (_, Some(b)) if b.is_num() => b,
                    _ => CTy::I32,
                };
                // 有上界才比较；无上界留空 → `for (i = n; ; i += 1)`
                let bound = hi.is_some();
                let cmp = if *inclusive { "<=" } else { "<" };
                let saved_env = self.env.clone();
                let saved_var_expr = self.var_expr.clone();
                let saved_var_cell = self.var_cell.clone();
                if matches!(pat, Pat::Binding(_)) {
                    self.env.insert(name.clone(), it.clone());
                }
                let captured = matches!(pat, Pat::Binding(_)) && self.captured_now.contains(&name);
                // ③ §9 阶段 2：循环变量同样能进帧值槽。`for` 头部不能带类型声明，
                // 进了链就只写静态存储期的槽位（`for (_fr32->v_i = 0; …)`）。
                let payload = if captured {
                    None
                } else {
                    self.payload_home(&name, &format!("v_{name}"), &it)
                };
                let loop_var = if captured {
                    self.block_id += 1;
                    format!("__idx{}", self.block_id)
                } else if let Some(pe) = payload.clone() {
                    self.var_expr.insert(name.clone(), pe.clone());
                    pe
                } else {
                    format!("v_{}", name)
                };
                let decl_ty = if payload.is_some() {
                    String::new()
                } else {
                    format!("{} ", it.c())
                };
                let cond = if bound {
                    format!("{} {} {}", loop_var, cmp, coerce(&ht, &it, h))
                } else {
                    String::new()
                };
                let _ = writeln!(
                    s,
                    "{}for ({}{} = {}; {}; {} += 1) {{",
                    self.indent(),
                    decl_ty,
                    loop_var,
                    l,
                    cond,
                    loop_var
                );
                if captured {
                    let indent = format!("{}    ", self.indent());
                    self.bind_captured(&mut s, &indent, &name, &it, &loop_var);
                }
                self.depth += 1;
                let (lb, brk_id) = self.gen_loop_body(body);
                s.push_str(&lb);
                self.depth -= 1;
                let _ = writeln!(s, "{}}}", self.indent());
                let _ = writeln!(s, "{}lx_brk_{}: ;", self.indent(), brk_id);
                self.env = saved_env;
                self.var_expr = saved_var_expr;
                self.var_cell = saved_var_cell;
            }
            StmtKind::Break(val) => {
                // 带值 break：先写入 `loop` 表达式的结果变量，再跑循环体内 defer，最后跳出
                if let Some(v) = val {
                    if let Some(Some((name, ty))) = self.break_lvals.last().cloned() {
                        let (ve, _) = self.expr_expect(v, Some(ty.clone()));
                        let ve = Self::unparen(&ve).to_string();
                        let _ = writeln!(s, "{}{name} = {ve};", self.indent());
                    } else {
                        // 非 `loop` 表达式里的带值 break（语义层已报错），仅求值副作用
                        let _ = self.expr(v);
                    }
                }
                let base = self.loop_defers.last().copied().unwrap_or(0);
                let cleanup_base = self.loop_cleanups.last().copied().unwrap_or(0);
                let unwind_base = self.loop_unwind.last().copied().unwrap_or(0);
                self.restore_unwind_to(unwind_base, &mut s);
                self.append_defers(base, &mut s);
                self.append_cleanups(cleanup_base, &mut s);
                if self.has_payload() {
                    let _ = writeln!(s, "{}lx_frame_retire_flush();", self.indent());
                }
                let _ = writeln!(s, "{}LX_RETHROW_IF_PANICKING();", self.indent());
                if let Some(id) = self.loop_labels.last().copied() {
                    let _ = writeln!(s, "{}goto lx_brk_{};", self.indent(), id);
                } else {
                    let _ = writeln!(s, "{}break;", self.indent());
                }
            }
            StmtKind::Continue => {
                let base = self.loop_defers.last().copied().unwrap_or(0);
                let cleanup_base = self.loop_cleanups.last().copied().unwrap_or(0);
                let unwind_base = self.loop_unwind.last().copied().unwrap_or(0);
                self.restore_unwind_to(unwind_base, &mut s);
                self.append_defers(base, &mut s);
                self.append_cleanups(cleanup_base, &mut s);
                if self.has_payload() {
                    let _ = writeln!(s, "{}lx_frame_retire_flush();", self.indent());
                }
                let _ = writeln!(s, "{}LX_RETHROW_IF_PANICKING();", self.indent());
                if let Some(id) = self.loop_labels.last().copied() {
                    let _ = writeln!(s, "{}goto lx_cont_{};", self.indent(), id);
                } else {
                    let _ = writeln!(s, "{}continue;", self.indent());
                }
            }
        }
        s
    }

    /// 条件表达式已经自带一层括号时直接复用，避免 `if ((a == b))` 触发
    /// `-Wparentheses-equality`；简单路径/字段才补一层括号。
    fn cond_string(&mut self, cond: &Expr) -> String {
        let (c, _) = self.expr(cond);
        let effective = match &cond.kind {
            ExprKind::Group(inner) => inner.as_ref(),
            _ => cond,
        };
        if matches!(
            effective.kind,
            ExprKind::Binary { .. }
                | ExprKind::Unary { .. }
                | ExprKind::Call { .. }
                | ExprKind::Cast { .. }
                | ExprKind::Try(_)
                | ExprKind::If { .. }
                | ExprKind::Match { .. }
                | ExprKind::Closure { .. }
                | ExprKind::Slice { .. }
                | ExprKind::Block(_)
        ) {
            if c.starts_with('(') && c.ends_with(')') {
                c
            } else {
                format!("({c})")
            }
        } else {
            format!("({c})")
        }
    }

    fn gen_if_chain(
        &mut self,
        cond: &Expr,
        then_block: &Block,
        else_: Option<&Expr>,
        first: bool,
    ) -> String {
        let c = self.cond_string(cond);
        let mut s = String::new();
        if first {
            s.push_str(&self.indent());
        }
        let _ = writeln!(s, "if {} {{", c);
        self.depth += 1;
        s.push_str(&self.gen_stmt_block(then_block));
        self.depth -= 1;
        match else_ {
            None => {
                let _ = writeln!(s, "{}}}", self.indent());
            }
            Some(Expr {
                kind:
                    ExprKind::If {
                        cond,
                        then_block,
                        else_,
                    },
                ..
            }) => {
                let _ = write!(s, "{}}} else ", self.indent());
                s.push_str(&self.gen_if_chain(cond, then_block, else_.as_deref(), false));
            }
            Some(Expr {
                kind: ExprKind::Block(b),
                ..
            }) => {
                let _ = writeln!(s, "{}}} else {{", self.indent());
                self.depth += 1;
                s.push_str(&self.gen_stmt_block(b));
                self.depth -= 1;
                let _ = writeln!(s, "{}}}", self.indent());
            }
            Some(_) => {
                self.err("LX0251", "代码生成暂不支持该 `else` 形式", Span::default());
                let _ = writeln!(s, "{}}}", self.indent());
            }
        }
        s
    }

    // ---- 表达式 ---------------------------------------------------------

    fn closure(
        &mut self,
        params: &[Param],
        ret: &Option<Type>,
        body: &ClosureBody,
        span: Span,
        expected: Option<CTy>,
    ) -> (String, Option<CTy>) {
        let mut ptypes = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let annotated = p.ty.as_ref().and_then(|t| self.cty_of(t));
            let want = match &expected {
                Some(CTy::Closure { params: ps, .. }) => ps.get(i).cloned(),
                _ => None,
            };
            match annotated.or(want) {
                Some(t) => ptypes.push(t),
                None => {
                    self.err("LX0251", "代码生成要求闭包参数标注类型", span);
                    return ("0".into(), None);
                }
            }
        }
        // 捕获：自由变量中能在当前环境找到的
        let mut bound: Vec<String> = params.iter().filter_map(|p| p.name.clone()).collect();
        let mut free = Vec::new();
        match body {
            ClosureBody::Expr(e) => self.free_vars(e, &mut bound, &mut free),
            ClosureBody::Block(b) => self.free_vars_block(b, &mut bound, &mut free),
        }
        let mut captures: Vec<(String, CTy)> = Vec::new();
        for n in &free {
            if let Some(t) = self.env.get(n) {
                if !captures.iter().any(|(x, _)| x == n) {
                    captures.push((n.clone(), t.clone()));
                }
            }
        }
        for (n, _) in &captures {
            if !self.var_cell.contains_key(n) {
                self.err(
                    "LX0251",
                    format!("闭包捕获 `{n}` 的存储暂未提升：M4 只支持捕获参数和 `let` 绑定"),
                    span,
                );
            }
        }

        self.lambda_id += 1;
        let id = self.lambda_id;
        let name = format!("lx_lambda_{id}");
        let env_name = format!("lx_env_{id}");
        let captured_closure = self.captured_in_closure(params, body);
        if !captures.is_empty() {
            let mut def = String::new();
            let _ = writeln!(def, "typedef struct {env_name} {{");
            for (n, t) in &captures {
                let _ = writeln!(def, "    {}", self.capture_field_decl(t, n));
            }
            let _ = writeln!(def, "}} {env_name};\n");
            self.closure_types.push(def);
        }

        let saved_env = self.env.clone();
        let saved_caps = self.cap_map.clone();
        let saved_ret = self.ret.clone();
        let saved_fn_ret = self.fn_ret.clone();
        let saved_depth = self.depth;
        let saved_unwind = self.unwind_depth;
        let saved_fr = std::mem::take(&mut self.fr_stack);
        let saved_defers = std::mem::take(&mut self.defers);
        let saved_cleanups = std::mem::take(&mut self.cleanups);
        let saved_loops = std::mem::take(&mut self.loop_defers);
        let saved_loop_cleanups = std::mem::take(&mut self.loop_cleanups);
        let saved_breaks = std::mem::take(&mut self.break_lvals);
        let saved_tg = std::mem::take(&mut self.task_groups);
        let saved_fg = std::mem::take(&mut self.flat_groups);
        let saved_captured = std::mem::replace(&mut self.captured_now, captured_closure);
        let saved_var_expr = self.var_expr.clone();
        let saved_var_cell = self.var_cell.clone();
        for (p, t) in params.iter().zip(ptypes.iter()) {
            if let Some(n) = &p.name {
                self.env.insert(n.clone(), t.clone());
            }
        }
        if !captures.is_empty() {
            for (n, t) in &captures {
                let ptr = format!("(({env_name}*)_env)->{n}");
                self.cap_map
                    .insert(n.clone(), (format!("(*{ptr})"), t.clone()));
                self.var_cell.insert(n.clone(), ptr);
            }
        }
        // ② §5.1：闭包体自己那一层降落垫由 `gen_block_impl` 累加，
        // `unwind_depth` 必须从 0 起算，不能继承外层函数体的深度。
        self.unwind_depth = 0;
        // ③ §5.1：闭包体按自己的函数作用域预扫描（`defer` 只出现在块体里）
        let saved_byval = std::mem::take(&mut self.unwind_byval);
        let saved_addr = std::mem::take(&mut self.unwind_addr);
        let saved_vol = self.unwind_vol.replace(HashSet::new());
        let saved_seen = std::mem::take(&mut self.seen_byval);
        let saved_in_defer = std::mem::replace(&mut self.in_defer_body, false);
        match body {
            ClosureBody::Block(b) => self.prescan_unwind(b),
            ClosureBody::Expr(_) => {
                self.unwind_byval.clear();
                self.unwind_addr.clear();
            }
        }
        // 闭包体也是一个函数出口：形参、局部量同样按 §4.2 逆序释放，
        // 因此先声明清理报告，否则释放调用会引用未声明的 `_lx_rep`
        let mut prologue = String::from("    lx_cleanup_report _lx_rep = {0};\n");
        if captures.is_empty() {
            // 只需 _env 参数存在即可
            let _ = writeln!(prologue, "    (void)_env;");
        }
        // ③ §9 阶段 5 收口：闭包形参声明段推迟到函数级帧装配时发射（口径同
        // `gen_fn_named`：单帧启用走值槽，否则带 `volatile` 的栈槽）
        let mut param_info: Vec<(String, CTy, String)> = Vec::new();
        for (i, p) in params.iter().enumerate() {
            if let Some(n) = &p.name {
                if self.captured_now.contains(n) {
                    self.cell_id += 1;
                    let cell = format!("_cell_{}_{}", n, self.cell_id);
                    self.var_expr.insert(n.clone(), format!("(*{cell})"));
                    self.var_cell.insert(n.clone(), cell.clone());
                    self.alloc_cell(&mut prologue, &ptypes[i], n, &cell, &format!("a{i}"));
                } else {
                    param_info.push((n.clone(), ptypes[i].clone(), format!("a{i}")));
                }
            }
        }
        let ann_ret = ret.as_ref().and_then(|t| self.cty_of(t));
        // 闭包体同样是一个函数出口：`?` 需要闭包自身的返回类型（§4.2）
        if let Some(t) = &ann_ret {
            self.fn_ret = t.clone();
        }
        // ③ §9 阶段 5：闭包体也是一个 C 函数，同样走函数级单帧
        let ff = self.fn_frame_begin();
        // 形参值槽映射先预设（块体生成期的断言要查），无单帧时回退
        self.preset_param_slots(&param_info);
        let (inner, bt) = match body {
            ClosureBody::Expr(e) => {
                let (x, t) = self.expr(e);
                (format!("    return {};\n", x), t)
            }
            ClosureBody::Block(b) => {
                self.depth = 1;
                let tail = ann_ret.clone().or_else(|| self.peek_block_tail(b));
                self.ret = tail.clone().unwrap_or(CTy::Unit);
                self.fn_ret = tail.clone().unwrap_or(CTy::Unit);
                (self.gen_block(b), tail)
            }
        };
        let one_frame = !self.fn_frame.cases.is_empty();
        if !one_frame {
            self.reset_param_slots(&param_info);
        }
        let param_decls = self.emit_param_decls(&param_info, one_frame);
        let body_src = format!("{prologue}{}", self.fn_frame_finish(ff, inner, param_decls));
        let rty = ann_ret.or(bt).unwrap_or(CTy::Unit);
        self.unwind_byval = saved_byval;
        self.unwind_addr = saved_addr;
        self.unwind_vol = RefCell::new(saved_vol);
        self.seen_byval = saved_seen;
        self.in_defer_body = saved_in_defer;
        self.env = saved_env;
        self.cap_map = saved_caps;
        self.ret = saved_ret;
        self.fn_ret = saved_fn_ret;
        self.depth = saved_depth;
        self.defers = saved_defers;
        self.cleanups = saved_cleanups;
        self.loop_defers = saved_loops;
        self.loop_cleanups = saved_loop_cleanups;
        self.break_lvals = saved_breaks;
        self.task_groups = saved_tg;
        self.flat_groups = saved_fg;
        self.captured_now = saved_captured;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        self.unwind_depth = saved_unwind;
        self.fr_stack = saved_fr;

        let ptr_params = {
            let mut v = vec!["void *_env".to_string()];
            for (i, t) in ptypes.iter().enumerate() {
                v.push(format!("{} a{i}", t.c()));
            }
            v.join(", ")
        };
        let sig = format!("{} {}({})", rty.c(), name, ptr_params);
        self.push_lambda(name.clone(), sig, body_src);

        let lit = if captures.is_empty() {
            format!("((lx_closure){{ .fn = (void*)&{name}, .env = NULL }})")
        } else {
            let mut assigns = String::new();
            for (n, _) in &captures {
                let cell = self
                    .var_cell
                    .get(n)
                    .cloned()
                    .unwrap_or_else(|| format!("&v_{n}"));
                let _ = writeln!(assigns, "        e->{n} = {cell};");
            }
            format!(
                "__extension__ ({{ {env_name} *e = ({env_name}*)lx_gc_alloc(sizeof({env_name}));\n        lx_gc_keep(e);\n{assigns}        (lx_closure){{ .fn = (void*)&{name}, .env = e }}; }})"
            )
        };
        (
            lit,
            Some(CTy::Closure {
                params: ptypes,
                ret: Box::new(rty),
            }),
        )
    }

    /// 只推断块尾表达式的类型，不生成代码（会临时绑定块内 `let`）
    /// `match` 作值用但外部没给期望类型时，从分支体里猜结果类型
    fn infer_match_ret(&mut self, arms: &[MatchArm]) -> Option<CTy> {
        for a in arms {
            let t = match &a.body.kind {
                ExprKind::Block(b) => self.peek_block_tail(b),
                _ => self.peek_ty(&a.body),
            };
            if let Some(t) = t {
                if t != CTy::Unit {
                    return Some(t);
                }
            }
        }
        None
    }

    fn peek_block_tail(&mut self, b: &Block) -> Option<CTy> {
        let saved = self.env.clone();
        let n = b.stmts.len();
        for (i, st) in b.stmts.iter().enumerate() {
            if i + 1 == n {
                break;
            }
            if let StmtKind::Let { pat, init, .. } = &st.kind {
                if let Pat::Binding(name) = pat {
                    if let Some(t) = self.peek_ty(init) {
                        self.env.insert(name.clone(), t);
                    }
                }
            }
        }
        let out = match b.stmts.last().map(|s| &s.kind) {
            Some(StmtKind::Expr { expr, semi: false }) => self.peek_ty(expr),
            _ => None,
        };
        self.env = saved;
        out
    }

    fn peek_ty(&mut self, e: &Expr) -> Option<CTy> {
        match &e.kind {
            ExprKind::Int { suffix, .. } => Some(match suffix.as_deref() {
                Some(s) => scalar_of(s).unwrap_or(CTy::I32),
                None => CTy::I32,
            }),
            ExprKind::Float(_) => Some(CTy::F64),
            ExprKind::Str(_) => Some(CTy::Str),
            ExprKind::Char(_) => Some(CTy::Char),
            ExprKind::Byte(_) => Some(CTy::U8),
            ExprKind::Bool(_) => Some(CTy::Bool),
            ExprKind::Path(p) if p.len() == 1 => {
                let n = &p[0];
                if let Some((_, t)) = self.cap_map.get(n) {
                    return Some(t.clone());
                }
                if let Some(t) = self.env.get(n) {
                    return Some(t.clone());
                }
                // 函数名作为值（方法泛型参数 `U` 的推断依赖它）
                if let Some(sig) = self.fns.get(n) {
                    return Some(CTy::Closure {
                        params: sig.params.clone(),
                        ret: Box::new(sig.ret.clone()),
                    });
                }
                None
            }
            ExprKind::Group(inner) => self.peek_ty(inner),
            ExprKind::Unary { op, expr } => match op {
                UnOp::Not => Some(CTy::Bool),
                UnOp::Neg => self.peek_ty(expr),
                UnOp::Deref => self.peek_ty(expr).map(|t| t.deref()),
                UnOp::Ref | UnOp::RefMut => {
                    let inner = self.peek_ty(expr)?;
                    if matches!(inner, CTy::Slice(_)) {
                        Some(inner)
                    } else {
                        Some(CTy::Ref(Box::new(inner), *op == UnOp::RefMut))
                    }
                }
            },
            ExprKind::Binary { op, lhs, rhs } => {
                let cmp = matches!(
                    op,
                    BinOp::Eq
                        | BinOp::Ne
                        | BinOp::Lt
                        | BinOp::Le
                        | BinOp::Gt
                        | BinOp::Ge
                        | BinOp::And
                        | BinOp::Or
                );
                if cmp {
                    return Some(CTy::Bool);
                }
                let l = self.peek_ty(lhs);
                let r = self.peek_ty(rhs);
                match (l, r) {
                    (Some(a), Some(b)) if a == CTy::F64 || b == CTy::F64 => Some(CTy::F64),
                    (Some(a), _) => Some(a),
                    (_, Some(b)) => Some(b),
                    _ => None,
                }
            }
            // 无载荷 enum 变体（`Ordering::Less`）：块尾表达式是它时，闭包/
            // 块的类型要能算出来，否则被当成 `()`，值在 C 里被 `(void)` 丢掉
            ExprKind::Path(p) if p.len() == 2 => {
                let (ename, _, vdef) = self.variant_def(p)?;
                if vdef.tuple.is_empty() && vdef.named.is_empty() {
                    return Some(CTy::Named(ename));
                }
                None
            }
            ExprKind::Cast { ty, .. } => self.cty_of(ty),
            // §16.2：await 的类型 = Future 的 Output / 句柄的内参
            ExprKind::Await { base } => match self.peek_ty(base) {
                Some(CTy::Future(inner))
                | Some(CTy::ThreadHandle(inner))
                | Some(CTy::TaskHandle(inner)) => Some(*inner),
                _ => None,
            },
            ExprKind::Field { base, name } => {
                let b = self.peek_ty(base)?;
                self.field_of(&b, name)
            }
            ExprKind::Index { base, .. } => match self.peek_ty(base)?.deref() {
                CTy::Array(elem, _) | CTy::Vec(elem) | CTy::Slice(elem) => Some(*elem),
                _ => None,
            },
            ExprKind::Closure { params, ret, body } => {
                let mut ps = Vec::new();
                for p in params {
                    let t = p.ty.as_ref().and_then(|t| self.cty_of(t))?;
                    ps.push(t);
                }
                let rt = match ret {
                    Some(t) => self.cty_of(t)?,
                    None => match body {
                        ClosureBody::Expr(e) => self.peek_ty(e)?,
                        ClosureBody::Block(b) => self.peek_block_tail(b)?,
                    },
                };
                Some(CTy::Closure {
                    params: ps,
                    ret: Box::new(rt),
                })
            }
            ExprKind::StructLit { path, fields, rest } => {
                self.peek_struct_lit(path, fields, rest.as_deref())
            }
            ExprKind::Array(items) => {
                let t = items.first().and_then(|i| self.peek_ty(i))?;
                Some(CTy::Array(Box::new(t), Some(items.len())))
            }
            ExprKind::Tuple(items) => {
                if items.is_empty() {
                    return Some(CTy::Unit);
                }
                let mut ts = Vec::new();
                for item in items {
                    ts.push(self.peek_ty(item)?);
                }
                Some(CTy::Tuple(ts))
            }
            ExprKind::Call { callee, args } => match &callee.kind {
                ExprKind::Path(p) if p.len() == 2 => {
                    if let Some(sig) = self.methods.get(&(p[0].clone(), p[1].clone())).cloned() {
                        if matches!(sig.self_kind, SelfKind::Static) {
                            return Some(sig.ret);
                        }
                    }
                    if let Some(prefix) =
                        self.instantiate_generic_assoc(&p[0], &p[1], args, callee.span)
                    {
                        if let Some(sig) = self.methods.get(&(prefix, p[1].clone())).cloned() {
                            return Some(sig.ret);
                        }
                    }
                    let g = self.generic_enums.get(&p[0]).cloned()?;
                    let v = g.variants.iter().find(|v| v.name == p[1])?.clone();
                    let VariantFields::Tuple(ts) = &v.fields else {
                        return None;
                    };
                    let gens: Vec<String> = g.generics.iter().map(|gp| gp.name.clone()).collect();
                    let arg_tys: Vec<Option<CTy>> = args.iter().map(|a| self.peek_ty(a)).collect();
                    let mut map = HashMap::new();
                    for (t, at) in ts.iter().zip(arg_tys.iter()) {
                        if let Some(at) = at {
                            self.unify_type(t, at, &gens, &mut map);
                        }
                    }
                    let mut ats = Vec::new();
                    for gn in &gens {
                        ats.push(map.get(gn)?.clone());
                    }
                    self.instantiate_enum(&p[0], &ats).map(CTy::Named)
                }
                ExprKind::Path(p) if p.len() == 1 => {
                    let n = &p[0];
                    if let Some((_, CTy::Closure { ret, .. })) = self.cap_map.get(n).cloned() {
                        return Some(*ret);
                    }
                    match self.env.get(n).cloned() {
                        Some(CTy::Closure { ret, .. }) => return Some(*ret),
                        _ => {}
                    }
                    if let Some(f) = self.generic_fns.get(n).cloned() {
                        let tys: Vec<Option<CTy>> = args.iter().map(|a| self.peek_ty(a)).collect();
                        let map = self.infer_generic(&f, &tys);
                        for g in &f.generics {
                            if !map.contains_key(&g.name) {
                                return None;
                            }
                        }
                        let Some(rt) = f.ret.as_ref() else {
                            return Some(CTy::Unit);
                        };
                        let saved = std::mem::replace(&mut self.subst, map);
                        let out = self.cty_of(rt);
                        self.subst = saved;
                        return out;
                    }
                    match n.as_str() {
                        "print" | "println" | "assert" | "assert_eq" | "panic" => Some(CTy::Unit),
                        // §17.x：一次性文件读写 / stdin（`Result<str, str>` /
                        // `Result<i64, str>` / `Option<str>`）
                        "read_file" | "write_file" | "append_file" => {
                            let t = if n == "read_file" { CTy::Str } else { CTy::I64 };
                            self.instantiate_enum("Result", &[t, CTy::Str])
                                .map(CTy::Named)
                        }
                        "read_line" => self.instantiate_enum("Option", &[CTy::Str]).map(CTy::Named),
                        "read_file_or_panic" => Some(CTy::Str),
                        "check_cancelled" => Some(CTy::Bool),
                        // 系统接口：环境变量。`env(name)` → `Option<str>`，
                        // `set_env(name, value)` → bool
                        "env" => self.instantiate_enum("Option", &[CTy::Str]).map(CTy::Named),
                        "set_env" => Some(CTy::Bool),
                        // 标准库广度：伪随机数（线程私有状态，不进 GC）
                        "random" | "rand_range" => Some(CTy::I64),
                        "seed" => Some(CTy::Unit),
                        // 标准库广度：启动参数（用户参数，不含程序名）
                        "args" => Some(CTy::Vec(Box::new(CTy::Str))),
                        // 标准库广度：时间。墙钟 epoch（秒 / 毫秒）与单调毫秒读数分开，
                        // `utc_iso` 把 epoch 秒排成 UTC 串
                        "unix_sec" | "unix_ms" | "monotonic_ms" => Some(CTy::I64),
                        "utc_iso" => Some(CTy::Str),
                        "last_error" => Some(CTy::I32),
                        // M7：内建挂起源——调用产出 Future<()>
                        "yield_now" => Some(CTy::Future(Box::new(CTy::Unit))),
                        // M8：`sleep(ms)` → Future<()>；`deadline_in(ms)` → i64 时刻
                        "sleep" => Some(CTy::Future(Box::new(CTy::Unit))),
                        "deadline_in" => Some(CTy::I64),
                        "with_timeout" => {
                            let t = args.get(1).and_then(|a| self.peek_ty(a));
                            match t {
                                Some(CTy::Future(out)) => Some(CTy::Future(Box::new(CTy::Named(
                                    self.with_timeout_result_name(&out),
                                )))),
                                _ => None,
                            }
                        }
                        "race" => match args.first().and_then(|a| self.peek_ty(a)) {
                            Some(f @ CTy::Future(_)) => Some(f),
                            _ => None,
                        },
                        "cleanup_total" | "cleanup_failures" | "cleanup_overflow"
                        | "cleanup_spilled" => Some(CTy::I32),
                        "cleanup_spill" => Some(CTy::Unit),
                        "cleanup_detail" | "cleanup_panic" | "cleanup_spilled_detail" => {
                            Some(CTy::Str)
                        }
                        "cleanup_task_total" => Some(CTy::I32),
                        "cleanup_task_cancelled" | "cleanup_task_panic" => Some(CTy::Bool),

                        // §16.2：async fn 调用的类型是匿名 Future
                        _ => self.fns.get(n).map(|f| {
                            if self.async_fns.contains(n) {
                                CTy::Future(Box::new(f.ret.clone()))
                            } else {
                                f.ret.clone()
                            }
                        }),
                    }
                }
                ExprKind::Field { base, name } => {
                    let b = self.peek_ty(base)?.deref();
                    // 惰性入口：`v.iter()` 的结果是迭代器句柄。闭包块体尾巴写成
                    // `{ row.iter() }` 时靠这里定类型，否则被当成 `()`，`flat_map`
                    // 这类「闭包返回迭代器」的组合子会判成没返回 `Iter<U>`。
                    if matches!(name.as_str(), "iter" | "iter_mut") && args.is_empty() {
                        if let Some(elem) = match &b {
                            CTy::Vec(e) | CTy::Slice(e) => Some((**e).clone()),
                            CTy::Array(e, _) => Some((**e).clone()),
                            _ => None,
                        } {
                            // `iter_mut` 的元素是 `&mut T`，句柄类型按引用元素登记
                            // （与 codegen 里 `iter_mut` 的产出保持一致）
                            let et = if name == "iter_mut" {
                                CTy::Ref(Box::new(elem), true)
                            } else {
                                elem
                            };
                            return Some(CTy::Named(self.ensure_iter(&et)));
                        }
                    }
                    // 内建委身方法：`len` 在 `str` / `Vec` / `Map` / 切片上都落 C 的 i64
                    if name == "len"
                        && matches!(b, CTy::Str | CTy::Vec(_) | CTy::Map(..) | CTy::Slice(_))
                    {
                        return Some(CTy::I64);
                    }
                    // 内建目标（`impl str`）的方法签名按内建键名登记，不是 `Named`
                    let key = match b.named() {
                        Some(n) => n.to_string(),
                        None => builtin_impl_key_cty(&b)?.to_string(),
                    };
                    self.methods
                        .get(&(key, name.clone()))
                        .map(|m| m.ret.clone())
                }
                _ => None,
            },
            ExprKind::If { then_block, .. } => self.peek_block_tail(then_block),
            ExprKind::Match { arms, .. } => arms.first().and_then(|a| self.peek_ty(&a.body)),
            // `or` 的值类型就是操作数成功分支的载荷（`Result<T, E>`/`Option<T>` 的 T）
            ExprKind::OrElse { operand, .. } => match self.peek_ty(operand) {
                Some(CTy::Named(oname)) => {
                    self.inst_args.get(&oname).and_then(|a| a.first().cloned())
                }
                _ => None,
            },
            ExprKind::Block(b) => self.peek_block_tail(b),
            _ => None,
        }
    }

    fn peek_struct_lit(
        &mut self,
        path: &Path,
        fields: &[FieldInit],
        rest: Option<&Expr>,
    ) -> Option<CTy> {
        // 函数式更新：结果类型就是基值的类型（sema 已校验两边同结构体），
        // 泛型实参由基值定死，不必再从字段初值反推。
        if let Some(r) = rest {
            return self.peek_ty(r);
        }
        let name = path.last()?.clone();
        let Some(g) = self.generic_structs.get(&name).cloned() else {
            return Some(CTy::Named(name));
        };
        let gens: Vec<String> = g.generics.iter().map(|p| p.name.clone()).collect();
        let mut map = HashMap::new();
        for fi in fields {
            let Some(decl) = g.fields.iter().find(|f| f.name == fi.name) else {
                continue;
            };
            let at = match &fi.value {
                Some(v) => self.peek_ty(v),
                None => self.env.get(&fi.name).cloned(),
            };
            if let Some(at) = at {
                self.unify_type(&decl.ty, &at, &gens, &mut map);
            }
        }
        let mut args = Vec::new();
        for gn in &gens {
            args.push(map.get(gn)?.clone());
        }
        self.instantiate_struct(&name, &args).map(CTy::Named)
    }

    fn free_vars(&mut self, e: &Expr, bound: &mut Vec<String>, out: &mut Vec<String>) {
        match &e.kind {
            ExprKind::Path(p) if p.len() == 1 => {
                if !bound.iter().any(|b| b == &p[0])
                    && (!self.capture_scan || self.capture_depth > 0)
                {
                    out.push(p[0].clone());
                }
            }
            ExprKind::Path(_) => {}
            ExprKind::Closure { params, body, .. } => {
                let saved = bound.clone();
                if self.capture_scan {
                    // 捕获分析：闭包只看自己的参数；depth>0 时才收集外层变量
                    *bound = params.iter().filter_map(|p| p.name.clone()).collect();
                    self.capture_depth += 1;
                } else {
                    for p in params {
                        if let Some(n) = &p.name {
                            bound.push(n.clone());
                        }
                    }
                }
                match body {
                    ClosureBody::Expr(e) => self.free_vars(e, bound, out),
                    ClosureBody::Block(b) => self.free_vars_block(b, bound, out),
                }
                if self.capture_scan {
                    self.capture_depth -= 1;
                }
                *bound = saved;
            }
            ExprKind::Unary { expr, .. } => self.free_vars(expr, bound, out),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.free_vars(lhs, bound, out);
                self.free_vars(rhs, bound, out);
            }
            ExprKind::Call { callee, args } => {
                self.free_vars(callee, bound, out);
                for a in args {
                    self.free_vars(a, bound, out);
                }
            }
            ExprKind::Try(inner) => self.free_vars(inner, bound, out),
            ExprKind::Index { base, index } => {
                self.free_vars(base, bound, out);
                self.free_vars(index, bound, out);
            }
            ExprKind::Field { base, .. } => self.free_vars(base, bound, out),
            ExprKind::Cast { expr, .. } | ExprKind::Group(expr) => self.free_vars(expr, bound, out),
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for i in items {
                    self.free_vars(i, bound, out);
                }
            }
            ExprKind::ArrayRepeat { elem, count } => {
                self.free_vars(elem, bound, out);
                self.free_vars(count, bound, out);
            }
            ExprKind::StructLit { fields, rest, .. } => {
                for f in fields {
                    if let Some(v) = &f.value {
                        self.free_vars(v, bound, out);
                    }
                }
                if let Some(r) = rest {
                    self.free_vars(r, bound, out);
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_,
            } => {
                self.free_vars(cond, bound, out);
                self.free_vars_block(then_block, bound, out);
                if let Some(e) = else_ {
                    self.free_vars(e, bound, out);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.free_vars(scrutinee, bound, out);
                for a in arms {
                    let saved = bound.clone();
                    let mut names = Vec::new();
                    Self::collect_pat_names(&a.pat, &mut names);
                    for n in names {
                        if !bound.iter().any(|b| b == &n) {
                            bound.push(n);
                        }
                    }
                    self.free_vars(&a.body, bound, out);
                    *bound = saved;
                }
            }
            ExprKind::Block(b) => self.free_vars_block(b, bound, out),
            // §17.4：spawn_thread 的块体按 0 参闭包的同一条捕获分析走
            ExprKind::SpawnThread { body } => {
                let saved = bound.clone();
                if self.capture_scan {
                    self.capture_depth += 1;
                }
                self.free_vars(body, bound, out);
                if self.capture_scan {
                    self.capture_depth -= 1;
                }
                *bound = saved;
            }
            // §17.3：spawn 的 body 也是 0 参闭包，走同一条捕获分析
            ExprKind::Spawn { body } | ExprKind::SpawnBlocking { body } => {
                let saved = bound.clone();
                if self.capture_scan {
                    self.capture_depth += 1;
                }
                self.free_vars(body, bound, out);
                if self.capture_scan {
                    self.capture_depth -= 1;
                }
                *bound = saved;
            }
            // §16.6：task_group 块体按块走
            ExprKind::TaskGroup { body } => self.free_vars_block(body, bound, out),
            ExprKind::Await { base } => self.free_vars(base, bound, out),
            ExprKind::Range { lo, hi, .. } => {
                if let Some(l) = lo {
                    self.free_vars(l, bound, out);
                }
                if let Some(h) = hi {
                    self.free_vars(h, bound, out);
                }
            }
            _ => {}
        }
    }

    fn free_vars_block(&mut self, b: &Block, bound: &mut Vec<String>, out: &mut Vec<String>) {
        for st in &b.stmts {
            match &st.kind {
                StmtKind::Let { pat, init, .. } => {
                    self.free_vars(init, bound, out);
                    let mut names = Vec::new();
                    Self::collect_pat_names(pat, &mut names);
                    for n in names {
                        if !bound.iter().any(|b| b == &n) {
                            bound.push(n);
                        }
                    }
                }
                StmtKind::Assign { place, value, .. } => {
                    self.free_vars(place, bound, out);
                    self.free_vars(value, bound, out);
                }
                StmtKind::Return(Some(e)) | StmtKind::Defer(e) | StmtKind::ErrDefer(e) => {
                    self.free_vars(e, bound, out)
                }
                StmtKind::While { cond, body } => {
                    self.free_vars(cond, bound, out);
                    self.free_vars_block(body, bound, out);
                }
                StmtKind::Loop(body) => self.free_vars_block(body, bound, out),
                StmtKind::For {
                    pat,
                    index_pat,
                    iter,
                    body,
                } => {
                    self.free_vars(iter, bound, out);
                    let mut names = Vec::new();
                    Self::collect_pat_names(pat, &mut names);
                    if let Some(ip) = index_pat {
                        Self::collect_pat_names(ip, &mut names);
                    }
                    for n in names {
                        if !bound.iter().any(|b| b == &n) {
                            bound.push(n);
                        }
                    }
                    self.free_vars_block(body, bound, out);
                }
                StmtKind::Expr { expr, .. } => match &expr.kind {
                    ExprKind::If {
                        cond,
                        then_block,
                        else_,
                    } => {
                        self.free_vars(cond, bound, out);
                        self.free_vars_block(then_block, bound, out);
                        if let Some(e) = else_ {
                            self.free_vars(e, bound, out);
                        }
                    }
                    _ => self.free_vars(expr, bound, out),
                },
                _ => {}
            }
        }
    }

    /// 收集函数/块里所有简单 `let` 绑定的名字（用于捕获提升白名单）
    fn collect_let_names_block(&self, b: &Block, out: &mut Vec<String>) {
        for st in &b.stmts {
            match &st.kind {
                StmtKind::Let { pat, init, .. } => {
                    Self::collect_pat_names(pat, out);
                    self.collect_let_names_expr(init, out);
                }
                StmtKind::Assign { place, value, .. } => {
                    self.collect_let_names_expr(place, out);
                    self.collect_let_names_expr(value, out);
                }
                StmtKind::Return(Some(e)) | StmtKind::Defer(e) | StmtKind::ErrDefer(e) => {
                    self.collect_let_names_expr(e, out)
                }
                StmtKind::While { cond, body } => {
                    self.collect_let_names_expr(cond, out);
                    self.collect_let_names_block(body, out);
                }
                StmtKind::Loop(body) => self.collect_let_names_block(body, out),
                StmtKind::For {
                    pat,
                    index_pat,
                    iter,
                    body,
                } => {
                    Self::collect_pat_names(pat, out);
                    if let Some(ip) = index_pat {
                        Self::collect_pat_names(ip, out);
                    }
                    self.collect_let_names_expr(iter, out);
                    self.collect_let_names_block(body, out);
                }
                StmtKind::Expr { expr, .. } => self.collect_let_names_expr(expr, out),
                _ => {}
            }
        }
    }

    fn collect_let_names_expr(&self, e: &Expr, out: &mut Vec<String>) {
        match &e.kind {
            ExprKind::Closure { body, .. } => match body {
                ClosureBody::Expr(e) => self.collect_let_names_expr(e, out),
                ClosureBody::Block(b) => self.collect_let_names_block(b, out),
            },
            ExprKind::Block(b) => self.collect_let_names_block(b, out),
            ExprKind::If {
                cond,
                then_block,
                else_,
            } => {
                self.collect_let_names_expr(cond, out);
                self.collect_let_names_block(then_block, out);
                if let Some(e) = else_ {
                    self.collect_let_names_expr(e, out);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.collect_let_names_expr(scrutinee, out);
                for a in arms {
                    Self::collect_pat_names(&a.pat, out);
                    if let Some(g) = &a.guard {
                        self.collect_let_names_expr(g, out);
                    }
                    self.collect_let_names_expr(&a.body, out);
                }
            }
            ExprKind::Unary { expr, .. } => self.collect_let_names_expr(expr, out),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.collect_let_names_expr(lhs, out);
                self.collect_let_names_expr(rhs, out);
            }
            ExprKind::Call { callee, args } => {
                self.collect_let_names_expr(callee, out);
                for a in args {
                    self.collect_let_names_expr(a, out);
                }
            }
            ExprKind::Index { base, index } => {
                self.collect_let_names_expr(base, out);
                self.collect_let_names_expr(index, out);
            }
            ExprKind::Slice { base, lo, hi, .. } => {
                self.collect_let_names_expr(base, out);
                if let Some(x) = lo {
                    self.collect_let_names_expr(x, out);
                }
                if let Some(x) = hi {
                    self.collect_let_names_expr(x, out);
                }
            }
            ExprKind::Field { base, .. } => self.collect_let_names_expr(base, out),
            ExprKind::Try(inner) | ExprKind::Cast { expr: inner, .. } | ExprKind::Group(inner) => {
                self.collect_let_names_expr(inner, out)
            }
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for i in items {
                    self.collect_let_names_expr(i, out);
                }
            }
            ExprKind::ArrayRepeat { elem, count } => {
                self.collect_let_names_expr(elem, out);
                self.collect_let_names_expr(count, out);
            }
            ExprKind::StructLit { fields, rest, .. } => {
                for f in fields {
                    if let Some(v) = &f.value {
                        self.collect_let_names_expr(v, out);
                    }
                }
                if let Some(r) = rest {
                    self.collect_let_names_expr(r, out);
                }
            }
            ExprKind::Range { lo, hi, .. } => {
                if let Some(x) = lo {
                    self.collect_let_names_expr(x, out);
                }
                if let Some(x) = hi {
                    self.collect_let_names_expr(x, out);
                }
            }
            _ => {}
        }
    }

    fn captured_in_block(&mut self, params: &[Param], body: &Block) -> HashSet<String> {
        let mut locals: Vec<String> = params.iter().filter_map(|p| p.name.clone()).collect();
        self.collect_let_names_block(body, &mut locals);
        let saved = self.capture_scan;
        let saved_depth = self.capture_depth;
        self.capture_scan = true;
        self.capture_depth = 0;
        let mut bound = Vec::new();
        let mut free = Vec::new();
        self.free_vars_block(body, &mut bound, &mut free);
        self.capture_scan = saved;
        self.capture_depth = saved_depth;
        free.into_iter()
            .filter(|n| locals.iter().any(|l| l == n))
            .collect()
    }

    fn captured_in_closure(&mut self, params: &[Param], body: &ClosureBody) -> HashSet<String> {
        let mut locals: Vec<String> = params.iter().filter_map(|p| p.name.clone()).collect();
        match body {
            ClosureBody::Expr(e) => self.collect_let_names_expr(e, &mut locals),
            ClosureBody::Block(b) => self.collect_let_names_block(b, &mut locals),
        }
        let saved = self.capture_scan;
        let saved_depth = self.capture_depth;
        self.capture_scan = true;
        self.capture_depth = 0;
        let mut bound = Vec::new();
        let mut free = Vec::new();
        match body {
            ClosureBody::Expr(e) => self.free_vars(e, &mut bound, &mut free),
            ClosureBody::Block(b) => self.free_vars_block(b, &mut bound, &mut free),
        }
        self.capture_scan = saved;
        self.capture_depth = saved_depth;
        free.into_iter()
            .filter(|n| locals.iter().any(|l| l == n))
            .collect()
    }

    fn variant_def(&self, path: &[String]) -> Option<(String, usize, VariantDef)> {
        if path.len() != 2 {
            return None;
        }
        self.variant_def_in(&path[0], path)
    }

    fn variant_def_in(&self, ename: &str, path: &[String]) -> Option<(String, usize, VariantDef)> {
        // 枚举名由调用方从值的 C 类型给出，所以短写（`Row`，只有一段）和全名
        // （`Kind::Row`，两段）都能落到同一张变体表上；构造位置不带枚举名的
        // 表达式仍走 `path.len() != 2` 的老路（那里没有值类型可依）。
        let vname = match path.len() {
            1 => path[0].clone(),
            2 => path[1].clone(),
            _ => return None,
        };
        let full = self.qualified_type_name(ename)?;
        let def = self.enums.get(&full)?;
        let idx = def.variants.iter().position(|v| v.name == vname)?;
        Some((full, idx, def.variants[idx].clone()))
    }

    /// 枚举变体构造表达式。普通载荷直接落复合字面量；含定长数组载荷时
    /// C 里不能写 `.u.V.f0 = <数组>`（数组不能整体赋值，也不能用复合字面量初始化），
    /// 改用语句表达式：先声明值、写 tag，再逐字段赋值（数组走 `memcpy`）。
    fn enum_ctor(
        &mut self,
        cname: &str,
        idx: usize,
        vname: &str,
        fields: &[(String, CTy, String)],
    ) -> String {
        let has_array = fields.iter().any(|(_, t, _)| matches!(t, CTy::Array(..)));
        if !has_array {
            let parts: Vec<String> = fields
                .iter()
                .map(|(f, t, v)| variant_field_init(f, t, v.clone()))
                .collect();
            return format!(
                "(({cname}){{ .tag = {idx}, .u.{vname} = {{ {} }} }})",
                parts.join(", ")
            );
        }
        let id = self.block_id;
        self.block_id += 1;
        let tmp = format!("_ev{id}");
        let mut body = format!("{cname} {tmp}; {tmp}.tag = {idx};");
        for (f, t, v) in fields {
            let dst = format!("{tmp}.u.{vname}.{f}");
            match t {
                CTy::Array(..) => body.push_str(&format!(" memcpy({dst}, {v}, sizeof {dst});")),
                _ if *t == CTy::Unit => body.push_str(&format!(" {dst} = 0;")),
                _ => body.push_str(&format!(" {dst} = {v};")),
            }
        }
        format!("__extension__ ({{ {body} {tmp}; }})")
    }

    /// `if` 作为值：GNU 语句表达式里先声明临时变量，两个分支各自赋值
    /// `loop { … break v … }` 作表达式的代码生成：GNU 语句表达式，结果变量由
    /// 带值 `break` 写入，`break` 后先跑循环体内 `defer` 再跳出。
    /// 结果类型来自期望类型，或扫描首个 `break 值`；都拿不到则要求标注。
    fn gen_loop_value(
        &mut self,
        b: &Block,
        expected: Option<CTy>,
        span: Span,
    ) -> (String, Option<CTy>) {
        self.in_stmt_expr(|cg| cg.gen_loop_value_inner(b, expected, span))
    }

    fn gen_loop_value_inner(
        &mut self,
        b: &Block,
        expected: Option<CTy>,
        span: Span,
    ) -> (String, Option<CTy>) {
        let (seen_val, peeked) = self.scan_loop_break_ty(b);
        let want = match expected {
            Some(t) if t != CTy::Unit => Some(t),
            _ => peeked,
        };
        let Some(want) = want else {
            if seen_val {
                self.err(
                    "LX0251",
                    "无法推断 `loop` 表达式的结果类型，请给接收变量标注类型",
                    span,
                );
            }
            // 无结果（无限 / 丢弃）：按无值 while(1) 生成
            let saved_ret = std::mem::replace(&mut self.ret, CTy::Unit);
            self.loop_defers.push(self.defers.len());
            self.loop_cleanups.push(self.cleanups.len());
            self.loop_unwind.push(self.unwind_depth);
            self.break_lvals.push(None);
            let id = self.label_seq;
            self.label_seq += 1;
            self.loop_labels.push(id);
            let mut code = String::from("__extension__ ({\n    while (1) {\n");
            self.depth += 1;
            code.push_str(&self.gen_block(b));
            self.depth -= 1;
            let _ = writeln!(code, "lx_cont_{}: ;", id);
            self.loop_labels.pop();
            code.push_str(&format!("    }}\nlx_brk_{}: ;\n    (void)0;\n}})", id));
            self.break_lvals.pop();
            self.loop_defers.pop();
            self.loop_cleanups.pop();
            self.loop_unwind.pop();
            self.ret = saved_ret;
            return (code, Some(CTy::Unit));
        };
        let var = format!("m_loop{}", self.block_id);
        self.block_id += 1;
        let mut code = String::from("__extension__ ({\n");
        let _ = writeln!(code, "    {} {};", want.c(), var);
        let saved_ret = std::mem::replace(&mut self.ret, CTy::Unit);
        self.loop_defers.push(self.defers.len());
        self.loop_cleanups.push(self.cleanups.len());
        self.loop_unwind.push(self.unwind_depth);
        self.break_lvals.push(Some((var.clone(), want.clone())));
        let id = self.label_seq;
        self.label_seq += 1;
        self.loop_labels.push(id);
        self.depth += 1;
        let _ = writeln!(code, "    while (1) {{");
        code.push_str(&self.gen_block(b));
        self.depth -= 1;
        let _ = writeln!(code, "lx_cont_{}: ;", id);
        self.loop_labels.pop();
        let _ = writeln!(code, "    }}");
        let _ = writeln!(code, "lx_brk_{}: ;", id);
        self.break_lvals.pop();
        self.loop_defers.pop();
        self.loop_cleanups.pop();
        self.loop_unwind.pop();
        self.ret = saved_ret;
        let _ = writeln!(code, "    {var};");
        code.push_str("})");
        (code, Some(want))
    }

    /// 扫描 `loop` 体内直接（含 `if` 分支）出现的带值 `break`：
    /// 返回是否见过带值 break，以及首个能静态推断出的类型。不进入嵌套循环。
    fn scan_loop_break_ty(&mut self, b: &Block) -> (bool, Option<CTy>) {
        let mut seen = false;
        let mut ty = None;
        for st in &b.stmts {
            match &st.kind {
                StmtKind::Break(Some(e)) => {
                    seen = true;
                    if ty.is_none() {
                        if let Some(t) = self.peek_ty(e) {
                            if t != CTy::Unit {
                                ty = Some(t);
                            }
                        }
                    }
                }
                StmtKind::Expr { expr, .. } => {
                    if let ExprKind::If {
                        then_block, else_, ..
                    } = &expr.kind
                    {
                        let (s1, t1) = self.scan_loop_break_ty(then_block);
                        seen |= s1;
                        if ty.is_none() {
                            ty = t1;
                        }
                        if let Some(el) = else_ {
                            if let ExprKind::Block(nb) = &el.kind {
                                let (s2, t2) = self.scan_loop_break_ty(nb);
                                seen |= s2;
                                if ty.is_none() {
                                    ty = t2;
                                }
                            }
                        }
                    }
                }
                // 不进入嵌套 while / for / loop，交给它们各自的 break
                _ => {}
            }
        }
        (seen, ty)
    }

    fn gen_if_value(
        &mut self,
        cond: &Expr,
        then_block: &Block,
        else_: Option<&Expr>,
        expected: Option<CTy>,
        span: Span,
    ) -> (String, Option<CTy>) {
        self.in_stmt_expr(|cg| cg.gen_if_value_inner(cond, then_block, else_, expected, span))
    }

    fn gen_if_value_inner(
        &mut self,
        cond: &Expr,
        then_block: &Block,
        else_: Option<&Expr>,
        expected: Option<CTy>,
        span: Span,
    ) -> (String, Option<CTy>) {
        let want = match expected.clone() {
            Some(t) if t != CTy::Unit => Some(t),
            Some(_) => None,
            None => {
                let saved = self.env.clone();
                let t = self.peek_block_tail(then_block);
                self.env = saved;
                t.filter(|t| *t != CTy::Unit)
            }
        };
        let Some(want) = want else {
            // Unit：只求值副作用
            let saved_ret = std::mem::replace(&mut self.ret, CTy::Unit);
            let mut code = String::from("__extension__ ({\n");
            code.push_str(&self.gen_if_chain(cond, then_block, else_, true));
            code.push_str("})");
            self.ret = saved_ret;
            return (code, Some(CTy::Unit));
        };
        let var = format!("m_if{}", self.block_id);
        self.block_id += 1;
        let mut code = String::from("__extension__ ({\n");
        let _ = writeln!(code, "    {} {};", want.c(), var);
        let saved_ret = std::mem::replace(&mut self.ret, CTy::Unit);
        code.push_str(&self.gen_value_branch(cond, then_block, Some((&var, &want))));
        match else_ {
            Some(Expr {
                kind: ExprKind::Block(b),
                ..
            }) => {
                let _ = writeln!(code, "    else {{");
                self.depth += 1;
                code.push_str(&self.gen_value_body(b, Some((&var, &want))));
                self.depth -= 1;
                let _ = writeln!(code, "    }}");
            }
            Some(
                e @ Expr {
                    kind: ExprKind::If { .. },
                    ..
                },
            ) => {
                let (v, _) = self.gen_if_value(
                    match &e.kind {
                        ExprKind::If { cond, .. } => cond,
                        _ => unreachable!(),
                    },
                    match &e.kind {
                        ExprKind::If { then_block, .. } => then_block,
                        _ => unreachable!(),
                    },
                    match &e.kind {
                        ExprKind::If { else_, .. } => else_.as_deref(),
                        _ => None,
                    },
                    Some(want.clone()),
                    e.span,
                );
                let _ = writeln!(code, "    else {{");
                let _ = writeln!(code, "        {} = {};", var, v);
                let _ = writeln!(code, "    }}");
            }
            Some(e) => {
                let (v, vt) = self.expr_expect(e, Some(want.clone()));
                let _ = writeln!(code, "    else {{");
                let _ = writeln!(code, "        {} = {};", var, coerce(&vt, &want, v));
                let _ = writeln!(code, "    }}");
            }
            None => {
                self.err("LX0236", "`if` 作为值时必须带 `else` 分支", span);
            }
        }
        self.ret = saved_ret;
        let _ = writeln!(code, "    {};", var);
        code.push_str("})");
        (code, Some(want))
    }

    /// 生成 `if (...) { ... }`，块尾赋给 target（None 表示丢弃）
    fn gen_value_branch(&mut self, cond: &Expr, b: &Block, target: Option<(&str, &CTy)>) -> String {
        let (c, _) = self.expr_expect(cond, Some(CTy::Bool));
        let mut s = String::new();
        if c.starts_with('(') && c.ends_with(')') {
            let _ = writeln!(s, "    if {} {{", c);
        } else {
            let _ = writeln!(s, "    if ({c}) {{");
        }
        self.depth += 1;
        s.push_str(&self.gen_value_body(b, target));
        self.depth -= 1;
        let _ = writeln!(s, "    }}");
        s
    }

    /// 块内语句 + 块尾赋给 target
    fn gen_value_body(&mut self, b: &Block, target: Option<(&str, &CTy)>) -> String {
        self.defers.push(Vec::new());
        self.cleanups.push(Vec::new());
        let mut s = String::new();
        let n = b.stmts.len();
        let mut consumed = false;
        for (i, st) in b.stmts.iter().enumerate() {
            if i + 1 == n {
                if let (Some((var, want)), StmtKind::Expr { expr, semi: false }) =
                    (target, &st.kind)
                {
                    let (v, vt) = self.expr_expect(expr, Some(want.clone()));
                    let _ = writeln!(s, "{}{} = {};", self.indent(), var, coerce(&vt, want, v));
                    consumed = true;
                    continue;
                }
                // 分支以 return 结束：不需要给临时变量赋值
                if matches!(st.kind, StmtKind::Return(_)) {
                    consumed = true;
                }
            }
            s.push_str(&self.gen_stmt(st));
        }
        if target.is_some() && !consumed {
            self.err("LX0236", "`if` 分支缺少值", Span::default());
        }
        self.finish_defer_scope(&mut s, None, None);
        s
    }

    /// `match` 降级成 `switch (tag)`；作为值使用时借助 GNU 语句表达式
    fn gen_match(&mut self, e: &Expr, expected: Option<CTy>, span: Span) -> (String, Option<CTy>) {
        self.in_stmt_expr(|cg| cg.gen_match_inner(e, expected, span))
    }

    fn gen_match_inner(
        &mut self,
        e: &Expr,
        expected: Option<CTy>,
        span: Span,
    ) -> (String, Option<CTy>) {
        let ExprKind::Match { scrutinee, arms } = &e.kind else {
            return ("0".into(), None);
        };
        let (s, st) = self.expr(scrutinee);
        let sty = st.clone().unwrap_or(CTy::I32);
        let ename = match sty.deref().named() {
            Some(n) if self.enums.contains_key(n) => Some(n.to_string()),
            _ => None,
        };
        // 元组、结构体、标量这些被匹配值没有 tag，只能按模式逐分支比较；
        // 守卫要按 arm 顺序逐个判断（同一个 tag 可能有多个 arm，`switch` 表达不了
        // “守卫失败后继续尝试下一条”）；结构体模式同理。统一走 if 链。
        let need_chain = ename.is_none()
            || arms
                .iter()
                .any(|a| a.guard.is_some() || Self::pat_forces_chain(&a.pat));
        if need_chain {
            return self.gen_guarded_match(e, expected, span, s, sty);
        }
        let ename = ename.unwrap();
        let is_ref = matches!(sty, CTy::Ref(..));
        // §7.2 所有权：被匹配值是 place（局部量/字段）时由它自己负责释放，分支里的
        // 绑定只是把载荷「搬出来」，必须在该局部量上把对应路径记为已移出；被匹配值
        // 是临时值时由 `m_scrut` 负责，没被绑定的载荷在分支末尾就地释放
        let own_root = if is_ref { None } else { place_root(scrutinee) };
        let owns_tmp = !is_ref && own_root.is_none() && self.needs_release(&sty);
        let arm_indent = "            ";
        let ret_ty = match expected.clone() {
            Some(t) if t != CTy::Unit => Some(t),
            Some(_) => None,
            None => self.infer_match_ret(arms),
        };
        let saved_env = self.env.clone();
        let saved_var_expr = self.var_expr.clone();
        let saved_var_cell = self.var_cell.clone();
        let mut code = String::from("__extension__ ({\n");
        let _ = writeln!(
            code,
            "    {} m_scrut = {}{};",
            ename,
            if is_ref { "*" } else { "" },
            s
        );
        if let Some(t) = &ret_ty {
            let _ = writeln!(code, "    {} m_val;", t.c());
        }
        let _ = writeln!(code, "    switch (m_scrut.tag) {{");
        let variants = self.enums[&ename].variants.clone();
        let mut seen = vec![false; variants.len()];
        let mut has_default = false;
        for arm in arms {
            if arm.guard.is_some() {
                self.err("LX0251", "代码生成暂不支持 `match` 分支守卫", span);
                continue;
            }
            // 分支作用域：绑定变量接管载荷，离开分支时逆序释放
            self.cleanups.push(Vec::new());
            self.bind_owns = !is_ref;
            match &arm.pat {
                Pat::Wild | Pat::Binding(_) => {
                    has_default = true;
                    let bind = match &arm.pat {
                        Pat::Binding(name) => {
                            let t = CTy::Named(ename.clone());
                            let slot = self.declare_slot(name, &t);
                            let mut b = String::new();
                            let captured =
                                self.bind_captured(&mut b, arm_indent, name, &t, "m_scrut");
                            if !captured {
                                b.push_str(&self.decl_assign(arm_indent, &t, &slot, "m_scrut"));
                                let _ = self.register_drop_local(name, &slot, &t);
                            }
                            // 整个被匹配值搬进绑定变量：place 侧不必再释放
                            if let Some((root, path)) = &own_root {
                                self.mark_field_moved(root, path.clone());
                            }
                            b
                        }
                        _ => String::new(),
                    };
                    self.bind_owns = false;
                    self.depth += 1;
                    let (b, bt) = self.expr_expect(&arm.body, ret_ty.clone());
                    self.depth -= 1;
                    let body = arm_value(&b, &bt, &ret_ty);
                    self.mark_moves_in_expr(&arm.body);
                    let mut drops = String::new();
                    self.append_cleanups_at(self.cleanups.len() - 1, &mut drops, arm_indent);
                    self.cleanups.pop();
                    // `_` 不搬载荷：临时值这边的载荷仍由 `m_scrut` 释放
                    if matches!(arm.pat, Pat::Wild) && owns_tmp {
                        // 分支末尾根栈可能已还原，析构期间重新登记被匹配值
                        let _ = writeln!(drops, "{arm_indent}lx_gc_scope_push();");
                        let _ = writeln!(
                            drops,
                            "{arm_indent}lx_gc_push(&m_scrut, sizeof(m_scrut) / sizeof(void *));"
                        );
                        let site = self.site_label(span.start, &ename, "", "release");
                        let _ = writeln!(
                            drops,
                            "{arm_indent}{}",
                            Self::guard_call(
                                "_lx_rep",
                                site,
                                &format!("lx_drop_{ename}(&m_scrut, &_lx_rep);")
                            )
                        );
                        let _ = writeln!(drops, "{arm_indent}lx_gc_scope_pop();");
                    }
                    if !drops.is_empty() {
                        let _ = writeln!(drops, "{arm_indent}LX_RETHROW_IF_PANICKING();");
                    }
                    let _ = write!(
                        code,
                        "        default: {{\n{}{}\n        }}\n",
                        bind,
                        join_drops(body, &drops)
                    );
                }
                Pat::Variant { path, fields } => {
                    let Some((_, idx, vdef)) = self.variant_def_in(&ename, path) else {
                        self.err("LX0251", "代码生成找不到该变体", span);
                        self.bind_owns = false;
                        self.cleanups.pop();
                        continue;
                    };
                    seen[idx] = true;
                    let _ = writeln!(code, "        case {idx}: {{");
                    let bind = self.bind_fields(&vdef, fields, span, arm_indent);
                    code.push_str(&bind);
                    self.bind_owns = false;
                    // switch 路径下字段模式只可能是 `_` 或绑定
                    let all: Vec<(String, CTy)> = if !vdef.named.is_empty() {
                        vdef.named.clone()
                    } else {
                        vdef.tuple
                            .iter()
                            .enumerate()
                            .map(|(k, t)| (format!("f{k}"), t.clone()))
                            .collect()
                    };
                    let bound: Vec<&(String, CTy)> = all
                        .iter()
                        .enumerate()
                        .filter(|(k, f)| {
                            // 只有自身需要释放的字段才算被搬走（i32 这类拷贝不参与）
                            self.needs_release(&f.1)
                                && fields
                                    .as_ref()
                                    .is_some_and(|ps| matches!(ps.get(*k), Some(Pat::Binding(_))))
                        })
                        .map(|(_, f)| f)
                        .collect();
                    if let Some((root, path)) = &own_root {
                        for (fname, _) in &bound {
                            let mut full = path.clone();
                            full.push(fname.clone());
                            self.mark_field_moved(root, full);
                        }
                    }
                    self.depth += 1;
                    let (b, bt) = self.expr_expect(&arm.body, ret_ty.clone());
                    self.depth -= 1;
                    let body = arm_value(&b, &bt, &ret_ty);
                    self.mark_moves_in_expr(&arm.body);
                    let mut drops = String::new();
                    self.append_cleanups_at(self.cleanups.len() - 1, &mut drops, arm_indent);
                    self.cleanups.pop();
                    if owns_tmp {
                        // 临时被匹配值：整体走枚举 glue，已搬进绑定变量的载荷用掩码
                        // 让位——用户析构与未绑定载荷的逆序释放都由 glue 负责
                        let paths: Vec<Vec<String>> =
                            bound.iter().map(|(fname, _)| vec![fname.clone()]).collect();
                        let mut one = Vec::new();
                        self.emit_drop_of(&mut one, "m_scrut", "", &sty, &paths, "&_lx_rep");
                        let _ = writeln!(drops, "{arm_indent}lx_gc_scope_push();");
                        if self.needs_root(&sty) {
                            let _ = writeln!(
                                drops,
                                "{arm_indent}lx_gc_push(&m_scrut, sizeof(m_scrut) / sizeof(void *));"
                            );
                        }
                        for line in &one {
                            let _ = writeln!(
                                drops,
                                "{arm_indent}{}",
                                Self::guard_call("_lx_rep", line.site, &line.text)
                            );
                        }
                        let _ = writeln!(drops, "{arm_indent}lx_gc_scope_pop();");
                    }
                    if !drops.is_empty() {
                        let _ = writeln!(drops, "{arm_indent}LX_RETHROW_IF_PANICKING();");
                    }
                    let _ = writeln!(
                        code,
                        "{arm_indent}{}\n{arm_indent}break;\n        }}",
                        join_drops(body, &drops)
                    );
                }
                _ => {
                    self.err("LX0251", "代码生成暂不支持该 `match` 模式", span);
                    self.bind_owns = false;
                    self.cleanups.pop();
                }
            }
        }
        if !has_default {
            let _ = writeln!(code, "        default: break;");
        }
        let _ = writeln!(code, "    }}");
        match &ret_ty {
            Some(_) => {
                let _ = writeln!(code, "    m_val;");
            }
            None => {
                let _ = writeln!(code, "    (void)0;");
            }
        }
        code.push_str("})");
        self.env = saved_env;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        (code, ret_ty)
    }

    /// 带守卫的 `match`：按源码顺序生成 if 链，守卫失败就继续试下一条。
    /// 表达式的生成结果常自带一层最外层括号；拼进 `if (...)` 前剥掉，
    /// 否则 `if ((a == b))` 会触发 clang 的 -Wparentheses-equality
    fn unparen(x: &str) -> &str {
        let t = x.trim();
        if !t.starts_with('(') || !t.ends_with(')') {
            return t;
        }
        let mut depth = 0i32;
        for (i, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            if depth == 0 && i + 1 < t.chars().count() {
                return t; // 首尾括号不是同一对
            }
        }
        t[1..t.len() - 1].trim()
    }

    fn gen_guarded_match(
        &mut self,
        e: &Expr,
        expected: Option<CTy>,
        span: Span,
        s: String,
        sty: CTy,
    ) -> (String, Option<CTy>) {
        let ExprKind::Match { scrutinee, arms } = &e.kind else {
            return ("0".into(), None);
        };
        let dty = sty.deref();
        // 数组/切片/Vec 也纳入 if 链：静态数组按元素指针别名访问，
        // Vec/切片的句柄结构体可整体拷贝（含 .data/.len）
        let arr_alias = match &dty {
            CTy::Array(elem, Some(_)) => Some((**elem).clone()),
            _ => None,
        };
        if !matches!(
            dty,
            CTy::I8
                | CTy::I16
                | CTy::U8
                | CTy::U16
                | CTy::I32
                | CTy::U32
                | CTy::I64
                | CTy::Isize
                | CTy::Usize
                | CTy::U64
                | CTy::F64
                | CTy::Bool
                | CTy::Char
                | CTy::Str
                | CTy::Named(_)
                | CTy::Tuple(_)
                | CTy::Array(..)
                | CTy::Vec(_)
                | CTy::Slice(_)
        ) || matches!(dty, CTy::Array(_, None))
        {
            self.err("LX0250", "`match` 的被匹配值不支持该类型", span);
            return ("0".into(), Some(CTy::I32));
        }
        let is_ref = matches!(sty, CTy::Ref(..));
        let mut code = String::from("__extension__ ({\n");
        let ret_ty = match expected.clone() {
            Some(t) if t != CTy::Unit => Some(t),
            Some(_) => None,
            None => {
                // 先按各分支模式把绑定变量登记进 env，`infer_match_ret` 才能推断
                // `match t { (0, b) => b, (a, ..) => a }` 这种以绑定变量作结果
                // 的分支返回类型；推断完立即回滚，避免跨 arm 泄漏绑定名。
                let saved = self.env.clone();
                for arm in arms {
                    self.seed_pat_binds(&arm.pat, &sty, span);
                }
                let t = self.infer_match_ret(arms);
                self.env = saved;
                t
            }
        };
        // C 数组名衰减为指针，故静态数组用 `const elem *` 别名接住
        if let Some(elem) = &arr_alias {
            let _ = writeln!(
                code,
                "    const {} *m_scrut = {}{};",
                elem.c(),
                if is_ref { "*" } else { "" },
                s
            );
        } else {
            let _ = writeln!(
                code,
                "    {} m_scrut = {}{};",
                dty.c(),
                if is_ref { "*" } else { "" },
                s
            );
        }
        if let Some(t) = &ret_ty {
            let _ = writeln!(code, "    {} m_val;", t.c());
        }
        self.block_id += 1;
        let end_label = format!("m_end_{}", self.block_id);
        // §7.2 所有权：引用是借用；数组/切片/Vec 的元素析构不看 moved 路径（绑定保持
        // 拷贝视图，元素随容器释放）。其余自我持有的类型才做 move 追踪。
        // 只要有一个分支带守卫就整体放弃追踪：守卫失败时绑定只是拷贝，若登记析构会与
        // 「后续分支接管」或「作用域退出」重复释放，静态标记也无法表达「分支是否命中」
        let own_root = if is_ref { None } else { place_root(scrutinee) };
        let owns = !is_ref
            && arms.iter().all(|a| a.guard.is_none())
            && matches!(dty, CTy::Named(_) | CTy::Tuple(_))
            && self.needs_release(&sty);
        let saved_env = self.env.clone();
        let saved_var_expr = self.var_expr.clone();
        let saved_var_cell = self.var_cell.clone();
        for arm in arms {
            let arm_env = self.env.clone();
            let arm_var_expr = self.var_expr.clone();
            let arm_var_cell = self.var_cell.clone();
            // 一层层展开模式：每层 tag 判断用 `&&` 串起来，`&&` 短路保证内层
            // 只在外层 tag 命中后才读 union 里的字段。
            // 带守卫的分支不接管所有权：守卫失败时绑定只是拷贝，若在此释放会和
            // 后续分支（或作用域退出）重复释放；这类分支保持「拷贝视图」，载荷仍由
            // 被匹配值/最终命中的分支负责
            let arm_owns = owns && arm.guard.is_none();
            self.cleanups.push(Vec::new());
            self.bind_owns = arm_owns;
            let (conds, bind) = self.bind_pat_at(&arm.pat, &sty, "m_scrut", "        ", span);
            self.bind_owns = false;
            // 分支绑定把哪些路径搬走了：place 侧要记成已移出，临时值侧要跳过
            let mut bound = Vec::new();
            if arm_owns {
                self.pat_bound_paths(&arm.pat, &sty, &[], &mut bound);
                if let Some((root, path)) = &own_root {
                    for p in &bound {
                        let mut full = path.clone();
                        full.extend(p.iter().cloned());
                        self.mark_field_moved(root, full);
                    }
                }
            }
            // 条件项本身已是 `(值).tag == n` 这种形式，`==` 优先级高于 `&&`，
            // 直接拼即可；再套一层括号会触发 C 的 -Wparentheses。
            let cond = if conds.is_empty() {
                "1".to_string()
            } else {
                conds.join(" && ")
            };
            let _ = writeln!(code, "    if ({cond}) {{");
            code.push_str(&bind);
            match &arm.guard {
                Some(g) => {
                    let (gx, _gt) = self.expr_expect(g, Some(CTy::Bool));
                    let gx = Self::unparen(&gx).to_string();
                    let _ = writeln!(code, "        if ({gx}) {{");
                    self.depth += 1;
                    let (b, bt) = self.expr_expect(&arm.body, ret_ty.clone());
                    self.depth -= 1;
                    let body = arm_value(&b, &bt, &ret_ty);
                    self.mark_moves_in_expr(&arm.body);
                    let drops = self.arm_drops(arm_owns, &own_root, &sty, &bound, "            ");
                    let _ = writeln!(
                        code,
                        "            {}\n            goto {};",
                        join_drops(body, &drops),
                        end_label
                    );
                    let _ = writeln!(code, "        }}");
                    // 守卫失败：绑定同样得释放，否则载荷泄漏
                    let drops = self.arm_drops(arm_owns, &own_root, &sty, &bound, "        ");
                    code.push_str(&drops);
                }
                None => {
                    self.depth += 1;
                    let (b, bt) = self.expr_expect(&arm.body, ret_ty.clone());
                    self.depth -= 1;
                    let body = arm_value(&b, &bt, &ret_ty);
                    self.mark_moves_in_expr(&arm.body);
                    let drops = self.arm_drops(arm_owns, &own_root, &sty, &bound, "        ");
                    let _ = writeln!(
                        code,
                        "        {}\n        goto {};",
                        join_drops(body, &drops),
                        end_label
                    );
                }
            }
            let _ = writeln!(code, "    }}");
            self.cleanups.pop();
            self.env = arm_env;
            self.var_expr = arm_var_expr;
            self.var_cell = arm_var_cell;
        }
        // 没有 `_`/绑定兜底分支时补一个运行期防落空（枚举由穷尽性检查保证到不了这里）
        if !arms
            .iter()
            .any(|a| a.guard.is_none() && matches!(a.pat, Pat::Wild | Pat::Binding(_)))
        {
            let _ = writeln!(
                code,
                "    {{ fprintf(stderr, \"panic: `match` 没有匹配的分支\\n\"); exit(1); }}"
            );
        }
        let _ = writeln!(code, "    {}: ;", end_label);
        match &ret_ty {
            Some(_) => {
                let _ = writeln!(code, "    m_val;");
            }
            None => {
                let _ = writeln!(code, "    (void)0;");
            }
        }
        code.push_str("})");
        self.env = saved_env;
        self.var_expr = saved_var_expr;
        self.var_cell = saved_var_cell;
        (code, ret_ty)
    }

    /// 只读地按模式把 `Pat::Binding` 的名字连同其类型登记进 `self.env`，
    /// 供 `infer_match_ret` 在真正展开绑定前推断以绑定变量作结果的分支类型。
    /// 导航逻辑与 `bind_pat_at` 保持一致，但不生成任何代码。
    fn seed_pat_binds(&mut self, pat: &Pat, ty: &CTy, span: Span) {
        match pat {
            Pat::Binding(name) => {
                self.env.insert(name.clone(), ty.deref());
            }
            Pat::Tuple(ps) => {
                let CTy::Tuple(items) = ty.deref() else {
                    return;
                };
                for (i, p) in ps.iter().enumerate() {
                    if let Some(it) = items.get(i) {
                        self.seed_pat_binds(p, it, span);
                    }
                }
            }
            Pat::Array { items, .. } => {
                let dty = ty.deref();
                let elem = match &dty {
                    CTy::Array(e, _) | CTy::Vec(e) | CTy::Slice(e) => (**e).clone(),
                    _ => return,
                };
                for p in items {
                    self.seed_pat_binds(p, &elem, span);
                }
            }
            Pat::Variant { path, fields } => {
                let dty = ty.deref();
                let Some(n) = dty.named() else { return };
                if !self.enums.contains_key(n) {
                    return;
                }
                let Some((_, _, vdef)) = self.variant_def_in(n, path) else {
                    return;
                };
                let Some(pats) = fields else { return };
                let named = !vdef.named.is_empty();
                for (i, p) in pats.iter().enumerate() {
                    let fty = if named {
                        vdef.named.get(i).map(|(_, t)| t.clone())
                    } else {
                        vdef.tuple.get(i).cloned()
                    };
                    if let Some(t) = fty {
                        self.seed_pat_binds(p, &t, span);
                    }
                }
            }
            Pat::Struct { path, fields, .. } => {
                let CTy::Named(n) = ty.deref() else { return };
                if self.enums.contains_key(&n) {
                    let Some((_, _, vdef)) = self.variant_def_in(&n, path) else {
                        return;
                    };
                    for (fname, p) in fields {
                        if let Some((_, fty)) = vdef.named.iter().find(|(k, _)| k == fname) {
                            self.seed_pat_binds(p, fty, span);
                        }
                    }
                } else if let Some(fs) = self.structs.get(&n).cloned() {
                    for (fname, p) in fields {
                        if let Some((_, fty)) = fs.iter().find(|(k, _)| k == fname) {
                            self.seed_pat_binds(p, fty, span);
                        }
                    }
                }
            }
            Pat::Or(alts) => {
                for a in alts {
                    self.seed_pat_binds(a, ty, span);
                }
            }
            _ => {}
        }
    }

    /// 模式把哪些路径「搬进绑定变量」（相对被匹配值）：空路径表示整体搬走。
    /// 供 `match` 的 move 追踪使用——分支里的绑定接管这些路径的载荷，被匹配值
    /// （局部量或 `m_scrut`）必须跳过它们（§7.2）。
    fn pat_bound_paths(&self, pat: &Pat, ty: &CTy, prefix: &[String], out: &mut Vec<Vec<String>>) {
        let mut dive = |p: &Pat, t: &CTy, name: String| {
            let mut next = prefix.to_vec();
            next.push(name);
            self.pat_bound_paths(p, t, &next, out);
        };
        match pat {
            // 只有「自身需要释放」的绑定才算搬走：`n: i32` 这种拷贝无所有权可言，
            // 记成已移出只会让被匹配值漏掉整字段
            Pat::Binding(_) => {
                if self.needs_release(ty) {
                    out.push(prefix.to_vec());
                }
            }
            Pat::Or(alts) => {
                for a in alts {
                    self.pat_bound_paths(a, ty, prefix, out);
                }
            }
            Pat::Tuple(ps) => {
                let CTy::Tuple(items) = ty.deref() else {
                    return;
                };
                for (i, p) in ps.iter().enumerate() {
                    if let Some(it) = items.get(i) {
                        dive(p, it, format!("f{i}"));
                    }
                }
            }
            Pat::Struct { path, fields, .. } => {
                let dty = ty.deref();
                let Some(n) = dty.named() else { return };
                if self.enums.contains_key(n) {
                    let Some((_, _, vdef)) = self.variant_def_in(n, path) else {
                        return;
                    };
                    for (fname, p) in fields {
                        if let Some((_, fty)) = vdef.named.iter().find(|(k, _)| k == fname) {
                            dive(p, fty, fname.clone());
                        }
                    }
                } else if let Some(fs) = self.structs.get(n) {
                    for (fname, p) in fields {
                        if let Some((_, fty)) = fs.iter().find(|(k, _)| k == fname) {
                            dive(p, fty, fname.clone());
                        }
                    }
                }
            }
            Pat::Variant { path, fields } => {
                let dty = ty.deref();
                let Some(n) = dty.named() else { return };
                let Some((_, _, vdef)) = self.variant_def_in(n, path) else {
                    return;
                };
                let Some(ps) = fields else { return };
                for (i, p) in ps.iter().enumerate() {
                    let f = if vdef.named.is_empty() {
                        vdef.tuple.get(i).map(|t| (format!("f{i}"), t.clone()))
                    } else {
                        vdef.named.get(i).map(|(k, t)| (k.clone(), t.clone()))
                    };
                    if let Some((fname, fty)) = f {
                        dive(p, &fty, fname);
                    }
                }
            }
            _ => {}
        }
    }

    /// 递归展开一个模式：返回（条件项, 绑定语句）
    ///
    /// `value` 是模式要匹配的 C 表达式（可能带 `(...)`），嵌套变体模式会继续向下展开，
    /// 每层把自己的 tag 判断追加到条件里，交给外层用 `&&` 串起来。
    fn bind_pat_at(
        &mut self,
        pat: &Pat,
        ty: &CTy,
        value: &str,
        indent: &str,
        span: Span,
    ) -> (Vec<String>, String) {
        match pat {
            Pat::Wild => (Vec::new(), String::new()),
            Pat::Binding(name) => {
                let mut b = String::new();
                let slot = self.declare_slot(name, ty);
                let captured = self.bind_captured(&mut b, indent, name, ty, value);
                if !captured {
                    b.push_str(&self.decl_assign(indent, ty, &slot, value));
                }
                // §7.2：`match` 分支的绑定是「把载荷移出来」，绑定变量接管所有权，
                // 由分支作用域释放；`let` 解构仍是拷贝视图，不登记（避免与被解构者重复）
                if self.bind_owns && !captured {
                    let _ = self.register_drop_local(name, &slot, ty);
                }
                (Vec::new(), b)
            }
            Pat::Variant { path, fields } => {
                let dty = ty.deref();
                let inner = match dty.named() {
                    Some(n) if self.enums.contains_key(n) => n.to_string(),
                    _ => {
                        self.err("LX0251", "嵌套模式的目标不是枚举，暂不支持", span);
                        return (Vec::new(), String::new());
                    }
                };
                let Some((_, idx, vdef)) = self.variant_def_in(&inner, path) else {
                    self.err("LX0251", "代码生成找不到该变体", span);
                    return (Vec::new(), String::new());
                };
                let mut conds = vec![format!("({value}).tag == {idx}")];
                let mut binds = String::new();
                let Some(pats) = fields else {
                    return (conds, binds);
                };
                let named = !vdef.named.is_empty();
                for (i, p) in pats.iter().enumerate() {
                    let (fname, fty) = if named {
                        match vdef.named.get(i) {
                            Some((n, t)) => (n.clone(), t.clone()),
                            None => break,
                        }
                    } else {
                        match vdef.tuple.get(i) {
                            Some(t) => (format!("f{i}"), t.clone()),
                            None => break,
                        }
                    };
                    let sub = format!("({value}).u.{}.{}", vdef.name, fname);
                    let (c, b) = self.bind_pat_at(p, &fty, &sub, indent, span);
                    conds.extend(c);
                    binds.push_str(&b);
                }
                (conds, binds)
            }
            Pat::Tuple(ps) => {
                let dty = ty.deref();
                let CTy::Tuple(items) = &dty else {
                    self.err("LX0251", "元组模式的目标不是元组", span);
                    return (Vec::new(), String::new());
                };
                if items.len() != ps.len() {
                    self.err(
                        "LX0241",
                        format!("元组模式有 {} 项，值有 {} 项", ps.len(), items.len()),
                        span,
                    );
                    return (Vec::new(), String::new());
                }
                let mut conds = Vec::new();
                let mut binds = String::new();
                for (i, p) in ps.iter().enumerate() {
                    let sub = format!("({value}).f{i}");
                    let (c, b) = self.bind_pat_at(p, &items[i], &sub, indent, span);
                    conds.extend(c);
                    binds.push_str(&b);
                }
                (conds, binds)
            }
            Pat::Array { items, rest } => {
                let d = ty.deref();
                let (elem, dynamic, static_len) = match &d {
                    CTy::Array(e, Some(n)) => {
                        if rest.is_none() && items.len() != *n {
                            self.err(
                                "LX0241",
                                format!("数组模式 {} 项，类型有 {} 项", items.len(), n),
                                span,
                            );
                            return (Vec::new(), String::new());
                        }
                        if rest.is_some() && items.len() > *n {
                            self.err(
                                "LX0241",
                                format!("数组模式至少 {} 项，类型只有 {} 项", items.len(), n),
                                span,
                            );
                            return (Vec::new(), String::new());
                        }
                        ((**e).clone(), false, Some(*n))
                    }
                    CTy::Vec(e) | CTy::Slice(e) => ((**e).clone(), true, None),
                    _ => {
                        self.err("LX0251", "数组模式的目标不是数组 / 切片 / Vec", span);
                        return (Vec::new(), String::new());
                    }
                };
                // `value` 对静态数组是元素指针别名、对 Vec/切片是句柄结构体
                let mut conds = Vec::new();
                let mut binds = String::new();
                if dynamic {
                    let len = if rest.is_some() {
                        format!("({value}).len >= (int64_t){}", items.len())
                    } else {
                        format!("({value}).len == (int64_t){}", items.len())
                    };
                    conds.push(len);
                }
                // 数组/切片/Vec 的元素析构不走 `moved` 路径（`emit_drop_of` 只有定长数组
                // 按下标处理），所以这里不接管所有权：绑定仍是拷贝视图，元素随容器释放
                let saved_owns = std::mem::replace(&mut self.bind_owns, false);
                // `..` 之前的项从头排、之后的项贴尾：`[.., z]` 的 z 取最后一项
                let rest_at = rest.unwrap_or(items.len());
                let count = items.len();
                for (i, p) in items.iter().enumerate() {
                    let idx = if i >= rest_at && rest.is_some() {
                        match static_len {
                            Some(n) => format!("{}", n - (count - i)),
                            None => format!("({value}).len - {}", count - i),
                        }
                    } else {
                        format!("{i}")
                    };
                    let sub = if dynamic {
                        format!("(({}*)({value}).data)[{idx}]", elem.c())
                    } else {
                        format!("({value})[{idx}]")
                    };
                    let (c, b) = self.bind_pat_at(p, &elem, &sub, indent, span);
                    conds.extend(c);
                    binds.push_str(&b);
                }
                self.bind_owns = saved_owns;
                (conds, binds)
            }
            Pat::Struct { path, fields, .. } => {
                let dty = ty.deref();
                let CTy::Named(n) = &dty else {
                    self.err("LX0251", "结构体模式的目标不是结构体或枚举", span);
                    return (Vec::new(), String::new());
                };
                // 枚举的具名字段变体：`Color::Red { r: 0, .. }` 先比 tag 再比字段
                if self.enums.contains_key(n) {
                    let Some((_, idx, vdef)) = self.variant_def_in(n, path) else {
                        self.err("LX0251", "代码生成找不到该变体", span);
                        return (Vec::new(), String::new());
                    };
                    let mut conds = vec![format!("({value}).tag == {idx}")];
                    let mut binds = String::new();
                    for (fname, p) in fields {
                        let Some((_, fty)) = vdef.named.iter().find(|(k, _)| k == fname) else {
                            self.err(
                                "LX0251",
                                format!("变体 `{}` 没有字段 `{fname}`", vdef.name),
                                span,
                            );
                            continue;
                        };
                        let sub = format!("({value}).u.{}.{fname}", vdef.name);
                        let (c, b) = self.bind_pat_at(p, fty, &sub, indent, span);
                        conds.extend(c);
                        binds.push_str(&b);
                    }
                    return (conds, binds);
                }
                let Some(fs) = self.structs.get(n).cloned() else {
                    self.err("LX0251", format!("未知类型 `{n}`"), span);
                    return (Vec::new(), String::new());
                };
                let mut conds = Vec::new();
                let mut binds = String::new();
                for (fname, p) in fields {
                    let Some((_, fty)) = fs.iter().find(|(k, _)| k == fname) else {
                        self.err("LX0251", format!("`{n}` 没有字段 `{fname}`"), span);
                        continue;
                    };
                    let sub = format!("({value}).{fname}");
                    let (c, b) = self.bind_pat_at(p, fty, &sub, indent, span);
                    conds.extend(c);
                    binds.push_str(&b);
                }
                (conds, binds)
            }
            Pat::Literal(e) => {
                let dty = ty.deref();
                if !matches!(
                    dty,
                    CTy::I8
                        | CTy::I16
                        | CTy::I32
                        | CTy::U32
                        | CTy::I64
                        | CTy::Isize
                        | CTy::Usize
                        | CTy::U64
                        | CTy::U8
                        | CTy::U16
                        | CTy::F64
                        | CTy::Bool
                        | CTy::Char
                        | CTy::Str
                ) {
                    self.err(
                        "LX0251",
                        format!("`{}` 类型不能用字面量模式比较", dty.c()),
                        span,
                    );
                    return (Vec::new(), String::new());
                }
                let (x, _) = self.expr_expect(e, Some(dty.clone()));
                let cond = match dty {
                    CTy::Str => format!("lx_str_eq({value}, {x})"),
                    _ => format!("({value}) == ({x})"),
                };
                (vec![cond], String::new())
            }
            Pat::Or(alts) => {
                // v0：`|` 组合要求各分支都不引入绑定（`0 | 1`、`Ok | Err(_)` 可以，
                // `Some(x) | None` 不行——分支不同，x 的来源字段也不同）
                if alts.iter().any(Pat::binds) {
                    self.err("LX0251", "`|` 组合的模式暂不支持内部绑定变量", span);
                    return (Vec::new(), String::new());
                }
                let mut alt_conds = Vec::new();
                for a in alts {
                    let (c, _) = self.bind_pat_at(a, ty, value, indent, span);
                    // 单条件项自身已带必要的括号；多条件先 `&&` 再括起，防 `||` 优先级串味
                    alt_conds.push(if c.len() <= 1 {
                        c.into_iter().next().unwrap_or_else(|| "1".to_string())
                    } else {
                        format!("({})", c.join(" && "))
                    });
                }
                // 整体再括一层：作为外层 `&&` 链的一项时优先级才正确
                (vec![format!("({})", alt_conds.join(" || "))], String::new())
            }
        }
    }

    /// `switch` 分支里绑定变体字段；出现嵌套模式时说明不该走这个路径
    fn bind_fields(
        &mut self,
        vdef: &VariantDef,
        fields: &Option<Vec<Pat>>,
        span: Span,
        indent: &str,
    ) -> String {
        let mut s = String::new();
        let Some(pats) = fields else {
            return s;
        };
        let named = !vdef.named.is_empty();
        for (i, p) in pats.iter().enumerate() {
            let (fname, fty) = if named {
                match vdef.named.get(i) {
                    Some((n, t)) => (n.clone(), t.clone()),
                    None => break,
                }
            } else {
                match vdef.tuple.get(i) {
                    Some(t) => (format!("f{i}"), t.clone()),
                    None => break,
                }
            };
            let init = format!("m_scrut.u.{}.{}", vdef.name, fname);
            let (conds, b) = self.bind_pat_at(p, &fty, &init, indent, span);
            if !conds.is_empty() {
                self.err("LX0251", "嵌套模式需要走 if 链，不应进入 switch", span);
            }
            s.push_str(&b);
        }
        s
    }

    /// 该模式是否必须走 if 链：字段里有字面量/嵌套变体等 `switch` 表达不了的东西
    fn pat_forces_chain(pat: &Pat) -> bool {
        match pat {
            Pat::Literal(_)
            | Pat::Tuple(_)
            | Pat::Struct { .. }
            | Pat::Or(_)
            | Pat::Array { .. } => true,
            Pat::Variant { fields, .. } => match fields {
                Some(ps) => ps.iter().any(|p| !matches!(p, Pat::Wild | Pat::Binding(_))),
                None => false,
            },
            _ => false,
        }
    }

    fn field_of(&self, base: &CTy, name: &str) -> Option<CTy> {
        let ty = base.deref();
        // 元组字段按位置命名：`.0` → `f0`
        if let CTy::Tuple(items) = &ty {
            if let Ok(i) = name.parse::<usize>() {
                return items.get(i).cloned();
            }
        }
        let n = ty.named()?;
        self.structs
            .get(n)?
            .iter()
            .find(|(f, _)| f == name)
            .map(|(_, t)| t.clone())
    }

    fn expr(&mut self, e: &Expr) -> (String, Option<CTy>) {
        self.expr_expect(e, None)
    }

    /// 在“有期望类型”的位置求值（`match` 作为值时必须走这里）
    fn expr_expect(&mut self, e: &Expr, expected: Option<CTy>) -> (String, Option<CTy>) {
        if let ExprKind::Match { .. } = &e.kind {
            return self.gen_match(e, expected, e.span);
        }
        self.expr_kind(e, expected.as_ref())
    }

    fn expr_kind(&mut self, e: &Expr, expected: Option<&CTy>) -> (String, Option<CTy>) {
        match &e.kind {
            ExprKind::Int { raw, suffix } => {
                let digits = raw.replace('_', "");
                // 后缀定宽度；没后缀就跟随期望宽度：`u32 + 1` 里的 `1` 应当是
                // `u32`，否则 C 里会退化成 unsigned int 与 int 混算，宽度和符号
                // 都对不上。窄宽度与 i32 用裸数字（它们装得进 C 的 `int`）。
                match suffix.as_deref() {
                    Some("f64") | Some("f32") => (digits, Some(CTy::F64)),
                    Some(s) => match scalar_of(s) {
                        Some(t) => (int_literal(&digits, &t), Some(t)),
                        None => (digits, Some(CTy::I32)),
                    },
                    None => match expected {
                        Some(t) if t.is_num() => (int_literal(&digits, t), Some(t.clone())),
                        _ => (digits, Some(CTy::I32)),
                    },
                }
            }
            ExprKind::Float(raw) => (raw.replace('_', ""), Some(CTy::F64)),
            ExprKind::Str(s) => (
                format!("((lx_str){{ \"{}\", INT64_C({}) }})", c_escape(s), s.len()),
                Some(CTy::Str),
            ),
            ExprKind::Char(c) => (c_char_lit(*c), Some(CTy::Char)),
            ExprKind::Byte(b) => (format!("((uint8_t){b})"), Some(CTy::U8)),
            ExprKind::Bool(b) => (b.to_string(), Some(CTy::Bool)),
            ExprKind::Path(p) if p.len() == 1 => {
                let name = &p[0];
                if let Some((x, t)) = self.cap_map.get(name) {
                    return (x.clone(), Some(t.clone()));
                }
                if let Some(t) = self.env.get(name).cloned() {
                    if self.in_defer_body && !self.taking_addr {
                        // ③ §5.1 发射期观测：defer 体里按值读到的局部量
                        // （取址的立即操作数不算按值读，与 unwind_reads 同口径）
                        self.seen_byval.insert(name.clone());
                    }
                    let x = self
                        .var_expr
                        .get(name)
                        .cloned()
                        .unwrap_or_else(|| format!("v_{name}"));
                    return (x, Some(t));
                }
                // extern fn 是静态符号绑定，不作为一等函数值传递（FFI 稿 §5.2）
                if self.externs.contains_key(name) {
                    self.err(
                        "LX0321",
                        format!(
                            "`extern fn {name}` 不能作为函数值传递（FFI 稿 §5.2：静态符号绑定，不做闭包）"
                        ),
                        e.span,
                    );
                    return ("0".into(), Some(CTy::I32));
                }
                // 函数名作为值：生成 `lx_<name>`，调用点再包成 lx_closure
                if let Some(sig) = self.fns.get(name) {
                    return (
                        format!("lx_{name}"),
                        Some(CTy::Closure {
                            params: sig.params.clone(),
                            ret: Box::new(sig.ret.clone()),
                        }),
                    );
                }
                (format!("v_{name}"), None)
            }
            ExprKind::Path(p) if p.len() == 2 => {
                if let Some(g) = self.generic_enums.get(&p[0]).cloned() {
                    if let Some(v) = g.variants.iter().find(|v| v.name == p[1]) {
                        if matches!(v.fields, VariantFields::Unit) {
                            if let Some(CTy::Named(cname)) = expected {
                                if let Some(def) = self.enums.get(cname).cloned() {
                                    if let Some(idx) =
                                        def.variants.iter().position(|d| d.name == p[1])
                                    {
                                        return (
                                            format!("(({cname}){{ .tag = {idx} }})"),
                                            Some(CTy::Named(cname.clone())),
                                        );
                                    }
                                }
                            }
                            self.err(
                                "LX0250",
                                format!(
                                    "泛型 enum 的无载荷变体 `{}::{}` 需要类型标注才能确定实参",
                                    p[0], p[1]
                                ),
                                e.span,
                            );
                            return ("0".into(), Some(CTy::I32));
                        }
                        self.err("LX0250", format!("变体 `{}` 需要构造参数", v.name), e.span);
                        return ("0".into(), Some(CTy::I32));
                    }
                }
                if let Some((ename, idx, vdef)) = self.variant_def(p) {
                    if vdef.tuple.is_empty() && vdef.named.is_empty() {
                        return (
                            format!("(({ename}){{ .tag = {idx} }})"),
                            Some(CTy::Named(ename)),
                        );
                    }
                    self.err(
                        "LX0250",
                        format!("变体 `{}` 需要构造参数", vdef.name),
                        e.span,
                    );
                }
                ("0".into(), Some(CTy::I32))
            }
            ExprKind::Block(b) => self.gen_block_value(b, expected.cloned(), e.span),
            ExprKind::SelfExpr => ("v_self".to_string(), self.env.get("self").cloned()),
            ExprKind::Group(inner) => self.expr(inner),
            ExprKind::Unary { op, expr } => {
                // `-`/`!` 的结果类型跟着操作数走，期望类型得传下去：否则
                // `let t: (u8, i16) = (7, -2)` 里的 `-2` 会被报成 i32，元组名就对不上
                let pass = match op {
                    UnOp::Neg | UnOp::Not => expected.cloned(),
                    _ => None,
                };
                // 取址的立即操作数不是按值读：打标记让 Path 分支别记 seen_byval
                // （与 `unwind_reads` 对 `&x` / `&mut x` 的判定同口径）。
                let takes_addr = matches!(op, UnOp::Ref | UnOp::RefMut)
                    && matches!(expr.kind, ExprKind::Path(_));
                let saved_taking = self.taking_addr;
                if takes_addr {
                    self.taking_addr = true;
                }
                let (x, t) = self.expr_expect(expr, pass);
                self.taking_addr = saved_taking;
                match op {
                    // 窄类型的 `-` 也要截断：`-(-128i8)` 在 C 里是 int 的 128
                    UnOp::Neg => match &t {
                        Some(nt) if nt.is_narrow_int() => (narrow_wrap(nt, &format!("-{x}")), t),
                        _ => (format!("(-{x})"), t),
                    },
                    UnOp::Not => (format!("(!{x})"), Some(CTy::Bool)),
                    UnOp::Ref | UnOp::RefMut
                        if matches!(&expr.kind, ExprKind::Slice { .. })
                            || matches!(t, Some(CTy::Slice(_))) =>
                    {
                        (x, t)
                    }
                    UnOp::Ref | UnOp::RefMut => {
                        let inner = t.unwrap_or(CTy::I32);
                        let text = if is_place_expr(expr) {
                            format!("(&{x})")
                        } else {
                            // C 不能取临时值的地址（`&3` 非法）：包成 C99 复合
                            // 字面量数组，再取首元素——生命周期到所在表达式结束，
                            // 够一次借比较/一次调用用（SPEC-CORE「右值接收者」同款）
                            let cty = inner.c();
                            format!("(&(({cty}[]){{ {x} }})[0])")
                        };
                        (text, Some(CTy::Ref(Box::new(inner), *op == UnOp::RefMut)))
                    }
                    UnOp::Deref => {
                        let inner = t.map(|t| t.deref()).unwrap_or(CTy::I32);
                        (format!("(*{x})"), Some(inner))
                    }
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                // 字面量跟随对面（与 sema 的 `num_pair` 同一口径）：`u8 + 1` 的 `1`
                // 落成 `u8`，`1 + 2.5` 的 `1` 落成 `f64`。剩下两侧都是实值的情形
                // 直接按共同类型落地。
                let (la, ra) = (self.peek_ty(lhs), self.peek_ty(rhs));
                let want = if is_bare_int_lit(lhs) && is_bare_int_lit(rhs) {
                    Some(CTy::I32)
                } else if is_bare_int_lit(rhs) {
                    la.clone().filter(|t| t.is_num())
                } else if is_bare_int_lit(lhs) {
                    ra.clone().filter(|t| t.is_num())
                } else {
                    match (&la, &ra) {
                        (Some(a), Some(b)) => promote_cty(a, b),
                        _ => None,
                    }
                };
                let (l, lt) = self.expr_expect(lhs, want.clone());
                let (r, rt) = self.expr_expect(rhs, want);
                // `impl Ord for P {}`：`a < b` 落成三次态比较。C 不能直接比结构体，
                // 而操作数可能是临时值（调用返回值、下标访问），先落到临时变量再取地址。
                if let (Some(CTy::Named(n)), Some(rt)) = (&lt, &rt) {
                    if rt == &CTy::Named(n.clone()) && self.ord_types.contains(n) {
                        let rel = match op {
                            BinOp::Lt => "< 0",
                            BinOp::Le => "<= 0",
                            BinOp::Gt => "> 0",
                            BinOp::Ge => ">= 0",
                            BinOp::Eq => "== 0",
                            BinOp::Ne => "!= 0",
                            _ => "",
                        };
                        if !rel.is_empty() {
                            let id = self.block_id;
                            self.block_id += 1;
                            let ta = format!("_oa{id}");
                            let tb = format!("_ob{id}");
                            let c = lt.clone().unwrap().c();
                            return (
                                format!(
                                    "__extension__ ({{ {c} {ta} = {l}; {c} {tb} = {r}; (lx_ord_{n}(&{ta}, &{tb}) {rel}); }})"
                                ),
                                Some(CTy::Bool),
                            );
                        }
                    }
                    // 派生的 `impl Eq for P { fn eq(&self, other: &P): bool }`：
                    // `==` / `!=` 直接调生成的 `P_eq`（C 不能对结构体用 `==`）。
                    if matches!(rt, CTy::Named(m) if m == n)
                        && !self.ord_types.contains(n)
                        && matches!(op, BinOp::Eq | BinOp::Ne)
                    {
                        if let Some(sig) = self.methods.get(&(n.clone(), "eq".to_string())).cloned()
                        {
                            let id = self.block_id;
                            self.block_id += 1;
                            let ta = format!("_ea{id}");
                            let tb = format!("_eb{id}");
                            let c = CTy::Named(n.clone()).c();
                            let a_arg = if matches!(sig.self_kind, SelfKind::Value) {
                                ta.clone()
                            } else {
                                format!("&{ta}")
                            };
                            let b_arg = match sig.params.first() {
                                Some(CTy::Ref(..)) => format!("&{tb}"),
                                Some(want) => {
                                    coerce(&Some(CTy::Named(n.clone())), want, tb.clone())
                                }
                                None => tb.clone(),
                            };
                            let call = format!("{n}_eq({a_arg}, {b_arg})");
                            let cmp = if matches!(op, BinOp::Ne) {
                                format!("!{call}")
                            } else {
                                call
                            };
                            return (
                                format!(
                                    "__extension__ ({{ {c} {ta} = {l}; {c} {tb} = {r}; {cmp}; }})"
                                ),
                                Some(CTy::Bool),
                            );
                        }
                    }
                }
                let o = match op {
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    BinOp::Mul => "*",
                    BinOp::Div => "/",
                    BinOp::Rem => "%",
                    BinOp::And => "&&",
                    BinOp::Or => "||",
                    BinOp::Eq => "==",
                    BinOp::Ne => "!=",
                    BinOp::Lt => "<",
                    BinOp::Le => "<=",
                    BinOp::Gt => ">",
                    BinOp::Ge => ">=",
                    BinOp::BitAnd => "&",
                    BinOp::BitOr => "|",
                    BinOp::BitXor => "^",
                    BinOp::Shl => "<<",
                    BinOp::Shr => ">>",
                };
                let cmp = matches!(
                    op,
                    BinOp::Eq
                        | BinOp::Ne
                        | BinOp::Lt
                        | BinOp::Le
                        | BinOp::Gt
                        | BinOp::Ge
                        | BinOp::And
                        | BinOp::Or
                );
                if lt == Some(CTy::Str) && rt == Some(CTy::Str) {
                    return match op {
                        BinOp::Add => (format!("lx_str_concat({l}, {r})"), Some(CTy::Str)),
                        BinOp::Eq => (format!("lx_str_eq({l}, {r})"), Some(CTy::Bool)),
                        BinOp::Ne => (format!("(!lx_str_eq({l}, {r}))"), Some(CTy::Bool)),
                        BinOp::Lt => (format!("(lx_str_cmp({l}, {r}) < 0)"), Some(CTy::Bool)),
                        BinOp::Le => (format!("(lx_str_cmp({l}, {r}) <= 0)"), Some(CTy::Bool)),
                        BinOp::Gt => (format!("(lx_str_cmp({l}, {r}) > 0)"), Some(CTy::Bool)),
                        BinOp::Ge => (format!("(lx_str_cmp({l}, {r}) >= 0)"), Some(CTy::Bool)),
                        _ => {
                            self.err("LX0251", "字符串只支持 `+` 拼接与比较", e.span);
                            ("0".into(), Some(CTy::Bool))
                        }
                    };
                }
                // 浮点取模：C 的 `%` 只接受整数，f64 走 libm 的 `fmod`
                //（`math.h` 已在前导引入，`-lm` 在链接期无条件补）。结果符号跟随被除数。
                if matches!(op, BinOp::Rem) && (lt == Some(CTy::F64) || rt == Some(CTy::F64)) {
                    return (format!("fmod({l}, {r})"), Some(CTy::F64));
                }
                let t = if cmp {
                    Some(CTy::Bool)
                } else {
                    match (&lt, &rt) {
                        (Some(a), Some(b)) if a.is_num() && b.is_num() => {
                            // 与 sema 的 `promote_numeric` 同一张表（SPEC §12）。
                            // 兜底只服务「字面量在 C 侧落成 `int`」这种两侧符号不同的
                            // 情形（`u8 + (-1)`），sema 已把它算成同型，这里按窄侧收敛。
                            promote_cty(a, b).or_else(|| {
                                if let Some(w) = wide_int_union(a, b) {
                                    Some(w)
                                } else if a.is_narrow_int() {
                                    Some(a.clone())
                                } else if b.is_narrow_int() {
                                    Some(b.clone())
                                } else {
                                    Some(CTy::I32)
                                }
                            })
                        }
                        _ => lt.clone().or(rt.clone()),
                    }
                };
                // 窄宽度的结果回落到本类型：C 里整型提升会把 `u8 + u8` 算成 int，
                // 不截断就等于没有宽度（改前 `200u8 + 200u8` 打成 400）。
                match &t {
                    Some(nt) if !cmp && nt.is_narrow_int() => {
                        let raw = format!("{l} {o} {r}");
                        (narrow_wrap(nt, &raw), t)
                    }
                    _ => (format!("({l} {o} {r})"), t),
                }
            }
            ExprKind::Cast { expr, ty } => {
                let (x, _) = self.expr(expr);
                match self.cty_of(ty) {
                    // 整数目标收窄走掩码（`-1 as u8` 必须是 255，而不是看编译器心情）
                    Some(t) if t.is_int() => (int_cast(&t, &x), Some(t)),
                    // `char` 在 C 里就是一字节整数，`u32 as char` / `'A' as u32` 直接强转
                    Some(t) if t.is_num() || matches!(t, CTy::Char) => {
                        (format!("(({}){})", t.c(), x), Some(t))
                    }
                    _ => {
                        self.err("LX0251", "代码生成暂不支持该类型转换", e.span);
                        (x, None)
                    }
                }
            }
            ExprKind::Field { base, name } => {
                let (b, bt) = self.expr(base);
                let Some(bt) = bt else {
                    self.err("LX0251", "代码生成无法推断字段访问的类型", e.span);
                    return (format!("{b}.{name}"), None);
                };
                let ft = self.field_of(&bt, name);
                if ft.is_none() {
                    self.err("LX0251", format!("代码生成找不到字段 `{name}`"), e.span);
                }
                let arrow = matches!(bt, CTy::Ref(..));
                let fname = match bt.deref() {
                    CTy::Tuple(_) => format!("f{name}"),
                    _ => name.clone(),
                };
                (format!("{b}{}{fname}", if arrow { "->" } else { "." }), ft)
            }
            ExprKind::Slice {
                base,
                lo,
                hi,
                inclusive,
            } => {
                let (b, bt) = self.expr(base);
                // 基址是引用（`&self` 容器接收者里的 `self[..]`、`&v[..]`）时先解一层，
                // 否则 `Ref(Vec)` / `Ref(Str)` 落不到下面任何一个分支
                let by_ref = matches!(&bt, Some(CTy::Ref(..)));
                let b = if by_ref { format!("(*{b})") } else { b };
                let bt = bt.map(|t| t.deref());
                if bt == Some(CTy::Str) {
                    let id = self.block_id;
                    self.block_id += 1;
                    let tmp = format!("_ss{id}");
                    let lo_s = match lo {
                        Some(x) => self.expr(x).0,
                        None => "0".into(),
                    };
                    let hi_s = match hi {
                        Some(x) => {
                            let h = self.expr(x).0;
                            if *inclusive {
                                format!("(({h}) + 1)")
                            } else {
                                h
                            }
                        }
                        None => format!("{tmp}.len"),
                    };
                    return (
                        format!(
                            "__extension__ ({{ lx_str {tmp} = {b}; lx_str_slice({tmp}, (int64_t)({lo_s}), (int64_t)({hi_s})); }})"
                        ),
                        Some(CTy::Str),
                    );
                }
                let (data, n, et) = match bt {
                    Some(CTy::Array(elem, Some(n))) => {
                        (format!("(void*)({b})"), n.to_string(), *elem)
                    }
                    Some(CTy::Vec(elem)) => (format!("({b}).data"), format!("({b}).len"), *elem),
                    Some(CTy::Slice(elem)) => (format!("({b}).data"), format!("({b}).len"), *elem),
                    _ => {
                        self.err("LX0251", "代码生成只支持对数组或 Vec 取切片", e.span);
                        ("NULL".into(), "0".into(), CTy::I32)
                    }
                };
                let name = self.ensure_slice(&et);
                let lo_s = match lo {
                    Some(x) => self.expr(x).0,
                    None => "0".into(),
                };
                let hi_s = match hi {
                    Some(x) => {
                        let h = self.expr(x).0;
                        if *inclusive {
                            format!("(({h}) + 1)")
                        } else {
                            h
                        }
                    }
                    None => n.clone(),
                };
                return (
                    format!("{name}_range({data}, {n}, (int64_t)({lo_s}), (int64_t)({hi_s}))"),
                    Some(CTy::Slice(Box::new(et))),
                );
            }
            ExprKind::Try(inner) => {
                let (x, xt) = self.expr(inner);
                let Some(CTy::Named(oname)) = xt.clone() else {
                    self.err("LX0250", "`?` 的操作数不是 Option 或 Result", e.span);
                    return ("0".into(), Some(CTy::I32));
                };
                let Some(args) = self.inst_args.get(&oname).cloned() else {
                    self.err(
                        "LX0250",
                        format!("`?` 无法解析 `{oname}` 的类型实参"),
                        e.span,
                    );
                    return ("0".into(), Some(CTy::I32));
                };
                let base = self.inst_base.get(&oname).cloned().unwrap_or_default();
                let elem = args.first().cloned().unwrap_or(CTy::I32);
                // 用 `fn_ret` 而不是 `ret`：循环体/块生成时 `ret` 会被临时置成
                // Unit（表示块不产出值），但 `?` 提前返回的出口始终是所在函数（§4.2）
                let CTy::Named(rname) = self.fn_ret.clone() else {
                    self.err("LX0250", "`?` 只能用于返回 Option 或 Result 的函数", e.span);
                    return ("0".into(), Some(elem));
                };
                let id = self.block_id;
                self.block_id += 1;
                let tmp = format!("_try{id}");
                if base == "Option" {
                    let def = self.enums.get(&oname).cloned();
                    let some = def
                        .as_ref()
                        .and_then(|d| d.variants.iter().position(|v| v.name == "Some"))
                        .unwrap_or(0);
                    let rdef = self.enums.get(&rname).cloned();
                    let rnone = rdef
                        .as_ref()
                        .and_then(|d| d.variants.iter().position(|v| v.name == "None"))
                        .unwrap_or(1);
                    // `?` 提前返回同样是函数出口，必须先跑已登记的 defer，再按 §4.2
                    // 逆序释放已初始化的局部量（含形参），最后才把 Err 交回去
                    let mut dsp = String::new();
                    self.cancel_groups_on_exit(&mut dsp);
                    // `?` 早退是错误退出路径：`errdefer` 与 `defer` 都要跑
                    //（错误路径设计稿 §5.2）
                    self.append_defers_with_error(0, &mut dsp);
                    self.append_cleanups(0, &mut dsp);
                    // `?` 提前返回同样是一次函数出口：帧链必须弹净。只跑 defer/
                    // cleanup 就跳走会把降落垫留在链上——阶段 1 起还会连带 arena
                    // 水位一起漏（每走一次早退漏一层）。
                    self.restore_unwind_to(0, &mut dsp);
                    if self.has_payload() {
                        let _ = writeln!(dsp, "{}lx_frame_retire_flush();", self.indent());
                    }
                    let dsp = format!("{} LX_RETHROW_IF_PANICKING();", dsp.replace('\n', " "));
                    // `()` 载荷没有数据，取占位 0，避免生成 `void` 表达式
                    let val = if elem == CTy::Unit {
                        "0".to_string()
                    } else {
                        format!("{tmp}.u.Some.f0")
                    };
                    return (
                        format!(
                            "__extension__ ({{ {oname} {tmp} = {x}; if ({tmp}.tag != {some}) {{ {dsp} return (({rname}){{ .tag = {rnone} }}); }} {val}; }})"
                        ),
                        Some(elem),
                    );
                }
                if base == "Result" {
                    let def = self.enums.get(&oname).cloned();
                    let ok = def
                        .as_ref()
                        .and_then(|d| d.variants.iter().position(|v| v.name == "Ok"))
                        .unwrap_or(0);
                    let rbase = self.inst_base.get(&rname).cloned().unwrap_or_default();
                    if rbase != "Result" {
                        self.err("LX0250", "`?` 只能用于返回 Result 的函数", e.span);
                        return ("0".into(), Some(elem));
                    }
                    let rdef = self.enums.get(&rname).cloned();
                    let rerr = rdef
                        .as_ref()
                        .and_then(|d| d.variants.iter().position(|v| v.name == "Err"))
                        .unwrap_or(1);
                    // 设计稿 §5.3：错误值必须先构造好并挂 GC 根，再跑清理——
                    // `errdefer`/析构里若引用块内变量，清理先跑会把值释放掉。
                    let ret_tmp = format!("_rtry{id}");
                    let mut dsp = String::new();
                    let ind = self.indent();
                    let _ = writeln!(dsp, "{ind}{rname} {ret_tmp};");
                    let _ = writeln!(dsp, "{ind}{ret_tmp}.tag = {rerr};");
                    let _ = writeln!(
                        dsp,
                        "{ind}memcpy(&{ret_tmp}.u.Err, &{tmp}.u.Err, sizeof {ret_tmp}.u.Err);"
                    );
                    self.gc_root(&mut dsp, &CTy::Named(rname.clone()), &ret_tmp);
                    self.cancel_groups_on_exit(&mut dsp);
                    self.append_defers_with_error(0, &mut dsp);
                    self.append_cleanups(0, &mut dsp);
                    // `?` 提前返回同样是一次函数出口：帧链必须弹净。只跑 defer/
                    // cleanup 就跳走会把降落垫留在链上——阶段 1 起还会连带 arena
                    // 水位一起漏（每走一次早退漏一层）。
                    self.restore_unwind_to(0, &mut dsp);
                    if self.has_payload() {
                        let _ = writeln!(dsp, "{}lx_frame_retire_flush();", self.indent());
                    }
                    let dsp = format!("{} LX_RETHROW_IF_PANICKING();", dsp.replace('\n', " "));
                    let val = if elem == CTy::Unit {
                        "0".to_string()
                    } else {
                        format!("{tmp}.u.Ok.f0")
                    };
                    // 错误载荷只搬 `.Err` 那一支：`u` 是覆盖所有变体的共用
                    // 联合，成功类型不同（`Result<(), E>` 的 `?` 用在返回
                    // `Result<T, E>` 的函数里）时两边 Ok 载荷布局不一致，
                    // 整体拷贝 `u` 会让 C 报 incompatible type；错误类型按
                    // §6.8.9 必须一致，所以 `.Err` 的结构是同一份，用 `memcpy`
                    // 搬它避开变体名/字段名差异。
                    return (
                        format!(
                            "__extension__ ({{ {oname} {tmp} = {x}; if ({tmp}.tag != {ok}) {{ {dsp} return {ret_tmp}; }} {val}; }})"
                        ),
                        Some(elem),
                    );
                }
                self.err("LX0250", format!("`?` 不支持 `{oname}` 这个类型"), e.span);
                return ("0".into(), Some(elem));
            }
            ExprKind::Index { base, index } => {
                let (b, bt) = self.expr(base);
                // `&self` 收到的下标基址是指针（容器 impl 的指针接收者、`&v[i]` 之类），
                // 先解一层引用，下面的分支才认得它是数组/切片/Vec/str
                let by_ref = matches!(&bt, Some(CTy::Ref(..)));
                let b = if by_ref { format!("(*{b})") } else { b };
                let (i, ity) = self.expr(index);
                let et = match bt.map(|t| t.deref()) {
                    Some(CTy::Array(elem, _)) => Some(*elem),
                    Some(CTy::Slice(elem)) => {
                        let elem = *elem;
                        let sname = self.ensure_slice(&elem);
                        // 指向 `const` 的引用不能塞进非 const 的临时指针（-Wdiscarded-qualifiers）
                        let q = if by_ref { "const " } else { "" };
                        return (
                            format!(
                                "(*({{ {q}{sname} _s = ({b}); int64_t _i = (int64_t)({i}); {sname}_check(&_s, _i); &((({} *)_s.data)[_i]); }}))",
                                elem.c()
                            ),
                            Some(elem),
                        );
                    }
                    Some(CTy::Vec(elem)) => {
                        let elem = *elem;
                        let vname = self.ensure_vec(&elem);
                        let q = if by_ref { "const " } else { "" };
                        return (
                            format!(
                                "(*({{ {q}{vname} _v = ({b}); int64_t _i = (int64_t)({i}); {vname}_check(&_v, _i); &((({} *)_v.data)[_i]); }}))",
                                elem.c()
                            ),
                            Some(elem),
                        );
                    }
                    Some(CTy::Str) => {
                        let id = self.block_id;
                        self.block_id += 1;
                        let tmp = format!("_sid{id}");
                        return (
                            format!(
                                "__extension__ ({{ lx_str {tmp} = {b}; lx_str_at({tmp}, (int64_t)({i})); }})"
                            ),
                            Some(CTy::U8),
                        );
                    }
                    Some(CTy::Map(k, v)) => {
                        // `m[k]`：按键查表，把值**按值**拷出来（与 `Vec` 下标同口径）。
                        // 缺键走 panic 通道（`lx_panic_raise`）：能被 `catch` 接住，
                        // 也会照常跑 `defer`/`drop`。
                        let k = *k;
                        let v = *v;
                        let mname = self.ensure_map(&k, &v);
                        let kk = coerce(&ity, &k, i);
                        self.block_id += 1;
                        let id = self.block_id;
                        let f = format!("_mf{id}");
                        let slot = format!("_mi{id}");
                        let tmp = format!("_mv{id}");
                        let msg = "map 下标：键不存在（要可选值用 `get`，要默认值用 `get_or`）";
                        // 语句表达式的最后一条语句必须带分号，否则 GCC 解析不过
                        let val = if v == CTy::Unit {
                            "lx_nothing();".to_string()
                        } else {
                            format!("{} {tmp} = {tmp}m.vals[{slot}]; {tmp};", v.c())
                        };
                        return (
                            format!(
                                "__extension__ ({{ {mname} {tmp}m = {b}; int {f} = 0; \
                                 int64_t {slot} = {mname}_slot(&{tmp}m, {kk}, &{f}); \
                                 if (!{f}) lx_panic_raise((lx_str){{ \"{msg}\", \
                                 (int64_t)(sizeof(\"{msg}\") - 1) }}); {val} }})"
                            ),
                            Some(v),
                        );
                    }
                    Some(other) => {
                        let _ = other;
                        self.err("LX0251", "代码生成暂不支持该类型下标", e.span);
                        None
                    }
                    None => None,
                };
                (format!("{b}[{i}]"), et)
            }
            ExprKind::Array(items) => {
                // 期望类型给了元素类型就用它：`let a: [u8; 3] = [7, 8, 9]` 的元素要真落成
                // `uint8_t`，否则 C 里 `(int32_t[3]){…}` 初始化 `uint8_t[3]` 直接编不过
                let want = match expected {
                    Some(CTy::Array(elem, _)) => Some((**elem).clone()),
                    _ => None,
                };
                let mut ty = None;
                let mut parts = Vec::new();
                for it in items {
                    let (x, t) = self.expr_expect(it, want.clone());
                    let t = t.or_else(|| want.clone());
                    if ty.is_none() {
                        ty = t.clone();
                    }
                    parts.push((x, t));
                }
                let et = ty.clone().unwrap_or(CTy::I32);
                let n = items.len();
                let at = CTy::Array(Box::new(et.clone()), Some(n));
                let body = parts
                    .iter()
                    .map(|(x, t)| coerce(t, &et, x.clone()))
                    .collect::<Vec<_>>()
                    .join(", ");
                (format!("(({}[{}]){{{}}})", et.c(), n, body), Some(at))
            }
            ExprKind::Tuple(items) => {
                // 空元组就是 unit
                if items.is_empty() {
                    return ("0".into(), Some(CTy::Unit));
                }
                let mut parts = Vec::new();
                let mut ts = Vec::new();
                for it in items {
                    // 期望类型里对应的元素类型交给元素表达式，`(None, 0)` 这类才好推断
                    let want = match expected {
                        Some(CTy::Tuple(want_ts)) if want_ts.len() == items.len() => {
                            Some(want_ts[ts.len()].clone())
                        }
                        _ => None,
                    };
                    let (x, t) = self.expr_expect(it, want.clone());
                    let t = t.or(want).unwrap_or(CTy::I32);
                    parts.push(x);
                    ts.push(t);
                }
                let name = self.ensure_tuple(&ts);
                let body = parts
                    .iter()
                    .enumerate()
                    .map(|(i, x)| format!(".f{i} = {x}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                (format!("(({name}){{ {body} }})"), Some(CTy::Tuple(ts)))
            }
            ExprKind::ArrayRepeat { elem, count } => {
                let want = match expected {
                    Some(CTy::Array(e, _)) => Some((**e).clone()),
                    _ => None,
                };
                let (x, t) = self.expr_expect(elem, want.clone());
                let t = t.or(want);
                let (c, _) = self.expr(count);
                let et = t.unwrap_or(CTy::I32);
                let at = CTy::Array(Box::new(et.clone()), array_len(count));
                (
                    format!(
                        "(({}[{}]){{[0 ... (int)(({}) - 1)] = {}}})",
                        et.c(),
                        c,
                        c,
                        x
                    ),
                    Some(at),
                )
            }
            ExprKind::StructLit { path, fields, rest } => {
                let Some(name) = path.last().cloned() else {
                    self.err("LX0251", "空的结构体字面量路径", e.span);
                    return ("0".into(), None);
                };
                // 枚举变体不带类型参数，`..base` 无法保证同变体（sema 已拦，这里兜底）
                if rest.is_some() && path.len() == 2 {
                    self.err("LX0226", "枚举变体的函数式更新暂不支持：请写全字段", e.span);
                    return ("0".into(), None);
                }
                // 枚举的具名字段变体构造：`Color::Rgb { r: 255, g: 0, b: 0 }`
                if path.len() == 2 {
                    if let Some((_, idx, vdef)) = self.variant_def_in(&path[0], path) {
                        if !vdef.named.is_empty() {
                            let mut parts = Vec::new();
                            for (fname, fty) in &vdef.named {
                                let Some(fi) = fields.iter().find(|f| &f.name == fname) else {
                                    self.err("LX0251", format!("缺少字段 `{fname}`"), e.span);
                                    continue;
                                };
                                let v = match &fi.value {
                                    Some(v) => {
                                        let (x, vt) = self.expr_expect(v, Some(fty.clone()));
                                        coerce(&vt, fty, x)
                                    }
                                    None => {
                                        let t = self.env.get(fname).cloned();
                                        let x = self
                                            .var_expr
                                            .get(fname)
                                            .cloned()
                                            .unwrap_or_else(|| format!("v_{fname}"));
                                        coerce(&t, fty, x)
                                    }
                                };
                                parts.push((fname.clone(), fty.clone(), v));
                            }
                            for fi in fields {
                                if !vdef.named.iter().any(|(n, _)| n == &fi.name) {
                                    self.err(
                                        "LX0251",
                                        format!("变体 `{}` 没有字段 `{}`", vdef.name, fi.name),
                                        e.span,
                                    );
                                }
                            }
                            let ctor = self.enum_ctor(&path[0], idx, &vdef.name, &parts);
                            return (ctor, Some(CTy::Named(path[0].clone())));
                        }
                    }
                }
                // 函数式更新：结果类型就是基值的具体类型（sema 已校验两边同结构体），
                // 泛型实参由基值定死，不必再从字段初值反推。
                let rest_cn = match rest.as_ref().map(|r| self.peek_ty(r)) {
                    Some(Some(CTy::Named(cn))) => Some(cn),
                    _ => None,
                };
                // 期望类型已经给出具体实例（函数返回 `Pair<T>` 且 T 已替换）时直接用
                let expected_cn = match expected {
                    Some(CTy::Named(cn))
                        if self.inst_base.get(cn).map(|b| b == &name).unwrap_or(false) =>
                    {
                        Some(cn.clone())
                    }
                    _ => None,
                };
                // 泛型 struct：按字段初值的类型推断实参，再生成/取回具体 typedef
                let (cname, def) = if let Some(cn) = rest_cn {
                    match self.structs.get(&cn).cloned() {
                        Some(fields) => (cn, fields),
                        None => {
                            self.err("LX0250", format!("未知的具体类型 `{cn}`"), e.span);
                            return ("0".into(), None);
                        }
                    }
                } else if let Some(cn) = expected_cn {
                    match self.structs.get(&cn).cloned() {
                        Some(fields) => (cn, fields),
                        None => {
                            self.err("LX0250", format!("未知的具体类型 `{cn}`"), e.span);
                            return ("0".into(), None);
                        }
                    }
                } else if let Some(g) = self.generic_structs.get(&name).cloned() {
                    let gens: Vec<String> = g.generics.iter().map(|p| p.name.clone()).collect();
                    let mut map = HashMap::new();
                    for fi in fields {
                        let Some(decl) = g.fields.iter().find(|f| f.name == fi.name) else {
                            continue;
                        };
                        let at = match &fi.value {
                            Some(v) => self.peek_ty(v),
                            None => self.env.get(&fi.name).cloned(),
                        };
                        if let Some(at) = at {
                            self.unify_type(&decl.ty, &at, &gens, &mut map);
                        }
                    }
                    let mut args = Vec::new();
                    let mut ok = true;
                    for gn in &gens {
                        match map.get(gn) {
                            Some(t) => args.push(t.clone()),
                            None => {
                                self.err(
                                    "LX0250",
                                    format!("无法从字段初值推断 `{name}` 的泛型实参 `{gn}`"),
                                    e.span,
                                );
                                ok = false;
                                break;
                            }
                        }
                    }
                    if !ok {
                        return ("0".into(), Some(CTy::I32));
                    }
                    let Some(cn) = self.instantiate_struct(&name, &args) else {
                        return ("0".into(), Some(CTy::I32));
                    };
                    let d = self.structs.get(&cn).cloned().unwrap_or_default();
                    (cn, d)
                } else {
                    // 预置库公开类型（`FfiError` → `core__ffi__FfiError`）按后缀唯一兜底
                    let resolved = self
                        .qualified_type_name(&name)
                        .unwrap_or_else(|| name.clone());
                    let Some(def) = self.structs.get(&resolved).cloned() else {
                        self.err(
                            "LX0250",
                            format!("代码生成暂不支持该构造（`{name}` 不是已知 struct）"),
                            e.span,
                        );
                        return ("0".into(), Some(CTy::I32));
                    };
                    (resolved, def)
                };
                // (字段名, 值表达式, 是否是裸数组初始化器)
                let mut parts: Vec<(String, String, bool)> = Vec::new();
                for fi in fields {
                    let Some(fty) = def
                        .iter()
                        .find(|(f, _)| f == &fi.name)
                        .map(|(_, t)| t.clone())
                    else {
                        self.err(
                            "LX0251",
                            format!("代码生成找不到字段 `{}`", fi.name),
                            e.span,
                        );
                        continue;
                    };
                    let mut is_arr = false;
                    let v = match &fi.value {
                        Some(v) => {
                            if let (CTy::Array(elem, Some(n)), ExprKind::Array(items)) =
                                (&fty, &v.kind)
                            {
                                is_arr = true;
                                let mut elems = Vec::new();
                                for item in items {
                                    let (x, vt) = self.expr(item);
                                    elems.push(coerce(&vt, elem, x));
                                }
                                if items.len() != *n {
                                    self.err(
                                        "LX0251",
                                        format!("数组字段 `{}` 需要 {n} 个元素", fi.name),
                                        v.span,
                                    );
                                }
                                format!("{{ {} }}", elems.join(", "))
                            } else {
                                let (x, vt) = self.expr_expect(v, Some(fty.clone()));
                                coerce(&vt, &fty, x)
                            }
                        }
                        None => {
                            let t = self.env.get(&fi.name).cloned();
                            let x = self
                                .var_expr
                                .get(&fi.name)
                                .cloned()
                                .unwrap_or_else(|| format!("v_{}", fi.name));
                            coerce(&t, &fty, x)
                        }
                    };
                    parts.push((fi.name.clone(), v, is_arr));
                }
                // 函数式更新：先算显式字段（保持书写顺序），再算基值，最后补齐
                // 没显式给出的字段。C 数组不可整体赋值，数组字段走 memcpy。
                if let Some(r) = rest {
                    self.rest_seq += 1;
                    let id = self.rest_seq;
                    let mut src = format!("{cname} _r{id};");
                    for (fname, v, is_arr) in &parts {
                        if *is_arr {
                            let et = def
                                .iter()
                                .find(|(f, _)| f == fname)
                                .map(|(_, t)| match t {
                                    CTy::Array(e, _) => e.c(),
                                    _ => "int".to_string(),
                                })
                                .unwrap_or_else(|| "int".to_string());
                            src.push_str(&format!(
                                " {{ {et} _t{id}_{fname}[] = {v}; memcpy(_r{id}.{fname}, _t{id}_{fname}, sizeof(_r{id}.{fname})); }}"
                            ));
                        } else {
                            src.push_str(&format!(" _r{id}.{fname} = {v};"));
                        }
                    }
                    let (bx, _) = self.expr_expect(r, Some(CTy::Named(cname.clone())));
                    src.push_str(&format!(" {cname} _b{id} = {bx};"));
                    for (fname, fty) in &def {
                        if parts.iter().any(|(n, _, _)| n == fname) {
                            continue;
                        }
                        if matches!(fty, CTy::Array(..)) {
                            src.push_str(&format!(
                                " memcpy(_r{id}.{fname}, _b{id}.{fname}, sizeof(_r{id}.{fname}));"
                            ));
                        } else {
                            src.push_str(&format!(" _r{id}.{fname} = _b{id}.{fname};"));
                        }
                    }
                    src.push_str(&format!(" _r{id}; }})"));
                    return (format!("__extension__ ({{ {src}"), Some(CTy::Named(cname)));
                }
                (
                    format!(
                        "(({cname}){{{}}})",
                        parts
                            .iter()
                            .map(|(n, v, _)| format!(".{n} = {v}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    Some(CTy::Named(cname)),
                )
            }
            ExprKind::Closure { params, ret, body } => {
                self.closure(params, ret, body, e.span, expected.cloned())
            }
            ExprKind::SpawnThread { body } => {
                // §17.4：先按普通闭包生成（提升 + env），再交给 lx_thread_spawn。
                // 结果槽内联在句柄 GC 对象之后，等待方 memcpy 取回。
                let (cc, ct) = self.expr(body);
                let ret = match &ct {
                    Some(CTy::Closure { ret, .. }) => (**ret).clone(),
                    _ => CTy::Unit,
                };
                self.lambda_id += 1;
                let id = self.lambda_id;
                let name = format!("lx_thread_body_{id}");
                let retc = ret.c();
                let work = if ret == CTy::Unit {
                    "        ((void (*)(void *))_h->task.fn)(_h->task.env);\n".to_string()
                } else {
                    format!(
                        "        {retc} _r = (({retc} (*)(void *))_h->task.fn)(_h->task.env);\n        memcpy(lx_thread_ret(_h), &_r, sizeof(_r));\n"
                    )
                };
                let body_src = format!(
                    "    lx_thread_handle *_h = (lx_thread_handle *)arg;\n    lx_gc_tls_init();\n    /* §10.4：本线程就是保护边界，闭包函数体的报告往这里汇 */\n    lx_cleanup_report *_lx_sink = lx_cleanup_sink;\n    lx_cleanup_sink = &_h->cleanup;\n    lx_unwind_frame _uf;\n    _uf.prev = lx_unwind_top;\n    lx_unwind_top = &_uf;\n    if (lx_setjmp(_uf.jb) == 0) {{\n{work}        lx_unwind_top = _uf.prev;\n    }} else {{\n        lx_unwind_top = _uf.prev;\n        _h->has_panic = 1;\n        /* ② §5.4：载荷直接借用 `lx_panic_msg`（`lx_panic_raise` 已把它挂到 GC 根），\n           不做堆拷贝——否则句柄释放会把消息缓冲发掉，而等待方还要拿它渲染。 */\n        _h->panic_msg = lx_panic_msg;\n        lx_panicking = 0;\n    }}\n    pthread_mutex_lock(&_h->mtx);\n    _h->done = 1;\n    pthread_cond_broadcast(&_h->cv);\n    pthread_mutex_unlock(&_h->mtx);\n    lx_cleanup_sink = LX_RELOAD(_lx_sink);\n    lx_gc_thread_exit();\n    return 0;\n"
                );
                self.push_lambda(name.clone(), format!("void *{name}(void *arg)"), body_src);
                let retsz = if ret == CTy::Unit {
                    "0".to_string()
                } else {
                    format!("sizeof({retc})")
                };
                let code = format!(
                    "__extension__ ({{ lx_closure _st{id} = {cc}; lx_thread_handle *_h{id} = lx_thread_spawn(&_st{id}, {retsz}, &{name}); _h{id}; }})"
                );
                (code, Some(CTy::ThreadHandle(Box::new(ret))))
            }
            ExprKind::Spawn { body } => {
                // §17.3：spawn 提交到执行器工作队列（可被 work stealing）。
                // 与 spawn_thread 同一条闭包管线（提升 + env），任务体包装不同：
                // 工作线程已有 GC TLS，不重新 init；完成后归还组引用。
                // M7：任务体含真挂起 await → 任务化——任务体编译为 poll
                // 状态机闭包，包装改 poll 循环（Pending 让出 worker，waker
                // 唤醒后重新入队，可被任意工作线程窃走恢复）。
                let Some(gname) = self.task_groups.last().cloned() else {
                    self.err(
                        "LX0251",
                        "spawn 必须在 task_group 块内生成（sema 已拦，这里兜底）",
                        e.span,
                    );
                    return ("0".into(), None);
                };
                let ExprKind::Closure {
                    params: _,
                    ret: ann,
                    body: cb,
                } = &body.kind
                else {
                    self.err("LX0290", "`spawn` 的对象必须是表达式", e.span);
                    return ("0".into(), None);
                };
                let taskified = self.spawn_body_suspends(cb);
                let (cc, ret) = if taskified {
                    let (lit, rty) = self.gen_spawn_taskified(cb, ann, e.span);
                    (lit, rty.unwrap_or(CTy::Unit))
                } else {
                    let (cc, ct) = self.expr(body);
                    let ret = match &ct {
                        Some(CTy::Closure { ret, .. }) => (**ret).clone(),
                        _ => CTy::Unit,
                    };
                    (cc, ret)
                };
                self.lambda_id += 1;
                let id = self.lambda_id;
                let name = format!("lx_task_body_{id}");
                let retc = ret.c();
                let work = if taskified {
                    // 任务体状态机 poll 循环：Ready 走完成路径；Pending 让出
                    // worker（挂起登记持久根；已唤醒则立即重入队自己）
                    "        pthread_mutex_lock(&_h->mtx);\n        _h->queued = 0;\n        _h->suspended = 0;\n        lx_gc_root_remove(_h->tsm_env);\n        pthread_mutex_unlock(&_h->mtx);\n        int _pr;\n        for (;;) {\n            _pr = ((int (*)(void *, void *, void *))_h->task.fn)(_h->task.env, lx_task_ret(_h), (void *)_h);\n            if (_pr == 0) break;\n            pthread_mutex_lock(&_h->mtx);\n            if (_h->wake_pending) {\n                _h->wake_pending = 0;\n                _h->queued = 1;\n                lx_task_resubmit(_h);\n                pthread_mutex_unlock(&_h->mtx);\n                lx_unwind_top = _uf.prev;\n                lx_task_cur = _sc;\n                lx_task_group_cur = _sg;\n                return;\n            }\n            _h->suspended = 1;\n            lx_gc_root_add(_h->tsm_env);\n            pthread_mutex_unlock(&_h->mtx);\n            lx_unwind_top = _uf.prev;\n            lx_task_cur = _sc;\n            lx_task_group_cur = _sg;\n            return;\n        }\n".to_string()
                } else if ret == CTy::Unit {
                    "        ((void (*)(void *))_h->task.fn)(_h->task.env);\n".to_string()
                } else {
                    format!(
                        "        {retc} _r = (({retc} (*)(void *))_h->task.fn)(_h->task.env);\n        memcpy(lx_task_ret(_h), &_r, sizeof(_r));\n"
                    )
                };
                let body_src = if taskified {
                    format!(
                        "    lx_task_handle *_h = (lx_task_handle *)arg;\n    lx_task_handle *_sc = lx_task_cur;\n    lx_task_group *_sg = lx_task_group_cur;\n    lx_task_cur = _h;\n    lx_task_group_cur = _h->group;\n    /* §10.4：本任务就是保护边界，函数体的报告往这里汇 */\n    lx_cleanup_report *_lx_sink = lx_cleanup_sink;\n    lx_cleanup_sink = &_h->cleanup;\n    lx_unwind_frame _uf;\n    _uf.prev = lx_unwind_top;\n    lx_unwind_top = &_uf;\n    if (lx_setjmp(_uf.jb) == 0) {{\n{work}        lx_unwind_top = _uf.prev;\n    }} else {{\n        lx_unwind_top = _uf.prev;\n        _h->has_panic = 1;\n        /* ② §5.4：载荷直接借用 `lx_panic_msg`（`lx_panic_raise` 已把它挂到 GC 根），\n           不做堆拷贝——否则句柄释放会把消息缓冲发掉，而等待方还要拿它渲染。 */\n        _h->panic_msg = lx_panic_msg;\n        lx_panicking = 0;\n        lx_gc_root_remove(_h->tsm_env);\n    }}\n    /* 取消不算失败，只记到 TaskOutcome（§10.1） */\n    if (_h->cancelled) _h->cleanup.cancelled = 1;\n    lx_cleanup_sink = LX_RELOAD(_lx_sink);\n    lx_task_cur = _sc;\n    lx_task_group_cur = _sg;\n    lx_task_group_task_done(_h);\n    lx_task_finish(_h);\n"
                    )
                } else {
                    format!(
                        "    lx_task_handle *_h = (lx_task_handle *)arg;\n    lx_task_handle *_sc = lx_task_cur;\n    lx_task_group *_sg = lx_task_group_cur;\n    lx_task_cur = _h;\n    lx_task_group_cur = _h->group;\n    /* §10.4：本任务就是保护边界，函数体的报告往这里汇 */\n    lx_cleanup_report *_lx_sink = lx_cleanup_sink;\n    lx_cleanup_sink = &_h->cleanup;\n    lx_unwind_frame _uf;\n    _uf.prev = lx_unwind_top;\n    lx_unwind_top = &_uf;\n    if (lx_setjmp(_uf.jb) == 0) {{\n{work}        lx_unwind_top = _uf.prev;\n    }} else {{\n        lx_unwind_top = _uf.prev;\n        _h->has_panic = 1;\n        /* ② §5.4：载荷直接借用 `lx_panic_msg`（`lx_panic_raise` 已把它挂到 GC 根），\n           不做堆拷贝——否则句柄释放会把消息缓冲发掉，而等待方还要拿它渲染。 */\n        _h->panic_msg = lx_panic_msg;\n        lx_panicking = 0;\n    }}\n    /* 取消不算失败，只记到 TaskOutcome（§10.1） */\n    if (_h->cancelled) _h->cleanup.cancelled = 1;\n    lx_cleanup_sink = LX_RELOAD(_lx_sink);\n    lx_task_cur = _sc;\n    lx_task_group_cur = _sg;\n    lx_task_group_task_done(_h);\n    lx_task_finish(_h);\n"
                    )
                };
                self.push_lambda(
                    name.clone(),
                    format!("void {name}(void *arg, lx_rt_task *self)"),
                    body_src,
                );
                let retsz = if ret == CTy::Unit {
                    "0".to_string()
                } else {
                    format!("sizeof({retc})")
                };
                let tsm_set = if taskified {
                    format!("_h{id}->tsm_env = (void *)_st{id}.env; ")
                } else {
                    String::new()
                };
                let code = format!(
                    "__extension__ ({{ lx_closure _st{id} = {cc}; lx_task_handle *_h{id} = lx_task_spawn(&_st{id}, {retsz}, &{name}, {gname}); {tsm_set}_h{id}; }})"
                );
                (code, Some(CTy::TaskHandle(Box::new(ret))))
            }
            ExprKind::SpawnBlocking { body } => {
                // §17.5：spawn_blocking 提交阻塞池（与工作池分离）。任务体包装
                // 与 spawn 相同（TLS 上下文 + panic 捕获 + 完成通知）；组可以
                // 为 NULL（块外调用不计 drain），组内则计入 pending。
                let gname = self
                    .task_groups
                    .last()
                    .cloned()
                    .unwrap_or_else(|| "(lx_task_group *)0".into());
                // M9（§17.5）：任务体含真挂起 await 时同样任务化——阻塞池
                // worker 在挂起点让出线程，waker 唤醒后经 lx_task_resubmit
                // 回到阻塞池续跑，不落到工作池上（池隔离在恢复路径也成立）。
                let (cc, ret, taskified) = match &body.kind {
                    ExprKind::Closure {
                        ret: ann, body: cb, ..
                    } if self.spawn_body_suspends(cb) => {
                        let (lit, rty) = self.gen_spawn_taskified(cb, ann, e.span);
                        (lit, rty.unwrap_or(CTy::Unit), true)
                    }
                    _ => {
                        let (cc, ct) = self.expr(body);
                        let ret = match &ct {
                            Some(CTy::Closure { ret, .. }) => (**ret).clone(),
                            _ => CTy::Unit,
                        };
                        (cc, ret, false)
                    }
                };
                self.lambda_id += 1;
                let id = self.lambda_id;
                let name = format!("lx_task_body_{id}");
                let retc = ret.c();
                let work = if taskified {
                    /* 与 spawn 同一份 poll 循环：Pending 让出线程（登记持久根），
                    已唤醒则经 lx_task_resubmit 立即重入队（回到阻塞池） */
                    "        pthread_mutex_lock(&_h->mtx);\n        _h->queued = 0;\n        _h->suspended = 0;\n        lx_gc_root_remove(_h->tsm_env);\n        pthread_mutex_unlock(&_h->mtx);\n        int _pr;\n        for (;;) {\n            _pr = ((int (*)(void *, void *, void *))_h->task.fn)(_h->task.env, lx_task_ret(_h), (void *)_h);\n            if (_pr == 0) break;\n            pthread_mutex_lock(&_h->mtx);\n            if (_h->wake_pending) {\n                _h->wake_pending = 0;\n                _h->queued = 1;\n                lx_task_resubmit(_h);\n                pthread_mutex_unlock(&_h->mtx);\n                lx_unwind_top = _uf.prev;\n                lx_task_cur = _sc;\n                lx_task_group_cur = _sg;\n                return;\n            }\n            _h->suspended = 1;\n            lx_gc_root_add(_h->tsm_env);\n            pthread_mutex_unlock(&_h->mtx);\n            lx_unwind_top = _uf.prev;\n            lx_task_cur = _sc;\n            lx_task_group_cur = _sg;\n            return;\n        }\n".to_string()
                } else if ret == CTy::Unit {
                    "        ((void (*)(void *))_h->task.fn)(_h->task.env);\n".to_string()
                } else {
                    format!(
                        "        {retc} _r = (({retc} (*)(void *))_h->task.fn)(_h->task.env);\n        memcpy(lx_task_ret(_h), &_r, sizeof(_r));\n"
                    )
                };
                let body_src = format!(
                    "    lx_task_handle *_h = (lx_task_handle *)arg;\n    lx_task_handle *_sc = lx_task_cur;\n    lx_task_group *_sg = lx_task_group_cur;\n    lx_task_cur = _h;\n    lx_task_group_cur = _h->group;\n    /* §10.4：本任务就是保护边界，函数体的报告往这里汇 */\n    lx_cleanup_report *_lx_sink = lx_cleanup_sink;\n    lx_cleanup_sink = &_h->cleanup;\n    lx_unwind_frame _uf;\n    _uf.prev = lx_unwind_top;\n    lx_unwind_top = &_uf;\n    if (lx_setjmp(_uf.jb) == 0) {{\n{work}        lx_unwind_top = _uf.prev;\n    }} else {{\n        lx_unwind_top = _uf.prev;\n        _h->has_panic = 1;\n        /* ② §5.4：载荷直接借用 `lx_panic_msg`（`lx_panic_raise` 已把它挂到 GC 根），\n           不做堆拷贝——否则句柄释放会把消息缓冲发掉，而等待方还要拿它渲染。 */\n        _h->panic_msg = lx_panic_msg;\n        lx_panicking = 0;\n    }}\n    /* 取消不算失败，只记到 TaskOutcome（§10.1） */\n    if (_h->cancelled) _h->cleanup.cancelled = 1;\n    lx_cleanup_sink = LX_RELOAD(_lx_sink);\n    lx_task_cur = _sc;\n    lx_task_group_cur = _sg;\n    lx_task_group_task_done(_h);\n    lx_task_finish(_h);\n"
                );
                self.push_lambda(
                    name.clone(),
                    format!("void {name}(void *arg, lx_rt_task *self)"),
                    body_src,
                );
                let retsz = if ret == CTy::Unit {
                    "0".to_string()
                } else {
                    format!("sizeof({retc})")
                };
                let tsm_set = if taskified {
                    format!("_h{id}->tsm_env = (void *)_st{id}.env; ")
                } else {
                    String::new()
                };
                let code = format!(
                    "__extension__ ({{ lx_closure _st{id} = {cc}; lx_task_handle *_h{id} = lx_task_spawn_blocking(&_st{id}, {retsz}, &{name}, {gname}); {tsm_set}_h{id}; }})"
                );
                (code, Some(CTy::TaskHandle(Box::new(ret))))
            }
            ExprKind::TaskGroup { body } => {
                // §16.6：task_group 块。组是 malloc 的引用计数结构（堆分配，
                // 句柄逃逸出块时组仍存活）；块退出 drain——等待全部未完成
                // 子任务完成再取块值。`return`/`break` 提前离开的路径经 defer
                // 机制同样执行 drain（结构化并发）。
                let gname = format!("_tg{}", self.block_id);
                self.block_id += 1;
                let site = self.site_label(e.span.start, "", "", "task-group");
                self.defers.push(vec![DeferItem {
                    text: format!("lx_task_group_abort({gname});"),
                    site,
                    is_error: false,
                }]);
                self.task_groups.push(gname.clone());
                // 块值要接住：gen_block_value 在 want=Some 时把值写入
                // `m_blk{进入时的 block_id}` 变量，末尾再把这个变量交出去。
                // Unit 不算值（`void m_blk` 不是合法 C）
                let want = expected
                    .cloned()
                    .or_else(|| self.peek_block_tail(body))
                    .filter(|t| *t != CTy::Unit);
                // 块值先落到组外层的临时变量：gen_block_value 内部声明的
                // `m_blk{id}` 活在它自己的语句表达式里，组块外面取不到。
                let tvar = format!("m_tg{}v", self.block_id);
                let has_val = want.is_some();
                let (bx, bt) = self.gen_block_value(body, want.clone(), e.span);
                self.task_groups.pop();
                let scope = self.defers.pop().unwrap_or_default();
                let mut code = String::from("__extension__ ({\n");
                let _ = writeln!(code, "    lx_task_group *{gname} = lx_task_group_new();");
                let _ = writeln!(code, "    lx_task_group_enter({gname});");
                let vty = bt
                    .clone()
                    .or_else(|| want.clone())
                    .filter(|t| *t != CTy::Unit);
                match &vty {
                    Some(t) => {
                        let _ = writeln!(code, "    {} {tvar} = {bx};", t.c());
                    }
                    None => {
                        let _ = writeln!(code, "    {bx};");
                    }
                }
                // 正常路径：块值取完后 end（只 drain，不取消）。defer 栈已弹回，
                // 这里手动发射（defer 机制只负责 return/break/`?` 等提前离开的路径）
                let _ = scope; // 提前离开路径已由 defer 栈上的 abort 项负责
                let _ = writeln!(
                    code,
                    "    {}",
                    Self::guard_call("_lx_rep", site, &format!("lx_task_group_end({gname});"))
                );
                if has_val && vty.is_some() {
                    let _ = writeln!(code, "    {tvar};");
                }
                code.push_str("})");
                (code, vty)
            }
            ExprKind::Await { base } => {
                let (bc, bt) = self.expr(base);
                match bt {
                    Some(CTy::ThreadHandle(inner)) => {
                        let code = if *inner == CTy::Unit {
                            format!("((void)lx_thread_wait({bc}))")
                        } else {
                            let ic = inner.c();
                            format!(
                                "__extension__ ({{ void *_r{0} = lx_thread_wait({bc}); {ic} _v{0}; memcpy(&_v{0}, _r{0}, sizeof(_v{0})); _v{0}; }})",
                                self.block_id
                            )
                        };
                        if *inner != CTy::Unit {
                            self.block_id += 1;
                        }
                        (code, Some((*inner).clone()))
                    }
                    Some(CTy::TaskHandle(inner)) => {
                        let code = if *inner == CTy::Unit {
                            format!("((void)lx_task_wait({bc}))")
                        } else {
                            let ic = inner.c();
                            format!(
                                "__extension__ ({{ void *_r{0} = lx_task_wait({bc}); {ic} _v{0}; memcpy(&_v{0}, _r{0}, sizeof(_v{0})); _v{0}; }})",
                                self.block_id
                            )
                        };
                        if *inner != CTy::Unit {
                            self.block_id += 1;
                        }
                        (code, Some((*inner).clone()))
                    }
                    // §16.2：匿名 Future 的 await = 同步执行状态机到完成
                    //（决定 B 偏差）。结果槽内联在 lx_future 之后，trampoline
                    // 把结果写进 GC 内存，经 future 的根保持可达。
                    // M7：内层真挂起（poll 形态）不允许出现在表达式中间——
                    // 语句位置已由状态机切分（gen_sm_boundary）处理，能走到
                    // 这里的是传染漏判或 sema 漏拦，fail loud。
                    Some(CTy::Future(inner)) => {
                        if self.is_suspending_base(&base) {
                            self.err(
                                "LX0251",
                                "真挂起的 `.await` 出现在非语句位置（传染漏判或检查遗漏）：M7 只支持语句级挂起点",
                                e.span,
                            );
                            return ("0".into(), None);
                        }
                        let id = self.block_id;
                        self.block_id += 1;
                        let ret_ptr = format!("(void *)((char *)_fa{id} + sizeof(lx_future))");
                        let code = if *inner == CTy::Unit {
                            format!(
                                "__extension__ ({{ lx_future *_fa{id} = {bc}; _fa{id}->fn(_fa{id}->env, {ret_ptr}, (void *)0); (void)0; }})"
                            )
                        } else {
                            let retc = inner.c();
                            format!(
                                "__extension__ ({{ lx_future *_fa{id} = {bc}; {retc} _fr{id}; _fa{id}->fn(_fa{id}->env, {ret_ptr}, (void *)0); memcpy(&_fr{id}, (char *)_fa{id} + sizeof(lx_future), sizeof(_fr{id})); _fr{id}; }})"
                            )
                        };
                        (code, Some((*inner).clone()))
                    }
                    _ => {
                        self.err(
                            "LX0286",
                            "`await` 只能用于 spawn_thread / spawn 的句柄或 async fn 的 Future",
                            e.span,
                        );
                        ("0".into(), None)
                    }
                }
            }
            ExprKind::Loop(b) => self.gen_loop_value(b, expected.cloned(), e.span),
            ExprKind::If {
                cond,
                then_block,
                else_,
            } => self.gen_if_value(
                cond,
                then_block,
                else_.as_deref(),
                expected.cloned(),
                e.span,
            ),
            ExprKind::OrElse { operand, block } => {
                // `expr or { … }` 零新增 codegen：按操作数类型展开成 `match`
                // 再走既有路径（§6.2）。base 只能从实例化后的名义类型反推，
                // 类型靠 peek_ty（不产出代码）。
                let base = match self.peek_ty(operand) {
                    Some(CTy::Named(oname)) => match self.inst_base.get(&oname).cloned() {
                        Some(b) if b == "Result" => Some(OrBase::Result),
                        Some(b) if b == "Option" => Some(OrBase::Option),
                        _ => None,
                    },
                    _ => None,
                };
                let Some(base) = base else {
                    self.err(
                        "LX0308",
                        "`or` 的左侧必须是 Result 或 Option（代码生成拿不到类型实参）",
                        e.span,
                    );
                    return ("0".into(), Some(CTy::I32));
                };
                // 值类型直接取操作数成功分支的载荷：兜底块里可能只有
                // `return`/`break`（类型是 `!`），match 发射那一刻拿不到
                // 结果类型，而声明侧（`let` 推断）要的就是这里的 T。
                let vt = match self.peek_ty(operand) {
                    Some(CTy::Named(oname)) => self
                        .inst_args
                        .get(&oname)
                        .and_then(|a| a.first().cloned())
                        .unwrap_or(CTy::Unit),
                    _ => CTy::Unit,
                };
                let m = desugar_or((**operand).clone(), block.clone(), base, e.span);
                let (code, _) = self.expr(&m);
                return (code, Some(vt));
            }
            ExprKind::Catch {
                operand,
                bind,
                block,
            } => {
                return self.gen_catch_value(e, operand, bind.as_deref(), block, expected.cloned());
            }
            ExprKind::Call { callee, args } => self.call(callee, args, e.span, expected.cloned()),
            other => {
                let _ = other;
                self.err("LX0250", "代码生成暂不支持该表达式", e.span);
                ("0".to_string(), Some(CTy::I32))
            }
        }
    }

    fn emit_assoc(
        &mut self,
        prefix: &str,
        name: &str,
        args: &[Expr],
        span: Span,
    ) -> (String, Option<CTy>) {
        let Some(sig) = self
            .methods
            .get(&(prefix.to_string(), name.to_string()))
            .cloned()
        else {
            self.err("LX0251", "代码生成找不到关联函数", span);
            return ("0".into(), Some(CTy::I32));
        };
        if args.len() != sig.params.len() {
            self.err(
                "LX0251",
                format!("关联函数 `{prefix}::{name}` 参数个数不匹配"),
                span,
            );
        }
        let mut out = format!("{}_{name}(", sig.sym);
        for (i, a) in args.iter().enumerate() {
            let want = sig.params.get(i).cloned().unwrap_or(CTy::I32);
            let (x, at) = self.expr_expect(a, Some(want.clone()));
            if i > 0 {
                out.push_str(", ");
            }
            let x = self.closure_arg(a, x, &at, &want);
            out.push_str(&x);
        }
        out.push(')');
        (out, Some(sig.ret))
    }

    /// `Pair::new(...)`：从实参推断 impl 目标的类型实参，再实例化
    fn instantiate_generic_assoc(
        &mut self,
        ty: &str,
        name: &str,
        args: &[Expr],
        span: Span,
    ) -> Option<String> {
        let base = self.inst_base.get(ty).cloned().unwrap_or(ty.to_string());
        let Some((tgens, f)) = self
            .generic_methods
            .get(&(base.clone(), name.to_string()))
            .cloned()
        else {
            // 普通 impl 目标上的泛型关联函数（`Holder::wrap::<U>(..)`）
            let (self_cty, f) = self
                .generic_methods_plain
                .get(&(ty.to_string(), name.to_string()))?
                .clone();
            if f.params.iter().any(|p| p.self_kind.is_some()) {
                return None;
            }
            let self_ty = self_cty.c();
            let sym_base = if builtin_impl_key_cty(&self_cty).is_some() {
                format!("lx_impl_{ty}")
            } else {
                ty.to_string()
            };
            return self.instantiate_with_own(
                ty,
                &sym_base,
                &self_ty,
                &self_cty,
                &f,
                HashMap::new(),
                args,
                span,
            );
        };
        if f.params.iter().any(|p| p.self_kind.is_some()) {
            return None;
        }
        let decl: Vec<&Type> = f
            .params
            .iter()
            .filter(|p| p.self_kind.is_none())
            .filter_map(|p| p.ty.as_ref())
            .collect();
        let map: HashMap<String, CTy> = HashMap::new();
        let mut arg_tys: Vec<Option<CTy>> = args.iter().map(|a| self.peek_ty(a)).collect();
        // 闭包字面量：按声明形参（`fn(usize): T`）绑定参数类型，再窥探体类型得到 T
        for (i, a) in args.iter().enumerate() {
            if arg_tys[i].is_some() {
                continue;
            }
            let ExprKind::Closure { params, body, .. } = &a.kind else {
                continue;
            };
            let Some(Type::Fn { params: tys, .. }) = decl.get(i) else {
                continue;
            };
            let saved_subst = std::mem::replace(&mut self.subst, map.clone());
            let mut ptys = Vec::new();
            for t in tys {
                match self.cty_of(t) {
                    Some(c) => ptys.push(c),
                    None => {
                        ptys.clear();
                        break;
                    }
                }
            }
            self.subst = saved_subst;
            if ptys.len() != params.len() {
                continue;
            }
            let saved_env = self.env.clone();
            for (p, t) in params.iter().zip(ptys.iter()) {
                if let Some(n) = &p.name {
                    self.env.insert(n.clone(), t.clone());
                }
            }
            let rt = match body {
                ClosureBody::Expr(e) => self.peek_ty(e),
                ClosureBody::Block(b) => self.peek_block_tail(b),
            };
            self.env = saved_env;
            if let Some(rt) = rt {
                arg_tys[i] = Some(CTy::Closure {
                    params: ptys,
                    ret: Box::new(rt),
                });
            }
        }
        let mut map = map;
        for (t, at) in decl.iter().zip(arg_tys.iter()) {
            if let Some(at) = at {
                self.unify_type(t, at, &tgens, &mut map);
            }
        }
        let mut iargs = Vec::new();
        for g in &tgens {
            match map.get(g) {
                Some(t) => iargs.push(t.clone()),
                None => {
                    self.err(
                        "LX0250",
                        format!("无法从实参推断 `{ty}` 的泛型实参 `{g}`"),
                        span,
                    );
                    return None;
                }
            }
        }
        // 内建容器（`Vec`/`Map`/`Set`）的关联函数：前缀与接收者 C 类型同
        // `instantiate_container_method`，如 `Vec__i32__filled`
        if matches!(base.as_str(), "Vec" | "Map" | "Set") {
            let (prefix, self_cty) = match base.as_str() {
                "Vec" if iargs.len() == 1 => {
                    let e = iargs[0].clone();
                    self.ensure_vec(&e);
                    (format!("Vec__{}", self.mangle(&e)), CTy::Vec(Box::new(e)))
                }
                "Set" if iargs.len() == 1 => {
                    let k = iargs[0].clone();
                    self.ensure_map(&k, &CTy::Bool);
                    (
                        format!("Set__{}", self.mangle(&k)),
                        CTy::Map(Box::new(k), Box::new(CTy::Bool)),
                    )
                }
                "Map" if iargs.len() == 2 => {
                    let k = iargs[0].clone();
                    let v = iargs[1].clone();
                    self.ensure_map(&k, &v);
                    (
                        format!("Map__{}__{}", self.mangle(&k), self.mangle(&v)),
                        CTy::Map(Box::new(k), Box::new(v)),
                    )
                }
                _ => return None,
            };
            let self_ty = self_cty.c();
            return self
                .instantiate_with_own(&prefix, &prefix, &self_ty, &self_cty, &f, map, args, span);
        }
        let concrete = if self.generic_structs.contains_key(&base) {
            self.instantiate_struct(&base, &iargs)?
        } else if self.generic_enums.contains_key(&base) {
            self.instantiate_enum(&base, &iargs)?
        } else {
            return None;
        };
        // 目标实参已在 map 里，方法自己的泛型一并从实参推断，拼在具体类型名后面
        self.instantiate_with_own(
            &concrete,
            &concrete,
            &concrete,
            &CTy::Named(concrete.clone()),
            &f,
            map,
            args,
            span,
        )
    }

    fn call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        span: Span,
        expected: Option<CTy>,
    ) -> (String, Option<CTy>) {
        // 内建 `Vec::new()`
        if let ExprKind::Path(p) = &callee.kind {
            if p.len() == 2 && p[0] == "Vec" && p[1] == "new" {
                if !args.is_empty() {
                    self.err("LX0251", "`Vec::new` 不接受参数", span);
                }
                if let Some(CTy::Vec(elem)) = expected {
                    let elem = *elem;
                    let name = self.ensure_vec(&elem);
                    return (format!("{name}_new()"), Some(CTy::Vec(Box::new(elem))));
                }
                self.err(
                    "LX0252",
                    "无法推断 `Vec::new()` 的元素类型，请标注变量类型",
                    span,
                );
                return ("0".into(), Some(CTy::I32));
            }
            if p.len() == 2 && (p[0] == "Map" || p[0] == "Set") && p[1] == "new" {
                if !args.is_empty() {
                    self.err("LX0251", format!("`{}::new` 不接受参数", p[0]), span);
                }
                if let Some(CTy::Map(k, v)) = expected {
                    let (k, v) = (*k, *v);
                    let name = self.ensure_map(&k, &v);
                    return (
                        format!("{name}_new()"),
                        Some(CTy::Map(Box::new(k), Box::new(v))),
                    );
                }
                self.err(
                    "LX0252",
                    format!("无法推断 `{}::new()` 的类型，请标注变量类型", p[0]),
                    span,
                );
                return ("0".into(), Some(CTy::I32));
            }
            // 内建 `str::from_chars(cs)`：码点序列编码回 UTF-8 串
            if p.len() == 2 && p[0] == "str" && p[1] == "from_chars" {
                if args.len() != 1 {
                    self.err("LX0251", "`str::from_chars` 需要 1 个参数", span);
                    return ("((lx_str){ \"\", 0 })".into(), Some(CTy::Str));
                }
                // 落临时变量：`x` 可能是函数调用，直接写两遍 `.data`/`.len` 会跑两次
                let (x, xt) = self.expr(&args[0]);
                let Some(vty) = xt.filter(|t| matches!(t, CTy::Vec(_))) else {
                    self.err("LX0211", "`str::from_chars` 需要一个 `Vec<char>`", span);
                    return ("((lx_str){ \"\", 0 })".into(), Some(CTy::Str));
                };
                let id = self.block_id;
                self.block_id += 1;
                let tmp = format!("_vc{id}");
                return (
                    format!(
                        "__extension__ ({{ {} {tmp} = {x}; lx_str_from_cps({tmp}.data, {tmp}.len); }})",
                        vty.c()
                    ),
                    Some(CTy::Str),
                );
            }
        }
        if let ExprKind::Path(p) = &callee.kind {
            if p.len() == 1 {
                if let Some(CTy::Closure { params, ret }) = self.env.get(&p[0]).cloned() {
                    let var = self
                        .var_expr
                        .get(&p[0])
                        .cloned()
                        .or_else(|| self.cap_map.get(&p[0]).map(|(x, _)| x.clone()))
                        .unwrap_or_else(|| format!("v_{}", p[0]));
                    let var = if var.starts_with("v_")
                        && var[2..]
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_')
                    {
                        var
                    } else {
                        format!("({var})")
                    };
                    let mut cast_params = vec!["void*".to_string()];
                    for t in &params {
                        cast_params.push(t.c());
                    }
                    // 外层括号：结果可能直接进 `if (…)` / `while (…)`
                    let mut out = format!(
                        "((({} (*)({})){var}.fn)({var}.env",
                        ret.c(),
                        cast_params.join(", "),
                    );
                    for (i, a) in args.iter().enumerate() {
                        let (x, at) = self.expr(a);
                        let want = params.get(i).cloned().unwrap_or(CTy::I32);
                        out.push_str(", ");
                        out.push_str(&coerce(&at, &want, x));
                    }
                    out.push_str("))");
                    return (out, Some(*ret));
                }
            }
        }
        // Type::func(args)：没有 self 的关联函数
        if let ExprKind::Path(p) = &callee.kind {
            if p.len() == 2 {
                if let Some(sig) = self.methods.get(&(p[0].clone(), p[1].clone())).cloned() {
                    if matches!(sig.self_kind, SelfKind::Static) {
                        return self.emit_assoc(&p[0], &p[1], args, span);
                    }
                }
                if let Some(prefix) = self.instantiate_generic_assoc(&p[0], &p[1], args, span) {
                    return self.emit_assoc(&prefix, &p[1], args, span);
                }
            }
        }
        if let ExprKind::Path(p) = &callee.kind {
            // 泛型 enum 变体构造：从载荷推断实参，先实例化再生成
            if let Some(g) = self.generic_enums.get(&p[0]).cloned() {
                if let Some(v) = g.variants.iter().find(|v| v.name == p[1]).cloned() {
                    let VariantFields::Tuple(ts) = &v.fields else {
                        self.err(
                            "LX0250",
                            format!("泛型 enum 的结构体变体 `{}` 暂不支持代码生成", v.name),
                            span,
                        );
                        return ("0".into(), Some(CTy::I32));
                    };
                    let gens: Vec<String> = g.generics.iter().map(|gp| gp.name.clone()).collect();
                    let arg_tys: Vec<Option<CTy>> = args.iter().map(|a| self.peek_ty(a)).collect();
                    let mut map = HashMap::new();
                    // 例如 `Result::Err("bad")` 的 `T` 只能由外层期望类型提供。
                    if let Some(CTy::Named(en)) = expected {
                        if self.inst_base.get(&en).map(|b| b == &p[0]).unwrap_or(false) {
                            if let Some(ats) = self.inst_args.get(&en).cloned() {
                                for (g, at) in gens.iter().zip(ats) {
                                    map.entry(g.clone()).or_insert(at);
                                }
                            }
                        }
                    }
                    for (t, at) in ts.iter().zip(arg_tys.iter()) {
                        if let Some(at) = at {
                            self.unify_type(t, at, &gens, &mut map);
                        }
                    }
                    let mut ats = Vec::new();
                    let mut missing = false;
                    for gn in &gens {
                        match map.get(gn) {
                            Some(t) => ats.push(t.clone()),
                            None => {
                                self.err(
                                    "LX0252",
                                    format!("无法从变体载荷推断 `{}` 的泛型实参 `{gn}`", p[0]),
                                    span,
                                );
                                missing = true;
                                ats.push(CTy::I32);
                            }
                        }
                    }
                    if missing {
                        return ("0".into(), Some(CTy::I32));
                    }
                    let Some(cname) = self.instantiate_enum(&p[0], &ats) else {
                        return ("0".into(), Some(CTy::I32));
                    };
                    let def = self.enums[&cname].clone();
                    let Some(idx) = def.variants.iter().position(|d| d.name == v.name) else {
                        self.err("LX0251", "代码生成找不到该变体", span);
                        return ("0".into(), Some(CTy::Named(cname)));
                    };
                    let vdef = def.variants[idx].clone();
                    if vdef.tuple.len() != args.len() {
                        self.err(
                            "LX0251",
                            format!(
                                "变体 `{}` 需要 {} 个字段，实际 {}",
                                vdef.name,
                                vdef.tuple.len(),
                                args.len()
                            ),
                            span,
                        );
                        return ("0".into(), Some(CTy::Named(cname)));
                    }
                    let mut inits = Vec::new();
                    for (i, a) in args.iter().enumerate() {
                        // 载荷字段类型作为期望类型，嵌套的无载荷变体（`Some(None)`）才能定位实参
                        let fty = vdef.tuple[i].clone();
                        let (x, at) = self.expr_expect(a, Some(fty.clone()));
                        inits.push((format!("f{i}"), fty.clone(), coerce(&at, &fty, x)));
                    }
                    let ctor = self.enum_ctor(&cname, idx, &vdef.name, &inits);
                    return (ctor, Some(CTy::Named(cname)));
                }
            }
            if let Some((ename, idx, vdef)) = self.variant_def(p) {
                let fields: Vec<(String, CTy)> = if !vdef.named.is_empty() {
                    vdef.named.clone()
                } else {
                    vdef.tuple
                        .iter()
                        .enumerate()
                        .map(|(i, t)| (format!("f{i}"), t.clone()))
                        .collect()
                };
                if fields.len() != args.len() {
                    self.err(
                        "LX0251",
                        format!(
                            "变体 `{}` 需要 {} 个字段，实际 {}",
                            vdef.name,
                            fields.len(),
                            args.len()
                        ),
                        span,
                    );
                    return ("0".into(), Some(CTy::Named(ename)));
                }
                let mut inits = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let fty = fields[i].1.clone();
                    let (x, at) = self.expr_expect(a, Some(fty.clone()));
                    inits.push((fields[i].0.clone(), fty.clone(), coerce(&at, &fty, x)));
                }
                let ctor = self.enum_ctor(&ename, idx, &vdef.name, &inits);
                return (ctor, Some(CTy::Named(ename)));
            }
        }
        if let ExprKind::Field { base, name } = &callee.kind {
            let (b, bt) = self.expr(base);
            let by_ref = matches!(&bt, Some(CTy::Ref(..)));
            let recv = bt.unwrap_or(CTy::I32).deref();
            // 内建类型上的用户 impl（`impl str { fn chars(&self) … }`）优先于内建方法，
            // 顺序与 sema 一致；self 按值传（str 是 16 字节可复制视图，C 里不能对右值取址）。
            if let Some(k) = builtin_impl_key_cty(&recv) {
                // 内建目标上的泛型方法（`impl str { fn tag<U>(&self, x: U) }`）声明阶段只登记、
                // 不落签名，这里按实参单态化一份再走同一套发射
                let prefix = if self.methods.contains_key(&(k.to_string(), name.clone())) {
                    k.to_string()
                } else {
                    self.instantiate_generic_method(k, name, args, span)
                        .unwrap_or_else(|| k.to_string())
                };
                // 找不到就落到下面的内建方法表（`str.len()` 这些）
                if let Some(sig) = self.methods.get(&(prefix, name.clone())).cloned() {
                    let arg = if by_ref { format!("*{b}") } else { b.clone() };
                    let mut out = format!("{}_{}({}", sig.sym, name, arg);
                    for (i, a) in args.iter().enumerate() {
                        let want = sig.params.get(i).cloned().unwrap_or(CTy::I32);
                        let (x, at) = self.expr_expect(a, Some(want.clone()));
                        out.push_str(", ");
                        out.push_str(&coerce(&at, &want, x));
                    }
                    out.push(')');
                    return (out, Some(sig.ret));
                }
            }
            // `char` 的 Unicode 判定与简单大小写映射：查压缩区间表（见 unicode_case_tbl.c.in）。
            // 判定用「有反方向映射」近似 Rust 的字母大小写属性，与 `to_uppercase`/`to_lowercase` 自洽。
            if recv == CTy::Char {
                let arg = if by_ref { format!("*{b}") } else { b.clone() };
                let one =
                    |body: &str| format!("(__extension__ ({{ uint32_t _cc = {arg}; {body}; }}))");
                match name.as_str() {
                    "to_uppercase" => return (format!("lx_char_upper({arg})"), Some(CTy::Char)),
                    "to_lowercase" => return (format!("lx_char_lower({arg})"), Some(CTy::Char)),
                    "is_uppercase" => {
                        return (one("lx_char_lower(_cc) != _cc"), Some(CTy::Bool));
                    }
                    "is_lowercase" => {
                        return (one("lx_char_upper(_cc) != _cc"), Some(CTy::Bool));
                    }
                    "is_whitespace" => return (format!("lx_ws_cp({arg})"), Some(CTy::Bool)),
                    _ => {}
                }
            }
            // Map/Set 键设计 v1 §4.2：标量的内建 `hash` 方法。
            // 与运行时的 `lx_hash_<K>` 用同一套混合，保证「同一份值算出的哈希一致」。
            if matches!(
                &recv,
                CTy::I8
                    | CTy::I16
                    | CTy::I32
                    | CTy::U32
                    | CTy::I64
                    | CTy::Isize
                    | CTy::Usize
                    | CTy::U64
                    | CTy::U8
                    | CTy::U16
                    | CTy::F64
                    | CTy::Bool
                    | CTy::Char
            ) {
                if name == "hash" {
                    let arg = if by_ref { format!("*{b}") } else { b.clone() };
                    if args.len() != 1 {
                        self.err("LX0251", "`hash` 需要 1 个 seed 参数", span);
                        return (arg, Some(CTy::U64));
                    }
                    let (s, st) = self.expr_expect(&args[0], Some(CTy::U64));
                    let s = coerce(&st, &CTy::U64, s);
                    let bits = if matches!(&recv, CTy::F64) {
                        format!("lx_f64_bits({arg})")
                    } else {
                        format!("(uint64_t)({arg})")
                    };
                    return (format!("lx_mix64({s} ^ {bits})"), Some(CTy::U64));
                }
            }
            if recv == CTy::Str {
                let arg = if by_ref { format!("*{b}") } else { b.clone() };
                match name.as_str() {
                    "len" => return (format!("lx_str_len({arg})"), Some(CTy::I64)),
                    "is_empty" => {
                        return (format!("(lx_str_len({arg}) == 0)"), Some(CTy::Bool));
                    }
                    // Map/Set 键设计 v1 §4.2：字符串的内建 `hash` 方法（种子化 FNV-1a）。
                    "hash" => {
                        if args.len() != 1 {
                            self.err("LX0251", "`hash` 需要 1 个 seed 参数", span);
                            return (arg, Some(CTy::U64));
                        }
                        let (s, st) = self.expr_expect(&args[0], Some(CTy::U64));
                        let s = coerce(&st, &CTy::U64, s);
                        return (format!("lx_str_hash_seeded({arg}, {s})"), Some(CTy::U64));
                    }
                    "trim" => return (format!("lx_str_trim({arg})"), Some(CTy::Str)),
                    "trim_start" => return (format!("lx_str_trim_start({arg})"), Some(CTy::Str)),
                    "trim_end" => return (format!("lx_str_trim_end({arg})"), Some(CTy::Str)),
                    "to_upper" => return (format!("lx_str_to_upper({arg})"), Some(CTy::Str)),
                    "to_lower" => return (format!("lx_str_to_lower({arg})"), Some(CTy::Str)),
                    "starts_with" | "ends_with" | "contains" | "index_of" | "count" => {
                        if args.len() != 1 {
                            self.err("LX0251", format!("`{name}` 需要 1 个参数"), span);
                            return (format!("lx_str_len({arg})"), Some(CTy::I64));
                        }
                        let (sub, st) = self.expr_expect(&args[0], Some(CTy::Str));
                        let sub = coerce(&st, &CTy::Str, sub);
                        let out = match name.as_str() {
                            "starts_with" => {
                                (format!("lx_str_starts_with({arg}, {sub})"), Some(CTy::Bool))
                            }
                            "ends_with" => {
                                (format!("lx_str_ends_with({arg}, {sub})"), Some(CTy::Bool))
                            }
                            "contains" => {
                                (format!("lx_str_contains({arg}, {sub})"), Some(CTy::Bool))
                            }
                            "index_of" => {
                                (format!("lx_str_index_of({arg}, {sub})"), Some(CTy::I64))
                            }
                            _ => (format!("lx_str_count({arg}, {sub})"), Some(CTy::I64)),
                        };
                        return out;
                    }
                    "replace" => {
                        if args.len() != 2 {
                            self.err("LX0251", "`replace` 需要 2 个参数", span);
                            return (arg, Some(CTy::Str));
                        }
                        let (f, ft) = self.expr_expect(&args[0], Some(CTy::Str));
                        let f = coerce(&ft, &CTy::Str, f);
                        let (t2, tt) = self.expr_expect(&args[1], Some(CTy::Str));
                        let t2 = coerce(&tt, &CTy::Str, t2);
                        return (format!("lx_str_replace({arg}, {f}, {t2})"), Some(CTy::Str));
                    }
                    "repeat" => {
                        if args.len() != 1 {
                            self.err("LX0251", "`repeat` 需要 1 个参数", span);
                            return (arg, Some(CTy::Str));
                        }
                        let (n, nt) = self.expr_expect(&args[0], Some(CTy::I64));
                        let n = coerce(&nt, &CTy::I64, n);
                        return (format!("lx_str_repeat({arg}, {n})"), Some(CTy::Str));
                    }
                    // S2：解析成 Option。失败（空串/多余字符/溢出）落 None。
                    "to_i32" | "to_i64" | "to_f64" => {
                        let (ity, parse) = match name.as_str() {
                            "to_i32" => (CTy::I32, "lx_str_parse_i32"),
                            "to_i64" => (CTy::I64, "lx_str_parse_i64"),
                            _ => (CTy::F64, "lx_str_parse_f64"),
                        };
                        let Some(cname) = self.instantiate_enum("Option", &[ity.clone()]) else {
                            self.err("LX0250", format!("`{name}` 生成 Option 失败"), span);
                            return (arg, Some(CTy::Str));
                        };
                        let ct = ity.c();
                        return (
                            format!(
                                "__extension__ ({{ lx_str _s = {arg}; {ct} _v = 0; {cname} _o; \
                                 if ({parse}(_s, &_v)) {{ _o.tag = 0; _o.u.Some.f0 = _v; }} \
                                 else {{ _o.tag = 1; }} _o; }})"
                            ),
                            Some(CTy::Named(cname)),
                        );
                    }
                    // S2：UTF-8 解码成码点，`char` 只有 1 字节所以落成 `Vec<u32>`
                    "chars" => {
                        let vname = self.ensure_vec(&CTy::U32);
                        return (
                            format!(
                                "__extension__ ({{ {vname} _v = {vname}_new(); lx_str _s = {arg}; \
                                 int64_t _i = 0; while (_i < _s.len) {{ int64_t _n = 0; \
                                 int64_t _cp = lx_utf8_decode(_s, _i, &_n); \
                                 {vname}_push(&_v, (uint32_t)_cp); _i += _n; }} _v; }})"
                            ),
                            Some(CTy::Vec(Box::new(CTy::U32))),
                        );
                    }
                    // S2：按行切分。行尾 `\r` 去掉；末尾换行不额外产出空行
                    "lines" => {
                        let vname = self.ensure_vec(&CTy::Str);
                        return (
                            format!(
                                "__extension__ ({{ {vname} _v = {vname}_new(); lx_str _s = {arg}; \
                                 int64_t _i = 0; int64_t _st = 0; \
                                 while (_i <= _s.len) {{ \
                                 if (_i == _s.len || _s.data[_i] == '\\n') {{ \
                                 int64_t _en = _i; \
                                 if (_en > _st && _s.data[_en - 1] == '\\r') _en -= 1; \
                                 if (_i < _s.len || _en > _st) {{ \
                                 {vname}_push(&_v, (lx_str){{ _s.data + _st, _en - _st }}); }} \
                                 _st = _i + 1; }} _i += 1; }} _v; }})"
                            ),
                            Some(CTy::Vec(Box::new(CTy::Str))),
                        );
                    }
                    // S2：按子串切分。空分隔符整串原样返回，避免死循环
                    "split" => {
                        if args.len() != 1 {
                            self.err("LX0251", "`split` 需要 1 个分隔符参数", span);
                            return (arg, Some(CTy::Str));
                        }
                        let (sep, st) = self.expr_expect(&args[0], Some(CTy::Str));
                        let sep = coerce(&st, &CTy::Str, sep);
                        let vname = self.ensure_vec(&CTy::Str);
                        return (
                            format!(
                                "__extension__ ({{ {vname} _v = {vname}_new(); lx_str _s = {arg}; \
                                 lx_str _sep = {sep}; if (_sep.len == 0) {{ \
                                 {vname}_push(&_v, _s); }} else {{ int64_t _i = 0; \
                                 while (_i <= _s.len) {{ lx_str _r = (lx_str){{ _s.data + _i, _s.len - _i }}; \
                                 int64_t _j = lx_str_index_of(_r, _sep); \
                                 if (_j < 0) {{ {vname}_push(&_v, _r); break; }} \
                                 {vname}_push(&_v, (lx_str){{ _s.data + _i, _j }}); \
                                 _i += _j + _sep.len; }} }} _v; }})"
                            ),
                            Some(CTy::Vec(Box::new(CTy::Str))),
                        );
                    }
                    _ => {}
                }
            }
            // 标准库（S1）：标量数值方法。接收者先绑到临时，副作用表达式只求值一次。
            if matches!(
                &recv,
                CTy::I8
                    | CTy::I16
                    | CTy::I32
                    | CTy::U32
                    | CTy::I64
                    | CTy::Isize
                    | CTy::Usize
                    | CTy::U64
                    | CTy::U8
                    | CTy::U16
                    | CTy::F64
            ) {
                let arg = if by_ref { format!("*{b}") } else { b.clone() };
                let ct = recv.c();
                let is_float = matches!(&recv, CTy::F64);
                // 窄整数的结果在 C 里会被提升成 int，出本类型值域时要先回绕
                let narrow = recv.is_narrow_int();
                match name.as_str() {
                    // 浮点一元 libm 方法；接收者绑到临时，副作用表达式只求值一次。
                    "sqrt" | "floor" | "ceil" if is_float => {
                        if !args.is_empty() {
                            self.err("LX0251", format!("`{name}` 不接受参数"), span);
                            return (arg, Some(recv));
                        }
                        let cfun: &str = match name.as_str() {
                            "sqrt" => "sqrt",
                            "floor" => "floor",
                            _ => "ceil",
                        };
                        return (
                            format!("__extension__ ({{ {ct} _v = {arg}; {cfun}(_v); }})"),
                            Some(recv),
                        );
                    }
                    "abs" => {
                        let zero = if is_float { "0.0" } else { "0" };
                        let body = format!("(_v < {zero}) ? -_v : _v");
                        // `(-128i8).abs()` 在 C 里算出 128（int 域），回绕回 i8 才是 -128
                        let body = if narrow {
                            narrow_wrap(&recv, &body)
                        } else {
                            body
                        };
                        return (
                            format!("__extension__ ({{ {ct} _v = {arg}; {body}; }})"),
                            Some(recv),
                        );
                    }
                    "min" | "max" => {
                        if args.len() != 1 {
                            self.err("LX0251", format!("`{name}` 需要 1 个参数"), span);
                            return (arg, Some(recv));
                        }
                        let (o, ot) = self.expr_expect(&args[0], Some(recv.clone()));
                        let o = coerce(&ot, &recv, o);
                        let op = if name == "min" { "<" } else { ">" };
                        return (
                            format!(
                                "__extension__ ({{ {ct} _a = {arg}; {ct} _b = {o}; \
                                 (_a {op} _b) ? _a : _b; }})"
                            ),
                            Some(recv),
                        );
                    }
                    "clamp" => {
                        if args.len() != 2 {
                            self.err("LX0251", "`clamp` 需要 2 个参数", span);
                            return (arg, Some(recv));
                        }
                        let (lo, lt) = self.expr_expect(&args[0], Some(recv.clone()));
                        let lo = coerce(&lt, &recv, lo);
                        let (hi, ht) = self.expr_expect(&args[1], Some(recv.clone()));
                        let hi = coerce(&ht, &recv, hi);
                        return (
                            format!(
                                "__extension__ ({{ {ct} _v = {arg}; {ct} _lo = {lo}; {ct} _hi = {hi}; \
                                 (_v < _lo) ? _lo : ((_v > _hi) ? _hi : _v); }})"
                            ),
                            Some(recv),
                        );
                    }
                    "pow" if !is_float => {
                        if args.len() != 1 {
                            self.err("LX0251", "`pow` 需要 1 个指数参数", span);
                            return (arg, Some(recv));
                        }
                        let (e, et) = self.expr_expect(&args[0], Some(CTy::U32));
                        let e = coerce(&et, &CTy::U32, e);
                        let res = if narrow {
                            narrow_wrap(&recv, "_r")
                        } else if matches!(recv, CTy::U64) {
                            "(uint64_t)_r".into()
                        } else {
                            format!("({ct})_r")
                        };
                        // u64 的乘方全程在 uint64_t 里做：有符号中间量遇到大底数会 UB
                        let work = if matches!(recv, CTy::U64) {
                            "uint64_t"
                        } else {
                            "int64_t"
                        };
                        return (
                            format!(
                                "__extension__ ({{ {work} _b = ({work})({arg}); \
                                 int64_t _e = (int64_t)({e}); {work} _r = 1; \
                                 while (_e > 0) {{ if ((_e & 1) != 0) _r *= _b; _b *= _b; _e >>= 1; }} \
                                 {res}; }})"
                            ),
                            Some(recv),
                        );
                    }
                    // 浮点幂：pow 指数 u32（转 double），powf 指数 f64，都走 libm 的 pow(double,double)。
                    "pow" | "powf" if is_float => {
                        if args.len() != 1 {
                            self.err("LX0251", format!("`{name}` 需要 1 个指数参数"), span);
                            return (arg, Some(recv));
                        }
                        let want = if name == "pow" { CTy::U32 } else { CTy::F64 };
                        let (e, et) = self.expr_expect(&args[0], Some(want.clone()));
                        let e = coerce(&et, &want, e);
                        let exp = if name == "pow" {
                            format!("(double)({e})")
                        } else {
                            e
                        };
                        return (
                            format!("__extension__ ({{ {ct} _v = {arg}; pow(_v, {exp}); }})"),
                            Some(recv),
                        );
                    }
                    _ => {}
                }
            }
            if let CTy::Array(elem, n) = &recv {
                let arr = if by_ref { format!("(*{b})") } else { b.clone() };
                let count = match n {
                    Some(n) => format!("INT64_C({n})"),
                    None => format!("((int64_t)(sizeof({arr}) / sizeof({})))", elem.c()),
                };
                match name.as_str() {
                    "len" => return (count, Some(CTy::I64)),
                    "is_empty" => return (format!("({count} == INT64_C(0))"), Some(CTy::Bool)),
                    _ => {}
                }
            }
            if let CTy::Slice(elem) = &recv {
                let elem = (**elem).clone();
                let sname = self.ensure_slice(&elem);
                match name.as_str() {
                    "len" => return (format!("{sname}_len(&{b})"), Some(CTy::I64)),
                    "is_empty" => {
                        return (format!("({sname}_len(&{b}) == 0)"), Some(CTy::Bool));
                    }
                    "fill" => {
                        let Some(a) = args.first() else {
                            self.err("LX0251", "`fill` 需要 1 个参数", span);
                            return ("0".into(), Some(CTy::Unit));
                        };
                        let (x, xt) = self.expr_expect(a, Some(elem.clone()));
                        let x = coerce(&xt, &elem, x);
                        return (format!("{sname}_fill({b}, {x})"), Some(CTy::Unit));
                    }
                    "swap" => {
                        if args.len() != 2 {
                            self.err("LX0251", "`swap` 需要 2 个参数", span);
                            return ("0".into(), Some(CTy::Unit));
                        }
                        let (i, it) = self.expr_expect(&args[0], Some(CTy::I64));
                        let (j, jt) = self.expr_expect(&args[1], Some(CTy::I64));
                        let i = coerce(&it, &CTy::I64, i);
                        let j = coerce(&jt, &CTy::I64, j);
                        return (format!("{sname}_swap({b}, {i}, {j})"), Some(CTy::Unit));
                    }
                    // ---- B9.2c：切片组合子，与 Vec 共用展开（句柄同为 {data,len}）----
                    "for_each" | "any" | "all" | "filter" | "map" | "take" | "skip"
                    | "enumerate" | "zip" | "reduce" | "fold" | "iter" | "iter_mut" => {
                        if let Some(r) = self.seq_combinator(name, args, &elem, &sname, &b, span) {
                            return r;
                        }
                    }
                    _ => {}
                }
            }
            if let CTy::Named(tyname) = &recv {
                if let Some(elem) = self.inst_args.get(tyname).and_then(|a| a.first()).cloned() {
                    if self
                        .inst_base
                        .get(tyname)
                        .map(|b| b == "Option")
                        .unwrap_or(false)
                        || tyname.starts_with("Option__")
                    {
                        // 接收者可能是 `&Option<T>`：内建方法都按值读负载，
                        // 先解一层，免得生成 `(v_r).tag` 这种对指针取字段的非法 C。
                        let b = if by_ref { format!("(*{b})") } else { b.clone() };
                        let opt = tyname.clone();
                        let def = self.enums.get(&opt).cloned();
                        let some = def
                            .as_ref()
                            .and_then(|d| d.variants.iter().position(|v| v.name == "Some"))
                            .unwrap_or(0);
                        let none = def
                            .as_ref()
                            .and_then(|d| d.variants.iter().position(|v| v.name == "None"))
                            .unwrap_or(1);
                        // 这些方法要把载荷落进临时变量/别的变体；定长数组不能整体赋值，
                        // 与其生成非法 C，不如明确拒绝（构造与 `match` 解构已支持）。
                        if matches!(elem, CTy::Array(..))
                            && matches!(
                                name.as_str(),
                                "unwrap_or" | "unwrap_or_else" | "expect" | "ok_or" | "ok_or_else"
                            )
                        {
                            self.err(
                                "LX0251",
                                format!("定长数组作为 `Option` 载荷暂不支持 `{name}`"),
                                span,
                            );
                            return ("0".into(), Some(CTy::I32));
                        }
                        match name.as_str() {
                            "is_some" => {
                                return (format!("(({b}).tag == {some})"), Some(CTy::Bool));
                            }
                            "is_none" => {
                                return (format!("(({b}).tag == {none})"), Some(CTy::Bool));
                            }
                            "ok_or" => {
                                let Some(a) = args.first() else {
                                    self.err("LX0251", "`ok_or` 需要 1 个参数", span);
                                    return ("0".into(), Some(CTy::I32));
                                };
                                let (x, xt) = self.expr(a);
                                let err_ty = xt.unwrap_or(CTy::I32);
                                let Some(res) = self
                                    .instantiate_enum("Result", &[elem.clone(), err_ty.clone()])
                                else {
                                    return ("0".into(), Some(CTy::I32));
                                };
                                let def = self.enums.get(&res).cloned();
                                let rok = def
                                    .as_ref()
                                    .and_then(|d| d.variants.iter().position(|v| v.name == "Ok"))
                                    .unwrap_or(0);
                                let rerr = def
                                    .as_ref()
                                    .and_then(|d| d.variants.iter().position(|v| v.name == "Err"))
                                    .unwrap_or(1);
                                let id = self.block_id;
                                self.block_id += 1;
                                let tmp = format!("_opt{id}");
                                let rv = format!("_res{id}");
                                let ev = format!("_e{id}");
                                return (
                                    format!(
                                        "__extension__ ({{ {opt} {tmp} = {b}; {} {ev} = {x}; {res} {rv}; if ({tmp}.tag == {some}) {{ {rv}.tag = {rok}; {rv}.u.Ok.f0 = {tmp}.u.Some.f0; }} else {{ {rv}.tag = {rerr}; {rv}.u.Err.f0 = {ev}; }} {rv}; }})",
                                        err_ty.c()
                                    ),
                                    Some(CTy::Named(res)),
                                );
                            }
                            "ok_or_else" => {
                                let Some(a) = args.first() else {
                                    self.err("LX0251", "`ok_or_else` 需要 1 个参数", span);
                                    return ("0".into(), Some(CTy::I32));
                                };
                                let (f, ft) = self.expr(a);
                                let err_ty = match &ft {
                                    Some(CTy::Closure { ret, .. }) => (**ret).clone(),
                                    _ => CTy::I32,
                                };
                                let f = match &a.kind {
                                    ExprKind::Path(p)
                                        if p.len() == 1
                                            && !self.env.contains_key(&p[0])
                                            && !self.cap_map.contains_key(&p[0])
                                            && self.fns.contains_key(&p[0]) =>
                                    {
                                        self.fn_closure_thunk(&p[0]).unwrap_or(f)
                                    }
                                    _ => f,
                                };
                                let Some(res) = self
                                    .instantiate_enum("Result", &[elem.clone(), err_ty.clone()])
                                else {
                                    return ("0".into(), Some(CTy::I32));
                                };
                                let def = self.enums.get(&res).cloned();
                                let rok = def
                                    .as_ref()
                                    .and_then(|d| d.variants.iter().position(|v| v.name == "Ok"))
                                    .unwrap_or(0);
                                let rerr = def
                                    .as_ref()
                                    .and_then(|d| d.variants.iter().position(|v| v.name == "Err"))
                                    .unwrap_or(1);
                                let id = self.block_id;
                                self.block_id += 1;
                                let tmp = format!("_opt{id}");
                                let rv = format!("_res{id}");
                                let fc = format!("_f{id}");
                                return (
                                    format!(
                                        "__extension__ ({{ {opt} {tmp} = {b}; {res} {rv}; if ({tmp}.tag == {some}) {{ {rv}.tag = {rok}; {rv}.u.Ok.f0 = {tmp}.u.Some.f0; }} else {{ lx_closure {fc} = {f}; {rv}.tag = {rerr}; {rv}.u.Err.f0 = (({} (*)(void*)){fc}.fn)({fc}.env); }} {rv}; }})",
                                        err_ty.c()
                                    ),
                                    Some(CTy::Named(res)),
                                );
                            }
                            "unwrap_or" => {
                                let Some(a) = args.first() else {
                                    self.err("LX0251", "`unwrap_or` 需要 1 个参数", span);
                                    return ("0".into(), Some(elem));
                                };
                                let id = self.block_id;
                                self.block_id += 1;
                                let (x, xt) = self.expr_expect(a, Some(elem.clone()));
                                let x = coerce(&xt, &elem, x);
                                let tmp = format!("_opt{id}");
                                let r = format!("_r{id}");
                                return (
                                    format!(
                                        "__extension__ ({{ {opt} {tmp} = {b}; {} {r} = {x}; if ({tmp}.tag == {some}) {r} = {tmp}.u.Some.f0; {r}; }})",
                                        elem.c()
                                    ),
                                    Some(elem),
                                );
                            }
                            "unwrap_or_else" => {
                                let Some(a) = args.first() else {
                                    self.err("LX0251", "`unwrap_or_else` 需要 1 个参数", span);
                                    return ("0".into(), Some(elem));
                                };
                                let id = self.block_id;
                                self.block_id += 1;
                                let want = CTy::Closure {
                                    params: Vec::new(),
                                    ret: Box::new(elem.clone()),
                                };
                                let (f, ft) = self.expr_expect(a, Some(want.clone()));
                                let f = match (&want, &a.kind) {
                                    (CTy::Closure { .. }, ExprKind::Path(p))
                                        if p.len() == 1
                                            && !self.env.contains_key(&p[0])
                                            && !self.cap_map.contains_key(&p[0])
                                            && self.fns.contains_key(&p[0]) =>
                                    {
                                        self.fn_closure_thunk(&p[0])
                                            .unwrap_or_else(|| coerce(&ft, &want, f))
                                    }
                                    _ => coerce(&ft, &want, f),
                                };
                                let tmp = format!("_opt{id}");
                                let r = format!("_r{id}");
                                let fc = format!("_f{id}");
                                return (
                                    format!(
                                        "__extension__ ({{ {opt} {tmp} = {b}; {} {r}; if ({tmp}.tag == {some}) {r} = {tmp}.u.Some.f0; else {{ lx_closure {fc} = {f}; {r} = (({} (*)(void*)){fc}.fn)({fc}.env); }} {r}; }})",
                                        elem.c(),
                                        elem.c()
                                    ),
                                    Some(elem),
                                );
                            }
                            "expect" => {
                                let Some(a) = args.first() else {
                                    self.err("LX0251", "`expect` 需要 1 个参数", span);
                                    return ("0".into(), Some(elem));
                                };
                                let id = self.block_id;
                                self.block_id += 1;
                                let (m, mt) = self.expr_expect(a, Some(CTy::Str));
                                let m = coerce(&mt, &CTy::Str, m);
                                let tmp = format!("_opt{id}");
                                let msg = format!("_m{id}");
                                return (
                                    format!(
                                        "__extension__ ({{ {opt} {tmp} = {b}; lx_str {msg} = {m}; if ({tmp}.tag == {none}) {{ fprintf(stderr, \"panic: %.*s\\n\", (int){msg}.len, {msg}.data); exit(1); }} {tmp}.u.Some.f0; }})"
                                    ),
                                    Some(elem),
                                );
                            }
                            _ => {}
                        }
                    }
                }
            }
            if let CTy::Named(tyname) = &recv {
                if let Some(targs) = self.inst_args.get(tyname).cloned() {
                    if targs.len() == 2
                        && (self
                            .inst_base
                            .get(tyname)
                            .map(|b| b == "Result")
                            .unwrap_or(false)
                            || tyname.starts_with("Result__"))
                    {
                        // 同 Option：`&Result<T, E>` 上的内建方法要先解一层引用。
                        let b = if by_ref { format!("(*{b})") } else { b.clone() };
                        let elem = targs[0].clone();
                        let err_ty = targs[1].clone();
                        let res = tyname.clone();
                        let def = self.enums.get(&res).cloned();
                        let ok = def
                            .as_ref()
                            .and_then(|d| d.variants.iter().position(|v| v.name == "Ok"))
                            .unwrap_or(0);
                        let err = def
                            .as_ref()
                            .and_then(|d| d.variants.iter().position(|v| v.name == "Err"))
                            .unwrap_or(1);
                        if matches!(elem, CTy::Array(..))
                            && matches!(
                                name.as_str(),
                                "unwrap_or" | "unwrap_or_else" | "expect" | "ok" | "err"
                            )
                        {
                            self.err(
                                "LX0251",
                                format!("定长数组作为 `Result` 载荷暂不支持 `{name}`"),
                                span,
                            );
                            return ("0".into(), Some(CTy::I32));
                        }
                        match name.as_str() {
                            "is_ok" => return (format!("(({b}).tag == {ok})"), Some(CTy::Bool)),
                            "is_err" => return (format!("(({b}).tag == {err})"), Some(CTy::Bool)),
                            "ok" | "err" => {
                                let is_ok = name == "ok";
                                let inner = if is_ok { elem.clone() } else { err_ty.clone() };
                                let Some(opt) = self.instantiate_enum("Option", &[inner.clone()])
                                else {
                                    return ("0".into(), Some(CTy::I32));
                                };
                                let def = self.enums.get(&opt).cloned();
                                let some = def
                                    .as_ref()
                                    .and_then(|d| d.variants.iter().position(|v| v.name == "Some"))
                                    .unwrap_or(0);
                                let none = def
                                    .as_ref()
                                    .and_then(|d| d.variants.iter().position(|v| v.name == "None"))
                                    .unwrap_or(1);
                                let id = self.block_id;
                                self.block_id += 1;
                                let tmp = format!("_res{id}");
                                let o = format!("_opt{id}");
                                let (src_tag, src_field) = if is_ok {
                                    (ok.to_string(), "u.Ok.f0")
                                } else {
                                    (err.to_string(), "u.Err.f0")
                                };
                                return (
                                    format!(
                                        "__extension__ ({{ {res} {tmp} = {b}; {opt} {o}; if ({tmp}.tag == {src_tag}) {{ {o}.tag = {some}; {o}.u.Some.f0 = {tmp}.{src_field}; }} else {{ {o}.tag = {none}; }} {o}; }})"
                                    ),
                                    Some(CTy::Named(opt)),
                                );
                            }
                            "unwrap_or" => {
                                let Some(a) = args.first() else {
                                    self.err("LX0251", "`unwrap_or` 需要 1 个参数", span);
                                    return ("0".into(), Some(elem));
                                };
                                let id = self.block_id;
                                self.block_id += 1;
                                let (x, xt) = self.expr_expect(a, Some(elem.clone()));
                                let x = coerce(&xt, &elem, x);
                                let tmp = format!("_res{id}");
                                let r = format!("_r{id}");
                                return (
                                    format!(
                                        "__extension__ ({{ {res} {tmp} = {b}; {} {r} = {x}; if ({tmp}.tag == {ok}) {r} = {tmp}.u.Ok.f0; {r}; }})",
                                        elem.c()
                                    ),
                                    Some(elem),
                                );
                            }
                            "unwrap_or_else" => {
                                let Some(a) = args.first() else {
                                    self.err("LX0251", "`unwrap_or_else` 需要 1 个参数", span);
                                    return ("0".into(), Some(elem));
                                };
                                let id = self.block_id;
                                self.block_id += 1;
                                let want = CTy::Closure {
                                    params: Vec::new(),
                                    ret: Box::new(elem.clone()),
                                };
                                let (f, ft) = self.expr_expect(a, Some(want.clone()));
                                let f = match (&want, &a.kind) {
                                    (CTy::Closure { .. }, ExprKind::Path(p))
                                        if p.len() == 1
                                            && !self.env.contains_key(&p[0])
                                            && !self.cap_map.contains_key(&p[0])
                                            && self.fns.contains_key(&p[0]) =>
                                    {
                                        self.fn_closure_thunk(&p[0])
                                            .unwrap_or_else(|| coerce(&ft, &want, f))
                                    }
                                    _ => coerce(&ft, &want, f),
                                };
                                let tmp = format!("_res{id}");
                                let r = format!("_r{id}");
                                let fc = format!("_f{id}");
                                return (
                                    format!(
                                        "__extension__ ({{ {res} {tmp} = {b}; {} {r}; if ({tmp}.tag == {ok}) {r} = {tmp}.u.Ok.f0; else {{ lx_closure {fc} = {f}; {r} = (({} (*)(void*)){fc}.fn)({fc}.env); }} {r}; }})",
                                        elem.c(),
                                        elem.c()
                                    ),
                                    Some(elem),
                                );
                            }
                            "expect" => {
                                let Some(a) = args.first() else {
                                    self.err("LX0251", "`expect` 需要 1 个参数", span);
                                    return ("0".into(), Some(elem));
                                };
                                let id = self.block_id;
                                self.block_id += 1;
                                let (m, mt) = self.expr_expect(a, Some(CTy::Str));
                                let m = coerce(&mt, &CTy::Str, m);
                                let tmp = format!("_res{id}");
                                let msg = format!("_m{id}");
                                return (
                                    format!(
                                        "__extension__ ({{ {res} {tmp} = {b}; lx_str {msg} = {m}; if ({tmp}.tag == {err}) {{ fprintf(stderr, \"panic: %.*s\\n\", (int){msg}.len, {msg}.data); exit(1); }} {tmp}.u.Ok.f0; }})"
                                    ),
                                    Some(elem),
                                );
                            }
                            _ => {}
                        }
                    }
                }
            }
            // §16.6 / §17.3：TaskHandle 上的 cancel()（协作式取消标志位）
            if let CTy::TaskHandle(_) = &recv
                && name == "cancel"
            {
                if !args.is_empty() {
                    self.err("LX0251", "`cancel` 不接受参数", span);
                }
                return (format!("lx_task_cancel({b})"), Some(CTy::Unit));
            }
            if let CTy::Vec(elem) = &recv {
                let elem = (**elem).clone();
                let vname = self.ensure_vec(&elem);
                match name.as_str() {
                    // 句柄按值复制不影响语义，先落临时是为了让 `s.lines().len()`
                    // 这种「临时向量直接取长度」也能编译（不能对右值取地址）。
                    "len" => {
                        let src = if by_ref { format!("*({b})") } else { b.clone() };
                        return (
                            format!("__extension__ ({{ {vname} _t = {src}; {vname}_len(&_t); }})"),
                            Some(CTy::I64),
                        );
                    }
                    "is_empty" => {
                        let src = if by_ref { format!("*({b})") } else { b.clone() };
                        return (
                            format!(
                                "__extension__ ({{ {vname} _t = {src}; {vname}_len(&_t) == 0; }})"
                            ),
                            Some(CTy::Bool),
                        );
                    }
                    "clear" => {
                        if by_ref {
                            return (format!("(({b})->len = 0, (void)0)"), Some(CTy::Unit));
                        }
                        return (format!("(({b}).len = 0, (void)0)"), Some(CTy::Unit));
                    }
                    "push" => {
                        let Some(a) = args.first() else {
                            self.err("LX0251", "`push` 需要 1 个参数", span);
                            return ("0".into(), Some(CTy::Unit));
                        };
                        let (x, xt) = self.expr_expect(a, Some(elem.clone()));
                        let x = coerce(&xt, &elem, x);
                        let recv_arg = if by_ref { b.clone() } else { format!("&{b}") };
                        return (format!("{vname}_push({recv_arg}, {x})"), Some(CTy::Unit));
                    }
                    "pop" => {
                        if !args.is_empty() {
                            self.err("LX0251", "`pop` 不接受参数", span);
                        }
                        let opt = self.instantiate_enum("Option", &[elem.clone()]);
                        let recv_arg = if by_ref { b.clone() } else { format!("&{b}") };
                        return (format!("{vname}_pop({recv_arg})"), opt.map(CTy::Named));
                    }
                    // ---- B9.2c：组合子交给公共实现（Vec 与切片共用同一份展开）----
                    "for_each" | "any" | "all" | "filter" | "map" | "take" | "skip"
                    | "enumerate" | "zip" | "reduce" | "fold" | "iter" | "iter_mut" => {
                        // `&mut Vec<T>` / `&Vec<T>` 接收者拿到的是指针，组合子要的是
                        // 句柄值（迭代器状态里存一份句柄副本），所以先解一层。
                        let src = if by_ref { format!("(*{b})") } else { b.clone() };
                        if let Some(r) = self.seq_combinator(name, args, &elem, &vname, &src, span)
                        {
                            return r;
                        }
                    }
                    _ => {}
                }
            }
            // B8：Map/Set 方法（Set 的 recv 即 Map(K, Bool)）。键值类型来自 CTy::Map。
            // ---- B9.2b：惰性迭代器链 ----
            // 适配器（map/filter/take/skip/enumerate/zip）只登记状态、不推进，
            // 真正的遍历发生在消费端（next/collect/count/fold/for_each/any/all）。
            if let CTy::Named(n) = &recv {
                if let Some(ie) = self.iter_elem.get(n).cloned() {
                    let elem = ie;
                    let e = elem.c();
                    let hname = self.ensure_iter(&elem);
                    match name.as_str() {
                        "map" => {
                            let Some(a) = args.first() else {
                                self.err("LX0251", "`map` 需要 1 个闭包参数", span);
                                return ("0".into(), Some(CTy::Named(hname)));
                            };
                            let (fc, ft) = self.expr_expect(
                                a,
                                Some(CTy::Closure {
                                    params: vec![elem.clone()],
                                    ret: Box::new(CTy::Unit),
                                }),
                            );
                            // 输出元素类型同样从闭包体反推
                            let out = match &ft {
                                Some(CTy::Closure { ret, .. }) => (**ret).clone(),
                                _ => CTy::Unit,
                            };
                            let o = out.c();
                            let oh = self.ensure_iter(&out);
                            self.block_id += 1;
                            let id = self.block_id;
                            let call = self.closure_call(
                                "s->f",
                                &ft,
                                std::slice::from_ref(&elem),
                                &o,
                                &[format!("_x{id}")],
                            );
                            let expr = self.iter_state_expr(
                                id,
                                &format!("{hname} up; lx_closure f"),
                                &format!("lx_closure _f{id} = {fc}; {hname} _h{id} = {b};"),
                                &format!("_sp{id}->up = _h{id}; _sp{id}->f = _f{id};"),
                                &out,
                                &format!(
                                    "{{ {e} _x{id}; if (!s->up.nx(s->up.st, &_x{id})) return false; \
                                     *out = {call}; return true; }}"
                                ),
                            );
                            return (expr, Some(CTy::Named(oh)));
                        }
                        "filter" => {
                            let Some(a) = args.first() else {
                                self.err("LX0251", "`filter` 需要 1 个闭包参数", span);
                                return ("0".into(), Some(CTy::Named(hname)));
                            };
                            let (fc, ft) = self.expr_expect(
                                a,
                                Some(CTy::Closure {
                                    params: vec![elem.clone()],
                                    ret: Box::new(CTy::Bool),
                                }),
                            );
                            self.block_id += 1;
                            let id = self.block_id;
                            let call = self.closure_call(
                                "s->f",
                                &ft,
                                std::slice::from_ref(&elem),
                                "bool",
                                &[format!("_x{id}")],
                            );
                            let expr = self.iter_state_expr(
                                id,
                                &format!("{hname} up; lx_closure f"),
                                &format!("lx_closure _f{id} = {fc}; {hname} _h{id} = {b};"),
                                &format!("_sp{id}->up = _h{id}; _sp{id}->f = _f{id};"),
                                &elem,
                                &format!(
                                    "{{ {e} _x{id}; for (;;) {{ \
                                     if (!s->up.nx(s->up.st, &_x{id})) return false; \
                                     if ({call}) {{ *out = _x{id}; return true; }} }} }}"
                                ),
                            );
                            return (expr, Some(CTy::Named(hname)));
                        }
                        // B9.2b：倒序遍历。句柄没有反向状态、上游长度未知，所以构造期
                        // 把上游整条抽进一个内部 `Vec`，再按下标倒着吐（结果同
                        // Rust `iter().rev().collect()`，代价是构造期 O(n)）。
                        "rev" => {
                            if !args.is_empty() {
                                self.err("LX0251", "`rev` 不接受参数", span);
                            }
                            let vname = self.ensure_vec(&elem);
                            self.block_id += 1;
                            let id = self.block_id;
                            let expr = self.iter_state_expr(
                                id,
                                &format!("{vname} buf; int64_t i"),
                                &format!(
                                    "{hname} _h{id} = {b}; {vname} _b{id} = {vname}_new(); \
                                     {{ {e} _t{id}; while (_h{id}.nx(_h{id}.st, &_t{id})) \
                                     {{ {vname}_push(&_b{id}, _t{id}); }} }}"
                                ),
                                &format!("_sp{id}->buf = _b{id}; _sp{id}->i = _b{id}.len - 1;"),
                                &elem,
                                &format!(
                                    "if (s->i < 0) return false; \
                                     *out = (({e} *)s->buf.data)[s->i]; s->i -= 1; return true;"
                                ),
                            );
                            return (expr, Some(CTy::Named(hname)));
                        }
                        // B9.2b：每个元素摊成一个子迭代器再掏空（同 Rust `flat_map`）。
                        // 状态里多存一个 `inner` 子句柄与 `has` 标志：先把当前子句柄
                        // 取空，取空了才向上游要下一个元素换新句柄。
                        "flat_map" => {
                            let Some(a) = args.first() else {
                                self.err("LX0251", "`flat_map` 需要 1 个闭包参数", span);
                                return ("0".into(), Some(CTy::Named(hname)));
                            };
                            let (fc, ft) = self.expr_expect(
                                a,
                                Some(CTy::Closure {
                                    params: vec![elem.clone()],
                                    ret: Box::new(CTy::Unit),
                                }),
                            );
                            let want = match &ft {
                                Some(CTy::Closure { ret, .. }) => match &**ret {
                                    CTy::Named(m) if self.iter_elem.contains_key(m) => {
                                        Some(m.clone())
                                    }
                                    _ => None,
                                },
                                _ => None,
                            };
                            let Some(ih) = want else {
                                self.err(
                                    "LX0251",
                                    "`flat_map` 的闭包必须返回一个 `Iter<U>`（块体里 `let` 出来的集合类型推不出来，可改成表达式体 `(x) => 已有集合.iter()`）",
                                    span,
                                );
                                return ("0".into(), Some(CTy::Named(hname)));
                            };
                            let u = self.iter_elem[&ih].clone();
                            let oh = self.ensure_iter(&u);
                            self.block_id += 1;
                            let id = self.block_id;
                            let call = self.closure_call(
                                "s->f",
                                &ft,
                                std::slice::from_ref(&elem),
                                &ih,
                                &[format!("_x{id}")],
                            );
                            let expr = self.iter_state_expr(
                                id,
                                &format!("{hname} up; {ih} inner; lx_closure f; int has"),
                                &format!("lx_closure _f{id} = {fc}; {hname} _h{id} = {b};"),
                                &format!(
                                    "_sp{id}->up = _h{id}; _sp{id}->f = _f{id}; _sp{id}->has = 0;"
                                ),
                                &u,
                                &format!(
                                    "{{ {e} _x{id}; for (;;) {{ \
                                     if (s->has) {{ if (s->inner.nx(s->inner.st, out)) return true; \
                                     s->has = 0; }} \
                                     if (!s->up.nx(s->up.st, &_x{id})) return false; \
                                     s->inner = {call}; s->has = 1; }} }}"
                                ),
                            );
                            return (expr, Some(CTy::Named(oh)));
                        }
                        "take" | "skip" => {
                            let Some(a) = args.first() else {
                                self.err("LX0251", format!("`{name}` 需要 1 个数量参数"), span);
                                return ("0".into(), Some(CTy::Named(hname)));
                            };
                            let (nc, _nt) = self.expr(a);
                            self.block_id += 1;
                            let id = self.block_id;
                            let body = if name == "take" {
                                format!(
                                    "if (s->i >= s->n) return false; \
                                     if (!s->up.nx(s->up.st, out)) return false; \
                                     s->i += 1; return true;"
                                )
                            } else {
                                format!(
                                    "{{ {e} _x{id}; while (s->i < s->n) {{ \
                                     if (!s->up.nx(s->up.st, &_x{id})) return false; s->i += 1; }} \
                                     return s->up.nx(s->up.st, out); }}"
                                )
                            };
                            let expr = self.iter_state_expr(
                                id,
                                &format!("{hname} up; int64_t n; int64_t i;"),
                                &format!("{hname} _h{id} = {b};"),
                                &format!(
                                    "_sp{id}->up = _h{id}; _sp{id}->n = (int64_t)({nc}); _sp{id}->i = 0;"
                                ),
                                &elem,
                                &body,
                            );
                            return (expr, Some(CTy::Named(hname)));
                        }
                        "enumerate" => {
                            if !args.is_empty() {
                                self.err("LX0251", "`enumerate` 不接受参数", span);
                            }
                            // usize 在代码生成里落地成 int64_t（与标量映射表一致）
                            let pt = vec![CTy::I64, elem.clone()];
                            let _ = self.ensure_tuple(&pt);
                            let oh = self.ensure_iter(&CTy::Tuple(pt.clone()));
                            self.block_id += 1;
                            let id = self.block_id;
                            let expr = self.iter_state_expr(
                                id,
                                &format!("{hname} up; int64_t i;"),
                                &format!("{hname} _h{id} = {b};"),
                                &format!("_sp{id}->up = _h{id}; _sp{id}->i = 0;"),
                                &CTy::Tuple(pt),
                                &format!(
                                    "{{ {e} _x{id}; if (!s->up.nx(s->up.st, &_x{id})) return false; \
                                     out->f0 = s->i; out->f1 = _x{id}; s->i += 1; return true; }}"
                                ),
                            );
                            return (expr, Some(CTy::Named(oh)));
                        }
                        "zip" => {
                            let Some(a) = args.first() else {
                                self.err("LX0251", "`zip` 需要 1 个迭代器参数", span);
                                return ("0".into(), Some(CTy::Named(hname)));
                            };
                            let (oc, ot) = self.expr(a);
                            let on = match &ot {
                                Some(CTy::Named(m)) if self.iter_elem.contains_key(m) => m.clone(),
                                _ => {
                                    self.err("LX0251", "`zip` 只接受另一个 `Iter`", span);
                                    return ("0".into(), Some(CTy::Named(hname)));
                                }
                            };
                            let oe = self.iter_elem[&on].clone();
                            let oe_c = oe.c();
                            let pt = vec![elem.clone(), oe.clone()];
                            let _ = self.ensure_tuple(&pt);
                            let oh = self.ensure_iter(&CTy::Tuple(pt.clone()));
                            self.block_id += 1;
                            let id = self.block_id;
                            let expr = self.iter_state_expr(
                                id,
                                &format!("{hname} a; {on} b;"),
                                &format!("{hname} _ha{id} = {b}; {on} _hb{id} = {oc};"),
                                &format!("_sp{id}->a = _ha{id}; _sp{id}->b = _hb{id};"),
                                &CTy::Tuple(pt),
                                &format!(
                                    "{{ {e} _x{id}; {oe_c} _y{id}; \
                                     if (!s->a.nx(s->a.st, &_x{id})) return false; \
                                     if (!s->b.nx(s->b.st, &_y{id})) return false; \
                                     out->f0 = _x{id}; out->f1 = _y{id}; return true; }}"
                                ),
                            );
                            return (expr, Some(CTy::Named(oh)));
                        }
                        // B9.2b：两条链首尾相接——先掏完 `a`，再接 `b`（同 Rust `chain`）
                        "chain" => {
                            let Some(a) = args.first() else {
                                self.err("LX0251", "`chain` 需要 1 个迭代器参数", span);
                                return ("0".into(), Some(CTy::Named(hname)));
                            };
                            let (oc, ot) = self.expr(a);
                            let on = match &ot {
                                Some(CTy::Named(m)) if self.iter_elem.contains_key(m) => m.clone(),
                                _ => {
                                    self.err("LX0251", "`chain` 只接受另一个 `Iter`", span);
                                    return ("0".into(), Some(CTy::Named(hname)));
                                }
                            };
                            if self.iter_elem[&on] != elem {
                                self.err("LX0251", "`chain` 两侧元素类型必须一致", span);
                                return ("0".into(), Some(CTy::Named(hname)));
                            }
                            self.block_id += 1;
                            let id = self.block_id;
                            let expr = self.iter_state_expr(
                                id,
                                &format!("{hname} a; {on} b;"),
                                &format!("{hname} _ha{id} = {b}; {on} _hb{id} = {oc};"),
                                &format!("_sp{id}->a = _ha{id}; _sp{id}->b = _hb{id};"),
                                &elem,
                                &format!(
                                    "if (s->a.nx(s->a.st, out)) return true; return s->b.nx(s->b.st, out);"
                                ),
                            );
                            return (expr, Some(CTy::Named(hname)));
                        }
                        // B9.2b：首个必取，之后每条之前丢 `n-1` 个（同 Rust `step_by`；
                        // 步长 < 1 钳到 1，即退化成不跳）
                        "step_by" => {
                            let Some(a) = args.first() else {
                                self.err("LX0251", "`step_by` 需要 1 个步长参数", span);
                                return ("0".into(), Some(CTy::Named(hname)));
                            };
                            let (nc, _nt) = self.expr(a);
                            self.block_id += 1;
                            let id = self.block_id;
                            let expr = self.iter_state_expr(
                                id,
                                &format!("{hname} up; int64_t n; int64_t skip;"),
                                &format!("{hname} _h{id} = {b};"),
                                &format!(
                                    "_sp{id}->up = _h{id}; _sp{id}->n = (int64_t)({nc}); if (_sp{id}->n < 1) _sp{id}->n = 1; _sp{id}->skip = 0;"
                                ),
                                &elem,
                                &format!(
                                    "{{ {e} _x{id}; while (s->skip > 0) {{ if (!s->up.nx(s->up.st, &_x{id})) return false; s->skip -= 1; }} if (!s->up.nx(s->up.st, out)) return false; s->skip = s->n - 1; return true; }}"
                                ),
                            );
                            return (expr, Some(CTy::Named(hname)));
                        }
                        "next" => {
                            if !args.is_empty() {
                                self.err("LX0251", "`next` 不接受参数", span);
                            }
                            let Some(opt) = self.instantiate_enum("Option", &[elem.clone()]) else {
                                self.err("LX0251", "`next` 需要内建 `Option`", span);
                                return ("0".into(), Some(CTy::Unit));
                            };
                            let def = self.enums.get(&opt).cloned();
                            let some = def
                                .as_ref()
                                .and_then(|d| d.variants.iter().position(|v| v.name == "Some"))
                                .unwrap_or(0);
                            let none = def
                                .as_ref()
                                .and_then(|d| d.variants.iter().position(|v| v.name == "None"))
                                .unwrap_or(1);
                            self.block_id += 1;
                            let id = self.block_id;
                            return (
                                format!(
                                    "__extension__ ({{ {hname} _h{id} = {b}; {e} _x{id}; {opt} _r{id}; \
                                     if (_h{id}.nx(_h{id}.st, &_x{id})) {{ _r{id}.tag = {some}; \
                                     _r{id}.u.Some.f0 = _x{id}; }} else {{ _r{id}.tag = {none}; }} \
                                     _r{id}; }})"
                                ),
                                Some(CTy::Named(opt)),
                            );
                        }
                        "collect" => {
                            if !args.is_empty() {
                                self.err("LX0251", "`collect` 不接受参数", span);
                            }
                            let vname = self.ensure_vec(&elem);
                            self.block_id += 1;
                            let id = self.block_id;
                            return (
                                format!(
                                    "__extension__ ({{ {hname} _h{id} = {b}; {vname} _o{id} = \
                                     {vname}_new(); {e} _x{id}; \
                                     while (_h{id}.nx(_h{id}.st, &_x{id})) {{ {vname}_push(&_o{id}, _x{id}); }} \
                                     _o{id}; }})"
                                ),
                                Some(CTy::Vec(Box::new(elem))),
                            );
                        }
                        "count" => {
                            if !args.is_empty() {
                                self.err("LX0251", "`count` 不接受参数", span);
                            }
                            self.block_id += 1;
                            let id = self.block_id;
                            return (
                                format!(
                                    "__extension__ ({{ {hname} _h{id} = {b}; int64_t _c{id} = 0; \
                                     {e} _x{id}; while (_h{id}.nx(_h{id}.st, &_x{id})) _c{id} += 1; \
                                     _c{id}; }})"
                                ),
                                Some(CTy::I64),
                            );
                        }
                        // 消费端：跳过前 n 个、返回第 n 个（0 基），游标停在它之后；
                        // 空流 / 越界 / 负数都是 None。
                        "nth" => {
                            let Some(a) = args.first() else {
                                self.err("LX0251", "`nth` 需要 1 个下标参数", span);
                                return ("0".into(), Some(CTy::Named(hname)));
                            };
                            let Some(opt) = self.instantiate_enum("Option", &[elem.clone()]) else {
                                self.err("LX0251", "`nth` 需要内建 `Option`", span);
                                return ("0".into(), Some(CTy::Unit));
                            };
                            let def = self.enums.get(&opt).cloned();
                            let some = def
                                .as_ref()
                                .and_then(|d| d.variants.iter().position(|v| v.name == "Some"))
                                .unwrap_or(0);
                            let none = def
                                .as_ref()
                                .and_then(|d| d.variants.iter().position(|v| v.name == "None"))
                                .unwrap_or(1);
                            let (nc, _nt) = self.expr(a);
                            self.block_id += 1;
                            let id = self.block_id;
                            return (
                                format!(
                                    "__extension__ ({{ {hname} _h{id} = {b}; int64_t _n{id} = (int64_t)({nc}); \
                                     {e} _x{id}; {opt} _r{id}; _r{id}.tag = {none}; \
                                     if (_n{id} >= 0) {{ int64_t _i{id} = 0; \
                                     while (_h{id}.nx(_h{id}.st, &_x{id})) {{ \
                                     if (_i{id} == _n{id}) {{ _r{id}.tag = {some}; \
                                     _r{id}.u.Some.f0 = _x{id}; break; }} _i{id} += 1; }} }} \
                                     _r{id}; }})"
                                ),
                                Some(CTy::Named(opt)),
                            );
                        }
                        // 消费端：跑完整条链，返回最后一个元素；空流得 None。
                        // 不拦无限流（当前语言造不出无限迭代器，见已知限制）。
                        "last" => {
                            if !args.is_empty() {
                                self.err("LX0251", "`last` 不接受参数", span);
                            }
                            let Some(opt) = self.instantiate_enum("Option", &[elem.clone()]) else {
                                self.err("LX0251", "`last` 需要内建 `Option`", span);
                                return ("0".into(), Some(CTy::Unit));
                            };
                            let def = self.enums.get(&opt).cloned();
                            let some = def
                                .as_ref()
                                .and_then(|d| d.variants.iter().position(|v| v.name == "Some"))
                                .unwrap_or(0);
                            let none = def
                                .as_ref()
                                .and_then(|d| d.variants.iter().position(|v| v.name == "None"))
                                .unwrap_or(1);
                            self.block_id += 1;
                            let id = self.block_id;
                            return (
                                format!(
                                    "__extension__ ({{ {hname} _h{id} = {b}; {e} _x{id}; {opt} _r{id}; \
                                     _r{id}.tag = {none}; \
                                     while (_h{id}.nx(_h{id}.st, &_x{id})) {{ _r{id}.tag = {some}; \
                                     _r{id}.u.Some.f0 = _x{id}; }} _r{id}; }})"
                                ),
                                Some(CTy::Named(opt)),
                            );
                        }
                        "fold" => {
                            if args.len() != 2 {
                                self.err("LX0251", "`fold` 需要 2 个参数（初值与闭包）", span);
                                return ("0".into(), Some(CTy::Unit));
                            }
                            let (ic, ity) = self.expr(&args[0]);
                            let acc = ity.unwrap_or(CTy::I32);
                            let params = vec![acc.clone(), elem.clone()];
                            let (fc, ft) = self.expr_expect(
                                &args[1],
                                Some(CTy::Closure {
                                    params: params.clone(),
                                    ret: Box::new(acc.clone()),
                                }),
                            );
                            self.block_id += 1;
                            let id = self.block_id;
                            let call = self.closure_call(
                                &format!("_f{id}"),
                                &ft,
                                &params,
                                &acc.c(),
                                &[format!("_acc{id}"), format!("_x{id}")],
                            );
                            return (
                                format!(
                                    "__extension__ ({{ lx_closure _f{id} = {fc}; {hname} _h{id} = {b}; \
                                     {} _acc{id} = {ic}; {e} _x{id}; \
                                     while (_h{id}.nx(_h{id}.st, &_x{id})) {{ _acc{id} = {call}; }} \
                                     _acc{id}; }})",
                                    acc.c()
                                ),
                                Some(acc),
                            );
                        }
                        "for_each" | "any" | "all" => {
                            let Some(a) = args.first() else {
                                self.err("LX0251", format!("`{name}` 需要 1 个闭包参数"), span);
                                return ("0".into(), Some(CTy::Unit));
                            };
                            let cret = if name == "for_each" {
                                CTy::Unit
                            } else {
                                CTy::Bool
                            };
                            let (fc, ft) = self.expr_expect(
                                a,
                                Some(CTy::Closure {
                                    params: vec![elem.clone()],
                                    ret: Box::new(cret.clone()),
                                }),
                            );
                            self.block_id += 1;
                            let id = self.block_id;
                            let call = self.closure_call(
                                &format!("_f{id}"),
                                &ft,
                                std::slice::from_ref(&elem),
                                &cret.c(),
                                &[format!("_x{id}")],
                            );
                            let (head, inner, tail, rt) = match name.as_str() {
                                "for_each" => (
                                    String::new(),
                                    format!("{call};"),
                                    "(void)0".to_string(),
                                    CTy::Unit,
                                ),
                                "any" => (
                                    "bool _r = false".into(),
                                    format!("if ({call}) {{ _r = true; break; }}"),
                                    "_r".to_string(),
                                    CTy::Bool,
                                ),
                                _ => (
                                    "bool _r = true".into(),
                                    format!("if (!({call})) {{ _r = false; break; }}"),
                                    "_r".to_string(),
                                    CTy::Bool,
                                ),
                            };
                            let head = if head.is_empty() {
                                String::new()
                            } else {
                                format!("{head}; ")
                            };
                            return (
                                format!(
                                    "__extension__ ({{ lx_closure _f{id} = {fc}; {hname} _h{id} = {b}; \
                                     {e} _x{id}; {head}while (_h{id}.nx(_h{id}.st, &_x{id})) {{ {inner} }} \
                                     {tail}; }})"
                                ),
                                Some(rt),
                            );
                        }
                        _ => {}
                    }
                }
            }
            if let CTy::Map(k, v) = &recv {
                let (k, v) = ((**k).clone(), (**v).clone());
                let mname = self.ensure_map(&k, &v);
                let recv_arg = if by_ref { b.clone() } else { format!("&{b}") };
                match name.as_str() {
                    "len" => return (format!("{mname}_len({recv_arg})"), Some(CTy::I64)),
                    "is_empty" => {
                        return (format!("({mname}_len({recv_arg}) == 0)"), Some(CTy::Bool));
                    }
                    "clear" => return (format!("{mname}_clear({recv_arg})"), Some(CTy::Unit)),
                    "contains_key" | "contains" => {
                        if args.len() != 1 {
                            self.err("LX0251", format!("`{name}` 需要 1 个参数"), span);
                            return ("0".into(), Some(CTy::Bool));
                        }
                        let (kk, kt) = self.expr_expect(&args[0], Some(k.clone()));
                        let kk = coerce(&kt, &k, kk);
                        return (
                            format!("{mname}_contains({recv_arg}, {kk})"),
                            Some(CTy::Bool),
                        );
                    }
                    "get" => {
                        if args.len() != 1 {
                            self.err("LX0251", "`get` 需要 1 个参数", span);
                            return ("0".into(), Some(v));
                        }
                        let (kk, kt) = self.expr_expect(&args[0], Some(k.clone()));
                        let kk = coerce(&kt, &k, kk);
                        let payload = CTy::Ref(Box::new(v.clone()), false);
                        let Some(opt) = self.instantiate_enum("Option", &[payload]) else {
                            self.err("LX0251", "`get` 需要 Option 枚举", span);
                            return ("0".into(), Some(v));
                        };
                        let def = self.enums.get(&opt).cloned();
                        let some = def
                            .as_ref()
                            .and_then(|d| d.variants.iter().position(|x| x.name == "Some"))
                            .unwrap_or(0);
                        let none = def
                            .as_ref()
                            .and_then(|d| d.variants.iter().position(|x| x.name == "None"))
                            .unwrap_or(1);
                        // 槽位查找是表内静态函数 `__slot`：命中就给值的地址，
                        // 未命中（或空表）落 None。地址指向表内槽位，活到借用结束。
                        self.block_id += 1;
                        let id = self.block_id;
                        let (o, f, i) = (format!("_g{id}"), format!("_gf{id}"), format!("_gi{id}"));
                        return (
                            format!(
                                "__extension__ ({{ {opt} {o}; {o}.tag = {none}; if (({recv_arg})->cap != 0) {{ int {f} = 0; int64_t {i} = {mname}_slot(({recv_arg}), {kk}, &{f}); if ({f}) {{ {o}.tag = {some}; {o}.u.Some.f0 = &(({recv_arg})->vals[{i}]); }} }} {o}; }})"
                            ),
                            Some(CTy::Named(opt)),
                        );
                    }
                    "get_mut" => {
                        if args.len() != 1 {
                            self.err("LX0251", "`get_mut` 需要 1 个参数", span);
                            return ("0".into(), Some(v));
                        }
                        let (kk, kt) = self.expr_expect(&args[0], Some(k.clone()));
                        let kk = coerce(&kt, &k, kk);
                        let payload = CTy::Ref(Box::new(v.clone()), true);
                        let Some(opt) = self.instantiate_enum("Option", &[payload]) else {
                            self.err("LX0251", "`get_mut` 需要 Option 枚举", span);
                            return ("0".into(), Some(v));
                        };
                        let def = self.enums.get(&opt).cloned();
                        let some = def
                            .as_ref()
                            .and_then(|d| d.variants.iter().position(|x| x.name == "Some"))
                            .unwrap_or(0);
                        let none = def
                            .as_ref()
                            .and_then(|d| d.variants.iter().position(|x| x.name == "None"))
                            .unwrap_or(1);
                        self.block_id += 1;
                        let id = self.block_id;
                        let (o, f, i) =
                            (format!("_gm{id}"), format!("_gmf{id}"), format!("_gmi{id}"));
                        return (
                            format!(
                                "__extension__ ({{ {opt} {o}; {o}.tag = {none}; if (({recv_arg})->cap != 0) {{ int {f} = 0; int64_t {i} = {mname}_slot(({recv_arg}), {kk}, &{f}); if ({f}) {{ {o}.tag = {some}; {o}.u.Some.f0 = &(({recv_arg})->vals[{i}]); }} }} {o}; }})"
                            ),
                            Some(CTy::Named(opt)),
                        );
                    }
                    // 查不到就插、然后给槽位地址：`let r = m.get_or_insert(k, v)`
                    // 之后 `*r = …` 直接落表内。命中时不重建桶（`_slot` 一次即可），
                    // 未命中时 `_insert` 可能重排/扩容，所以插入后**重新**取下标。
                    "get_or_insert" => {
                        if args.len() != 2 {
                            self.err(
                                "LX0251",
                                "`get_or_insert` 需要 2 个参数（键与默认值）",
                                span,
                            );
                            return ("0".into(), Some(v));
                        }
                        let (kk, kt) = self.expr_expect(&args[0], Some(k.clone()));
                        let kk = coerce(&kt, &k, kk);
                        let (vv, vt) = self.expr_expect(&args[1], Some(v.clone()));
                        let vv = coerce(&vt, &v, vv);
                        self.block_id += 1;
                        let id = self.block_id;
                        let (f, i) = (format!("_gif{id}"), format!("_gii{id}"));
                        return (
                            format!(
                                "__extension__ ({{ int {f} = 0; int64_t {i} = 0; \
                                 if (({recv_arg})->cap != 0) {{ {i} = {mname}_slot(({recv_arg}), {kk}, &{f}); }} \
                                 if (!{f}) {{ {mname}_insert(({recv_arg}), {kk}, {vv}); {i} = {mname}_slot(({recv_arg}), {kk}, &{f}); }} \
                                 &({recv_arg})->vals[{i}]; }})"
                            ),
                            Some(CTy::Ref(Box::new(v.clone()), true)),
                        );
                    }
                    // 懒默认值：命中就一次都不调用闭包，未命中才算默认值并插表。
                    "get_or_insert_with" => {
                        if args.len() != 2 {
                            self.err(
                                "LX0251",
                                "`get_or_insert_with` 需要 2 个参数（键与默认值闭包）",
                                span,
                            );
                            return ("0".into(), Some(CTy::Ref(Box::new(v.clone()), true)));
                        }
                        let (kk, kt) = self.expr_expect(&args[0], Some(k.clone()));
                        let kk = coerce(&kt, &k, kk);
                        let (fc, ft) = self.expr_expect(
                            &args[1],
                            Some(CTy::Closure {
                                params: vec![],
                                ret: Box::new(v.clone()),
                            }),
                        );
                        // 裸函数名（`make`）要包成 `lx_closure` 才能当值调用：
                        // 内建方法这条路径没有普通方法调用「形参期望闭包就换
                        // thunk」的兜底，留着 `lx_make` 会在 C 里赋值类型不符。
                        let fc = self.closure_arg_value(&args[1], fc);
                        self.block_id += 1;
                        let id = self.block_id;
                        let (f, i) = (format!("_gif{id}"), format!("_gii{id}"));
                        let call = self.closure_call(&format!("_f{id}"), &ft, &[], &v.c(), &[]);
                        return (
                            format!(
                                "__extension__ ({{ lx_closure _f{id} = {fc}; int {f} = 0; int64_t {i} = 0; \
                                 if (({recv_arg})->cap != 0) {{ {i} = {mname}_slot(({recv_arg}), {kk}, &{f}); }} \
                                 if (!{f}) {{ {mname}_insert(({recv_arg}), {kk}, {call}); \
                                 {i} = {mname}_slot(({recv_arg}), {kk}, &{f}); }} \
                                 &({recv_arg})->vals[{i}]; }})"
                            ),
                            Some(CTy::Ref(Box::new(v.clone()), true)),
                        );
                    }
                    // 命中才改：把槽位地址交给闭包，没命中什么都不做、返回 false。
                    "and_modify" => {
                        if args.len() != 2 {
                            self.err("LX0251", "`and_modify` 需要 2 个参数（键与闭包）", span);
                            return ("0".into(), Some(CTy::Bool));
                        }
                        let (kk, kt) = self.expr_expect(&args[0], Some(k.clone()));
                        let kk = coerce(&kt, &k, kk);
                        let payload = CTy::Ref(Box::new(v.clone()), true);
                        let (fc, ft) = self.expr_expect(
                            &args[1],
                            Some(CTy::Closure {
                                params: vec![payload.clone()],
                                ret: Box::new(CTy::Unit),
                            }),
                        );
                        let fc = self.closure_arg_value(&args[1], fc);
                        self.block_id += 1;
                        let id = self.block_id;
                        let (f, i) = (format!("_amf{id}"), format!("_ami{id}"));
                        let call = self.closure_call(
                            &format!("_f{id}"),
                            &ft,
                            &[payload.clone()],
                            "void",
                            &[format!("&({recv_arg})->vals[{i}]")],
                        );
                        return (
                            format!(
                                "__extension__ ({{ lx_closure _f{id} = {fc}; int {f} = 0; int64_t {i} = 0; \
                                 if (({recv_arg})->cap != 0) {{ {i} = {mname}_slot(({recv_arg}), {kk}, &{f}); }} \
                                 if ({f}) {{ {call}; }} {f} != 0; }})"
                            ),
                            Some(CTy::Bool),
                        );
                    }
                    "get_or" => {
                        if args.len() != 2 {
                            self.err("LX0251", "`get_or` 需要 2 个参数", span);
                            return ("0".into(), Some(v));
                        }
                        let (kk, kt) = self.expr_expect(&args[0], Some(k.clone()));
                        let kk = coerce(&kt, &k, kk);
                        let (dd, dt) = self.expr_expect(&args[1], Some(v.clone()));
                        let dd = coerce(&dt, &v, dd);
                        return (format!("{mname}_get_or({recv_arg}, {kk}, {dd})"), Some(v));
                    }
                    // ---- B9.2c：Map/Set 的迭代入口，产 Iter 句柄 ----
                    // Set 在代码生成里就是 Map(K, Bool)：`iter`/`keys` 都吐键，
                    // Map 的 `pairs` 吐 (K, V) 元组。空槽(0)与墓碑(2)跳过，
                    // 所以删除过的表不会吐出已不存在的项。
                    "keys" | "iter" | "values" | "pairs" | "values_mut" | "iter_mut" => {
                        if !args.is_empty() {
                            self.err("LX0251", format!("`{name}` 不接受参数"), span);
                        }
                        let (oe, pick) = match name.as_str() {
                            "values" => (v.clone(), "s->src.vals[_j]".to_string()),
                            // 可变值迭代：元素类型 `&mut V` 让迭代句柄的 `out`
                            // 变成 `V **`，写的是表内槽位地址（与 `Vec::iter_mut`
                            // 「`*out = &data[i]`」同一份展开）。
                            "values_mut" => (
                                CTy::Ref(Box::new(v.clone()), true),
                                "&s->src.vals[_j]".to_string(),
                            ),
                            "iter_mut" => {
                                let pt = vec![k.clone(), CTy::Ref(Box::new(v.clone()), true)];
                                let tn = self.ensure_tuple(&pt);
                                (
                                    CTy::Tuple(pt),
                                    format!(
                                        "(({tn}){{ .f0 = s->src.keys[_j], .f1 = &s->src.vals[_j] }})"
                                    ),
                                )
                            }
                            "pairs" => {
                                let pt = vec![k.clone(), v.clone()];
                                let tn = self.ensure_tuple(&pt);
                                (
                                    CTy::Tuple(pt),
                                    format!(
                                        "(({tn}){{ .f0 = s->src.keys[_j], .f1 = s->src.vals[_j] }})"
                                    ),
                                )
                            }
                            _ => (k.clone(), "s->src.keys[_j]".to_string()),
                        };
                        self.block_id += 1;
                        let id = self.block_id;
                        let hname = self.ensure_iter(&oe);
                        // 接收者是 `&self`（指针）时迭代状态里要放**句柄副本**，
                        // 否则 `lx_map == lx_map*` 直接 C 类型不匹配
                        let src = if by_ref { format!("*({b})") } else { b.clone() };
                        let expr = self.iter_state_expr(
                            id,
                            &format!("{mname} src; int64_t i;"),
                            &format!("{mname} _m{id} = {src};"),
                            &format!("_sp{id}->src = _m{id}; _sp{id}->i = 0;"),
                            &oe,
                            &format!(
                                "for (;;) {{ if (s->i >= s->src.cap) return false; \
                                 int64_t _j = s->i; s->i += 1; \
                                 if (s->src.st[_j] == 1) {{ *out = {pick}; return true; }} }}",
                                pick = pick
                            ),
                        );
                        return (expr, Some(CTy::Named(hname)));
                    }
                    "insert" => {
                        let recv_ins = recv_arg.clone();
                        if args.len() == 1 {
                            // Set 语义：值恒 true，返回是否新建
                            let (kk, kt) = self.expr_expect(&args[0], Some(k.clone()));
                            let kk = coerce(&kt, &k, kk);
                            return (
                                format!("{mname}_insert({recv_ins}, {kk}, true)"),
                                Some(CTy::Bool),
                            );
                        } else if args.len() == 2 {
                            let (kk, kt) = self.expr_expect(&args[0], Some(k.clone()));
                            let kk = coerce(&kt, &k, kk);
                            let (vv, vt) = self.expr_expect(&args[1], Some(v.clone()));
                            let vv = coerce(&vt, &v, vv);
                            return (
                                format!("{mname}_insert({recv_ins}, {kk}, {vv})"),
                                Some(CTy::Bool),
                            );
                        }
                        self.err("LX0251", "`insert` 需要 1 或 2 个参数", span);
                        return ("0".into(), Some(CTy::Bool));
                    }
                    "remove" => {
                        if args.len() != 1 {
                            self.err("LX0251", "`remove` 需要 1 个参数", span);
                            return ("0".into(), Some(CTy::Bool));
                        }
                        let (kk, kt) = self.expr_expect(&args[0], Some(k.clone()));
                        let kk = coerce(&kt, &k, kk);
                        return (format!("{mname}_remove({recv_arg}, {kk})"), Some(CTy::Bool));
                    }
                    _ => {}
                }
            }
            // S5：`impl Vec<T>` / `impl Map<K,V>` / `impl Set<T>` 的方法（内建分支没接住的）
            if matches!(recv, CTy::Vec(_) | CTy::Map(..))
                && let Some((prefix, sig)) =
                    self.instantiate_container_method(&recv, name, args, span)
            {
                let out = self.emit_method_call(&prefix, name, &sig, &recv, base, &b, by_ref, args);
                return (out, Some(sig.ret));
            }
            if let Some(ty) = recv.named().map(|s| s.to_string()) {
                let prefix = if self.methods.contains_key(&(ty.clone(), name.clone())) {
                    ty.clone()
                } else {
                    self.instantiate_generic_method(&ty, name, args, span)
                        .unwrap_or_else(|| ty.clone())
                };
                if let Some(sig) = self.methods.get(&(prefix.clone(), name.clone())).cloned() {
                    let out =
                        self.emit_method_call(&prefix, name, &sig, &recv, base, &b, by_ref, args);
                    return (out, Some(sig.ret));
                }
            }
        }
        let name = match &callee.kind {
            ExprKind::Path(p) if p.len() == 1 => p[0].clone(),
            ExprKind::Path(p) if p.len() >= 2 => {
                // 模块限定名 `m::f`：前面已处理过 Vec::new / 变体构造 / 关联函数，
                // 落到这里的两段路径按语义层一致地取最后一段，且必须是已注册函数
                let last = p[p.len() - 1].clone();
                if self.fns.contains_key(&last) || self.generic_fns.contains_key(&last) {
                    last
                } else {
                    self.err("LX0250", "代码生成只支持直接函数调用", span);
                    return ("0".to_string(), None);
                }
            }
            _ => {
                self.err("LX0250", "代码生成只支持直接函数调用", span);
                return ("0".to_string(), None);
            }
        };
        match name.as_str() {
            "print" => (self.print_call(args, false), Some(CTy::Unit)),
            "println" => (self.print_call(args, true), Some(CTy::Unit)),
            // §17.7：协作式取消检查点（TLS 读当前任务/组的取消标志）
            "check_cancelled" => ("lx_check_cancelled()".into(), Some(CTy::Bool)),
            // 系统接口：环境变量。读不到给 None（空值是 Some），写入返回是否成功。
            // 名字与值都是 `lx_str`（不是 NUL 结尾），转换在 C helper 里做。
            "env" => {
                if args.len() != 1 {
                    self.err("LX0210", "`env` 需要 1 个名字实参", span);
                    for a in args {
                        let _ = self.expr(a);
                    }
                    return ("0".into(), None);
                }
                let (k, kt) = self.expr_expect(&args[0], Some(CTy::Str));
                let k = coerce(&kt, &CTy::Str, k);
                let Some(cname) = self.instantiate_enum("Option", &[CTy::Str]) else {
                    self.err("LX0250", "`env` 生成 `Option<str>` 失败", span);
                    return ("0".into(), None);
                };
                (
                    format!(
                        "__extension__ ({{ lx_str _ev; {cname} _eo; \
                         if (lx_env_get({k}, &_ev)) {{ _eo.tag = 0; _eo.u.Some.f0 = _ev; }} \
                         else {{ _eo.tag = 1; }} _eo; }})"
                    ),
                    Some(CTy::Named(cname)),
                )
            }
            "set_env" => {
                if args.len() != 2 {
                    self.err("LX0210", "`set_env` 需要 2 个实参：名字与值", span);
                    for a in args {
                        let _ = self.expr(a);
                    }
                    return ("false".into(), Some(CTy::Bool));
                }
                let (k, kt) = self.expr_expect(&args[0], Some(CTy::Str));
                let k = coerce(&kt, &CTy::Str, k);
                let (v, vt) = self.expr_expect(&args[1], Some(CTy::Str));
                let v = coerce(&vt, &CTy::Str, v);
                (format!("lx_env_set({k}, {v})"), Some(CTy::Bool))
            }
            // 标准库广度：伪随机数。`random()` 一个非负 i64；`rand_range` 半开
            // `[lo, hi)`（与 `0..n`、slice 下标一个口径），空区间 panic；
            // `seed(n)` 固定当前线程的序列。
            "random" => {
                if !args.is_empty() {
                    self.err("LX0210", "`random` 不接受参数", span);
                    for a in args {
                        let _ = self.expr(a);
                    }
                }
                ("lx_random()".into(), Some(CTy::I64))
            }
            "rand_range" => {
                if args.len() != 2 {
                    self.err(
                        "LX0210",
                        "`rand_range` 需要 2 个实参：lo 与 hi（半开区间）",
                        span,
                    );
                    for a in args {
                        let _ = self.expr(a);
                    }
                    return ("0".into(), Some(CTy::I64));
                }
                let (lo, lt) = self.expr_expect(&args[0], Some(CTy::I64));
                let lo = coerce(&lt, &CTy::I64, lo);
                let (hi, ht) = self.expr_expect(&args[1], Some(CTy::I64));
                let hi = coerce(&ht, &CTy::I64, hi);
                // 空区间是编程错误（不是外部输入），按 `0..n` 越界的口径 panic，
                // 不给默认值——静默返回 lo 会把调用方的错算成随机结果。
                let msg = "rand_range: 空区间（hi <= lo）";
                (
                    format!(
                        "__extension__ ({{ int64_t _lo = {lo}; int64_t _hi = {hi}; \
                         if (_hi <= _lo) lx_panic_raise((lx_str){{ \"{msg}\", \
                         (int64_t)(sizeof(\"{msg}\") - 1) }}); \
                         lx_rand_range(_lo, _hi); }})"
                    ),
                    Some(CTy::I64),
                )
            }
            "seed" => {
                if args.len() != 1 {
                    self.err("LX0210", "`seed` 需要 1 个整数实参", span);
                    for a in args {
                        let _ = self.expr(a);
                    }
                    return ("(void)0".into(), Some(CTy::Unit));
                }
                let (n, nt) = self.expr_expect(&args[0], Some(CTy::I64));
                let n = coerce(&nt, &CTy::I64, n);
                (format!("lx_rand_seed({n})"), Some(CTy::Unit))
            }
            // 标准库广度：启动参数。`args()` 把捕获的 argv 包成 `Vec<str>`——
            // 元素是 argv 的视图（进程级内存，不复制），只有 Vec 增长会分配。
            "args" => {
                if !args.is_empty() {
                    self.err("LX0210", "`args` 不接受参数", span);
                    for a in args {
                        let _ = self.expr(a);
                    }
                }
                let vname = self.ensure_vec(&CTy::Str);
                (
                    format!(
                        "__extension__ ({{ {vname} _av = {vname}_new(); \
                         int64_t _an = lx_arg_len(); \
                         for (int64_t _ai = 0; _ai < _an; _ai += 1) {{ \
                         {vname}_push(&_av, lx_arg_at(_ai)); }} _av; }})"
                    ),
                    Some(CTy::Vec(Box::new(CTy::Str))),
                )
            }
            // 标准库广度：时间。`unix_sec`/`unix_ms` 是 UTC epoch，`utc_iso` 把
            // epoch 秒排成 `YYYY-MM-DDTHH:MM:SSZ`；`monotonic_ms` 只给算间隔用。
            "last_error" => {
                if !args.is_empty() {
                    self.err("LX0210", "`last_error` 不接受参数", span);
                    for a in args {
                        let _ = self.expr(a);
                    }
                }
                ("lx_ffi_last_error()".into(), Some(CTy::I32))
            }
            "unix_sec" => self.time_builtin_no_args(args, "unix_sec", "lx_wall_sec()", span),
            "unix_ms" => self.time_builtin_no_args(args, "unix_ms", "lx_wall_ms()", span),
            "monotonic_ms" => self.time_builtin_no_args(args, "monotonic_ms", "lx_now_ms()", span),
            "utc_iso" => {
                if args.len() != 1 {
                    self.err("LX0210", "`utc_iso` 需要 1 个 epoch 秒实参", span);
                    for a in args {
                        let _ = self.expr(a);
                    }
                    return ("((lx_str){ \"\", INT64_C(0) })".into(), Some(CTy::Str));
                }
                let (x, xt) = self.expr_expect(&args[0], Some(CTy::I64));
                let x = coerce(&xt, &CTy::I64, x);
                (format!("lx_utc_iso({x})"), Some(CTy::Str))
            }
            // §17.20：计时器观测（调试）——已注册、尚未触发或取消的计时器数
            "pending_timers" => ("lx_timer_pending()".into(), Some(CTy::I64)),
            // §17.5：池归属观测（调试）——当前线程是否是阻塞池 worker
            "on_blocking_pool" => ("lx_on_blocking_pool()".into(), Some(CTy::Bool)),
            "to_string" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", "`to_string` 缺少实参", span);
                    return ("((lx_str){ \"\", INT64_C(0) })".into(), Some(CTy::Str));
                };
                let (x, t) = self.expr(a);
                let t = t.unwrap_or(CTy::I32);
                (self.to_string_expr(a, x, t), Some(CTy::Str))
            }
            // §17.x：一次性文件读写。打开→读/写→关闭都在这一次调用里完成，
            // 失败以 `Result::Err(<消息>)` 回给调用方（消息可直接打印）
            "read_file" => {
                let Some(name) = self.instantiate_enum("Result", &[CTy::Str, CTy::Str]) else {
                    self.err("LX0250", "内建 `Result<str, str>` 实例化失败", span);
                    return ("0".to_string(), Some(CTy::Unit));
                };
                let (a, _) = match args.first() {
                    Some(a) => self.expr(a),
                    None => (
                        String::from("((lx_str){ \"\", INT64_C(0) })"),
                        Some(CTy::Str),
                    ),
                };
                (
                    format!(
                        "__extension__ ({{ lx_str _io_p = {a}; lx_str _io_d = (lx_str){{ NULL, 0 }}; \
                         lx_str _io_m = (lx_str){{ NULL, 0 }}; \
                         int32_t _io_c = lx_io_read_file(_io_p, &_io_d, &_io_m); {name} _io_r; \
                         if (_io_c == 0) {{ _io_r.tag = 0; _io_r.u.Ok.f0 = _io_d; }} \
                         else {{ _io_r.tag = 1; _io_r.u.Err.f0 = _io_m; }} _io_r; }})"
                    ),
                    Some(CTy::Named(name.clone())),
                )
            }
            "write_file" | "append_file" => {
                let append = name == "append_file";
                let Some(rname) = self.instantiate_enum("Result", &[CTy::I64, CTy::Str]) else {
                    self.err("LX0250", "内建 `Result<i64, str>` 实例化失败", span);
                    return ("0".to_string(), Some(CTy::Unit));
                };
                let (pa, _) = match args.first() {
                    Some(a) => self.expr(a),
                    None => (
                        String::from("((lx_str){ \"\", INT64_C(0) })"),
                        Some(CTy::Str),
                    ),
                };
                let (da, _) = match args.get(1) {
                    Some(a) => self.expr(a),
                    None => (
                        String::from("((lx_str){ \"\", INT64_C(0) })"),
                        Some(CTy::Str),
                    ),
                };
                let ap = if append { "1" } else { "0" };
                (
                    format!(
                        "__extension__ ({{ lx_str _io_p = {pa}; lx_str _io_d = {da}; \
                         lx_str _io_m = (lx_str){{ NULL, 0 }}; int64_t _io_n = 0; \
                         int32_t _io_c = lx_io_write_file(_io_p, _io_d, {ap}, &_io_n, &_io_m); \
                         {rname} _io_r; if (_io_c == 0) {{ _io_r.tag = 0; _io_r.u.Ok.f0 = _io_n; }} \
                         else {{ _io_r.tag = 1; _io_r.u.Err.f0 = _io_m; }} _io_r; }})"
                    ),
                    Some(CTy::Named(rname.clone())),
                )
            }
            // 读 stdin 一行：EOF（没有内容）给 `None`，读失败直接 panic
            "read_line" => {
                let Some(ona) = self.instantiate_enum("Option", &[CTy::Str]) else {
                    self.err("LX0250", "内建 `Option<str>` 实例化失败", span);
                    return ("0".to_string(), Some(CTy::Unit));
                };
                (
                    format!(
                        "__extension__ ({{ lx_str _io_l = (lx_str){{ NULL, 0 }}; \
                         lx_str _io_m = (lx_str){{ NULL, 0 }}; {ona} _io_r; \
                         int32_t _io_c = lx_io_read_line(&_io_l, &_io_m); \
                         if (_io_c == 0) {{ _io_r.tag = 0; _io_r.u.Some.f0 = _io_l; }} \
                         else if (_io_c == 1) {{ _io_r.tag = 1; }} \
                         else {{ _io_r.tag = 1; lx_panic_raise(_io_m); }} _io_r; }})"
                    ),
                    Some(CTy::Named(ona.clone())),
                )
            }
            // 脚本便利入口：失败直接 panic（消息就是上一条 Err 的文本）
            "read_file_or_panic" => {
                let (a, _) = match args.first() {
                    Some(a) => self.expr(a),
                    None => (
                        String::from("((lx_str){ \"\", INT64_C(0) })"),
                        Some(CTy::Str),
                    ),
                };
                (
                    format!(
                        "__extension__ ({{ lx_str _io_p = {a}; lx_str _io_d = (lx_str){{ NULL, 0 }}; \
                         lx_str _io_m = (lx_str){{ NULL, 0 }}; \
                         if (lx_io_read_file(_io_p, &_io_d, &_io_m) != 0) {{ lx_panic_raise(_io_m); }} \
                         _io_d; }})"
                    ),
                    Some(CTy::Str),
                )
            }
            "panic" => {
                let (x, _) = match args.first() {
                    Some(a) => self.expr(a),
                    None => (
                        "((lx_str){ \"panic\", INT64_C(5) })".to_string(),
                        Some(CTy::Str),
                    ),
                };
                // lx_panic_raise longjmp 永不返回。出现在非 void 函数的块尾时
                // （`if x == 1 { panic("…") }` 的块值被 return），哑值必须与函数
                // 返回类型同型，否则 C 报 return 类型不匹配。
                let unit_c = if self.fn_ret == CTy::Unit {
                    "(void)0".to_string()
                } else {
                    format!("({})0", self.fn_ret.c())
                };
                let pseudo_ty = if self.fn_ret == CTy::Unit {
                    CTy::Unit
                } else {
                    self.fn_ret.clone()
                };
                (format!("(lx_panic_raise({x}), {unit_c})"), Some(pseudo_ty))
            }
            "assert" => {
                let (x, _) = match args.first() {
                    Some(a) => self.expr(a),
                    None => ("0".to_string(), Some(CTy::Bool)),
                };
                (
                    format!("(({x}) || (fprintf(stderr, \"assert failed\\n\"), exit(1), 0))"),
                    Some(CTy::Unit),
                )
            }
            "assert_eq" => {
                let aexpr = args.first();
                let bexpr = args.get(1);
                let (a, at) = match aexpr {
                    Some(x) => self.expr(x),
                    None => ("0".to_string(), Some(CTy::I32)),
                };
                let (b, bt) = match bexpr {
                    Some(x) => self.expr(x),
                    None => ("0".to_string(), Some(CTy::I32)),
                };
                let at = at.unwrap_or(CTy::I32);
                let bt = bt.unwrap_or(CTy::I32);
                // 与 `==` 同口径：str 走 lx_str_eq，已实现 Ord/Eq 的具名类型走
                // 比较函数（结构体不能直接落 C 的 `==`），其余走 C 比较
                let cmp = if at == CTy::Str && bt == CTy::Str {
                    format!("lx_str_eq({a}, {b})")
                } else if let (CTy::Named(n), CTy::Named(m)) = (&at, &bt) {
                    if n == m {
                        let c = at.c();
                        let la = format!("(({c}[]){{ {a} }})[0]");
                        let lb = format!("(({c}[]){{ {b} }})[0]");
                        if self.ord_types.contains(n) {
                            format!("(lx_ord_{n}(&{la}, &{lb}) == 0)")
                        } else if let Some(sig) =
                            self.methods.get(&(n.clone(), "eq".to_string())).cloned()
                        {
                            let a_arg = if matches!(sig.self_kind, SelfKind::Value) {
                                la.clone()
                            } else {
                                format!("&{la}")
                            };
                            let b_arg = match sig.params.first() {
                                Some(CTy::Ref(..)) => format!("&{lb}"),
                                Some(want) => {
                                    coerce(&Some(CTy::Named(n.clone())), want, lb.clone())
                                }
                                None => lb.clone(),
                            };
                            format!("{n}_eq({a_arg}, {b_arg})")
                        } else {
                            format!("(({c}[]){{ {a} }})[0] == (({c}[]){{ {b} }})[0]")
                        }
                    } else {
                        format!("({a} == {b})")
                    }
                } else {
                    format!("({a} == {b})")
                };
                // 失败时打印两边实际值（Display）；不可显示的类型打 `?`。
                // 断言失败即 exit，失败路径上的二次求值发生在进程退出前，无实际影响。
                let q = "((lx_str){ \"?\", INT64_C(1) })".to_string();
                let sa = match aexpr {
                    Some(x) if self.displayable(&at) => self.to_string_expr(x, a, at),
                    _ => q.clone(),
                };
                let sb = match bexpr {
                    Some(x) if self.displayable(&bt) => self.to_string_expr(x, b, bt),
                    _ => q,
                };
                (
                    format!(
                        "(({cmp}) || (fprintf(stderr, \"assert_eq failed: left = %.*s, right = %.*s\\n\", (int)({sa}).len, ({sa}).data, (int)({sb}).len, ({sb}).data), exit(1), 0))"
                    ),
                    Some(CTy::Unit),
                )
            }
            // §9.3 读取接口：读的是**当前函数**的清理报告（跨函数调用各自一份，
            // 归并要等 §10 的 Task 边界），所以程序可在 main 里自检清理结果
            "cleanup_total" => (
                "((int32_t)lx_cleanup_total(&_lx_rep))".to_string(),
                Some(CTy::I32),
            ),
            "cleanup_failures" => (
                "((int32_t)lx_cleanup_failures(&_lx_rep))".to_string(),
                Some(CTy::I32),
            ),
            "cleanup_overflow" => (
                "((int32_t)lx_cleanup_overflow(&_lx_rep))".to_string(),
                Some(CTy::I32),
            ),
            "cleanup_panic" => ("lx_cleanup_panic_msg(&_lx_rep)".to_string(), Some(CTy::Str)),
            // §10.4：保护边界（任务 / 线程）上的报告。`cancelled` 不进 total()——
            // 取消不是失败，只当 TaskOutcome 的一个标志位读
            "cleanup_task_total" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", "`cleanup_task_total` 需要一个句柄实参", span);
                    return ("0".into(), Some(CTy::I32));
                };
                let (x, _) = self.expr(a);
                (
                    format!("((int32_t)lx_cleanup_total(&((*({x}))->cleanup)))"),
                    Some(CTy::I32),
                )
            }
            "cleanup_task_panic" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", "`cleanup_task_panic` 需要一个句柄实参", span);
                    return ("0".into(), Some(CTy::Bool));
                };
                let (x, _) = self.expr(a);
                (
                    format!("((bool)((*(*{x})).cleanup.has_panic != 0))", x = x),
                    Some(CTy::Bool),
                )
            }
            "cleanup_task_cancelled" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", "`cleanup_task_cancelled` 需要一个句柄实参", span);
                    return ("0".into(), Some(CTy::Bool));
                };
                let (x, _) = self.expr(a);
                (
                    format!("((bool)((*(*{x})).cleanup.cancelled != 0))", x = x),
                    Some(CTy::Bool),
                )
            }
            // §9.4：把当前函数的报告并入进程级堆收集并清空。返回值并入多少失败
            // 对调用方没意义（用 cleanup_spilled() 读），所以类型是 Unit——避免
            // 以语句形式调用时产生 unused-value 告警
            "cleanup_spill" => ("lx_cleanup_spill(&_lx_rep)".to_string(), Some(CTy::Unit)),
            "cleanup_spilled" => (
                "((int32_t)lx_cleanup_spilled_total())".to_string(),
                Some(CTy::I32),
            ),
            "cleanup_spilled_detail" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", "`cleanup_spilled_detail` 需要一个下标实参", span);
                    return ("((lx_str){ \"\", INT64_C(0) })".into(), Some(CTy::Str));
                };
                let (x, _) = self.expr(a);
                (format!("lx_cleanup_spilled_detail({x})"), Some(CTy::Str))
            }
            "cleanup_detail" => {
                let Some(a) = args.first() else {
                    self.err("LX0251", "`cleanup_detail` 需要一个下标实参", span);
                    return ("((lx_str){ \"\", INT64_C(0) })".into(), Some(CTy::Str));
                };
                let (x, _) = self.expr(a);
                (format!("lx_cleanup_detail(&_lx_rep, {x})"), Some(CTy::Str))
            }
            // M7：内建挂起源——调用只构造 Future<()>（poll 里首次唤醒 waker
            // 返回 Pending，再次 poll Ready），不执行任何用户代码
            "yield_now" => {
                if !args.is_empty() {
                    self.err("LX0210", "`yield_now` 不需要参数", span);
                    for a in args {
                        let _ = self.expr(a);
                    }
                }
                (
                    "__extension__ ({\n    int *_ys = (int *)lx_gc_alloc(sizeof(int));\n    lx_gc_keep((void *)_ys);\n    *_ys = 0;\n    lx_future *_f = (lx_future *)lx_gc_alloc(sizeof(lx_future));\n    lx_gc_keep((void *)_f);\n    _f->fn = &lx_yieldnow_poll;\n    _f->env = (void *)_ys;\n    _f->cancelled = 0;\n    _f->cancel = (void (*)(void *))0;\n    _f;\n})"
                        .into(),
                    Some(CTy::Future(Box::new(CTy::Unit))),
                )
            }
            // M8（§16.7）：`sleep` 构造 Future；`deadline_in` 直接算绝对毫秒时刻
            "sleep" => {
                return self.sleep_future_expr(args, span);
            }
            "with_timeout" => {
                return self.with_timeout_future_expr(args, span);
            }
            "race" => {
                return self.race_future_expr(args, span);
            }
            "deadline_in" => {
                if args.len() != 1 {
                    self.err("LX0210", "`deadline_in` 需要 1 个时长实参（毫秒）", span);
                    for a in args {
                        let _ = self.expr(a);
                    }
                    return ("INT64_C(0)".into(), Some(CTy::I64));
                }
                let (x, _) = self.expr(&args[0]);
                (format!("lx_deadline_in((int64_t)({x}))"), Some(CTy::I64))
            }
            _ => {
                // 泛型函数：先按实参推断类型参数，再取（或生成）特化实例
                if let Some(f) = self.generic_fns.get(&name).cloned() {
                    let mut vals = Vec::new();
                    for a in args {
                        vals.push(self.expr(a));
                    }
                    let tys: Vec<Option<CTy>> = vals.iter().map(|(_, t)| t.clone()).collect();
                    let map = self.infer_generic(&f, &tys);
                    let Some(cname) = self.instantiate_generic(&name, &map, span) else {
                        return ("0".to_string(), None);
                    };
                    let sig = self.fns[&cname].clone();
                    let mut out = format!("lx_{cname}(");
                    for (i, (a, (x, at))) in args.iter().zip(vals.into_iter()).enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        let want = sig.params.get(i).cloned().unwrap_or(CTy::I32);
                        let x = self.closure_arg(a, x, &at, &want);
                        out.push_str(&x);
                    }
                    out.push(')');
                    return (out, Some(sig.ret));
                }
                let Some(sig) = self.fns.get(&name).cloned() else {
                    self.err("LX0250", format!("未知函数 `{name}`"), span);
                    return ("0".to_string(), None);
                };
                if let Some(ext) = self.externs.get(&name).cloned() {
                    return self.emit_extern_call(&ext, &sig, args, span);
                }
                // §16.2：async fn 调用只构造匿名 Future（GC 对象），不执行
                // 函数体；`.await` 才同步执行（决定 B 偏差）。参数打包进
                // GC 堆的 env 结构（实参类型 = 声明参数类型），结果槽内联
                // 在 lx_future 之后——await 把结果写进 GC 内存，经 future
                // 的根保持可达，与 spawn_thread 的句柄结果槽同理。
                if self.async_fns.contains(&name) {
                    // M7：suspending async fn 走 poll 状态机形态（lx_{name}_poll）
                    if self.suspending_fns.contains(&name) {
                        let call = Expr {
                            kind: ExprKind::Call {
                                callee: Box::new(Expr {
                                    kind: ExprKind::Path(vec![name.clone()]),
                                    span: callee.span,
                                }),
                                args: args.to_vec(),
                            },
                            span: callee.span,
                        };
                        return self.gen_async_future_expr(&call);
                    }
                    self.lambda_id += 1;
                    let id = self.lambda_id;
                    let tramp = format!("lx_async_tramp_{id}");
                    let ret = sig.ret.clone();
                    let ret_is_unit = ret == CTy::Unit;
                    // 参数类型先定，实参按它求值（字面量宽度/闭包推断依赖期望类型）
                    let mut arg_code = Vec::new();
                    for (i, a) in args.iter().enumerate() {
                        let want = sig.params.get(i).cloned().unwrap_or(CTy::I32);
                        let (x, at) = self.expr_expect(a, Some(want.clone()));
                        let x = self.closure_arg(a, x, &at, &want);
                        arg_code.push((want, x));
                    }
                    let env_layout = sig
                        .params
                        .iter()
                        .enumerate()
                        .map(|(i, t)| format!("{} f{};", t.c(), i))
                        .collect::<Vec<_>>()
                        .join(" ");
                    let (env_alloc, env_ptr) = if sig.params.is_empty() {
                        (String::new(), "(void *)0".to_string())
                    } else {
                        let inits = arg_code
                            .iter()
                            .enumerate()
                            .map(|(i, (_, x))| format!("    _e{id}->f{i} = {x};"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        (
                            format!(
                                "typedef struct {{ {env_layout} }} _fe{id};\n    _fe{id} *_e{id} = (_fe{id} *)lx_gc_alloc(sizeof(_fe{id}));\n    lx_gc_keep((void *)_e{id});\n{inits}\n"
                            ),
                            format!("(void *)_e{id}"),
                        )
                    };
                    // 返回 `()` 时没有结果槽，但 lx_future 本体仍要占 sizeof(lx_future)：
                    // 这里曾经发 `lx_gc_alloc(0)`，结果 0 字节块的写入（fn/env/
                    // cancelled/cancel 四个字段）直接踩坏堆——macOS 上被分配器
                    // 的富余量掩盖，glibc 上稳定报 sysmalloc assertion。
                    let ret_size_c = if ret_is_unit {
                        "sizeof(lx_future)".to_string()
                    } else {
                        format!("sizeof(lx_future) + sizeof({})", ret.c())
                    };
                    let code = format!(
                        "__extension__ ({{\n    lx_future *_f{id} = (lx_future *)lx_gc_alloc({ret_size_c});\n    lx_gc_keep((void *)_f{id});\n{env_alloc}    _f{id}->fn = &{tramp};\n    _f{id}->env = {env_ptr};\n    _f{id}->cancelled = 0;\n    _f{id}->cancel = (void (*)(void *))0;\n    _f{id};\n}})"
                    );
                    // trampoline：env 结构与调用点的 _fe{id} 同布局（都由 sig
                    // 参数类型生成），经 void* 传接
                    let call_args = if sig.params.is_empty() {
                        String::new()
                    } else {
                        sig.params
                            .iter()
                            .enumerate()
                            .map(|(i, _)| format!("a->f{i}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    let body = if ret_is_unit {
                        format!(
                            "    typedef struct {{ {env_layout} }} _ft{id};\n    _ft{id} *a = (_ft{id} *)env;\n    lx_{name}({call_args});\n    (void)ret;\n    return 0;\n"
                        )
                    } else {
                        let retc = ret.c();
                        format!(
                            "    typedef struct {{ {env_layout} }} _ft{id};\n    _ft{id} *a = (_ft{id} *)env;\n    {retc} _r = lx_{name}({call_args});\n    if (ret) {{ memcpy(ret, &_r, sizeof(_r)); }}\n    return 0;\n"
                        )
                    };
                    self.push_lambda(
                        tramp.clone(),
                        format!("int {tramp}(void *env, void *ret, void *w)"),
                        body,
                    );
                    return (code, Some(CTy::Future(Box::new(ret))));
                }
                let mut out = format!("lx_{name}(");
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    let want = sig.params.get(i).cloned().unwrap_or(CTy::I32);
                    // 期望类型先交给实参：闭包参数类型、整数字面量宽度都靠它推断
                    let (x, at) = self.expr_expect(a, Some(want.clone()));
                    let x = self.closure_arg(a, x, &at, &want);
                    out.push_str(&x);
                }
                out.push(')');
                (out, Some(sig.ret))
            }
        }
    }

    /// `extern fn` 调用：参数先全部求值落临时量（含 borrow 字符串的 `lx_gc_keep`），
    /// 再 `lx_gc_blocking_enter()` → 调 C 符号 → `lx_gc_blocking_exit()`（P15）。
    /// 整条调用包成 C 的语句表达式（GNU 扩展，本后端已普遍使用）。
    fn emit_extern_call(
        &mut self,
        ext: &ExternSig,
        sig: &FnSig,
        args: &[Expr],
        span: Span,
    ) -> (String, Option<CTy>) {
        let mut decls: Vec<String> = Vec::new();
        let mut keeps: Vec<String> = Vec::new();
        let mut cargs: Vec<String> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let want = sig.params.get(i).cloned().unwrap_or(CTy::I32);
            let kind = ext.kinds.get(i).copied().unwrap_or(ExternKind::Value);
            let (x, at) = self.expr_expect(a, Some(want.clone()));
            let x = coerce(&at, &want, x);
            match kind {
                ExternKind::BorrowStr => {
                    if want == CTy::Str {
                        let tmp = format!("_ffi_s{i}");
                        decls.push(format!("lx_str {tmp} = {x};"));
                        keeps.push(format!("lx_gc_keep((void *){tmp}.data);"));
                        cargs.push(format!("{tmp}.data"));
                        cargs.push(format!("{tmp}.len"));
                    } else {
                        let tmp = format!("_ffi_s{i}");
                        decls.push(format!("const lx_str *{tmp} = {x};"));
                        keeps.push(format!("lx_gc_keep((void *){tmp}->data);"));
                        cargs.push(format!("{tmp}->data"));
                        cargs.push(format!("{tmp}->len"));
                    }
                }
                _ => {
                    let tmp = format!("_ffi_a{i}");
                    decls.push(format!("{} {tmp} = {x};", want.c()));
                    cargs.push(tmp);
                }
            }
        }
        let ret = sig.ret.clone();
        let mut body = String::new();
        for d in &decls {
            body.push_str(&format!("    {d}\n"));
        }
        for k in &keeps {
            body.push_str(&format!("    {k}\n"));
        }
        body.push_str("    lx_gc_blocking_enter();\n");
        if ret == CTy::Unit {
            body.push_str(&format!("    {}({});\n", ext.symbol, cargs.join(", ")));
            body.push_str("    lx_gc_blocking_exit();\n");
            body.push_str("    (void)0;\n");
        } else {
            body.push_str(&format!(
                "    {} _ffi_r = {}({});\n",
                ret.c(),
                ext.symbol,
                cargs.join(", ")
            ));
            body.push_str("    lx_gc_blocking_exit();\n");
            body.push_str("    _ffi_r;\n");
        }
        let _ = span;
        (format!("__extension__ ({{\n{body}}})"), Some(ret))
    }

    /// 该 C 类型能否转成字符串（元组要求元素都可转）
    fn displayable(&self, t: &CTy) -> bool {
        match t {
            CTy::Str
            | CTy::Bool
            | CTy::I8
            | CTy::I16
            | CTy::I32
            | CTy::I64
            | CTy::Isize
            | CTy::Usize
            | CTy::U64
            | CTy::U8
            | CTy::U16
            | CTy::U32
            | CTy::F64
            | CTy::Char => true,
            CTy::Tuple(items) => items.iter().all(|i| self.displayable(i)),
            CTy::Named(n) => self
                .methods
                .contains_key(&(n.clone(), "to_string".to_string())),
            _ => false,
        }
    }

    /// 把 `x`（类型 `t` 的 C 左值）转成 `lx_str` 表达式
    fn display_of(&self, t: &CTy, x: &str) -> Option<String> {
        Some(match t {
            CTy::Str => x.to_string(),
            CTy::Bool => format!(
                "({x} ? ((lx_str){{ \"true\", INT64_C(4) }}) : ((lx_str){{ \"false\", INT64_C(5) }}))"
            ),
            // 窄整数打印必须先按自身宽度取回真值：C 的整型提升会把 `int8_t`
            // 的 -1 打成 -1（对）但把 `uint8_t` 的 255 打成 255（也对）；
            // 真正的坑是同型运算后的 int 结果（`200u8 + 200u8` = 400），
            // 所以这里强制再截断一次。
            CTy::I8 => format!("lx_str_from_i64((int64_t)(int8_t)({x}))"),
            CTy::I16 => format!("lx_str_from_i64((int64_t)(int16_t)({x}))"),
            CTy::I32 | CTy::I64 | CTy::Isize => format!("lx_str_from_i64((int64_t)({x}))"),
            CTy::Usize => format!("lx_str_from_u64({x})"),
            CTy::U64 => format!("lx_str_from_u64({x})"),
            CTy::U8 => format!("lx_str_from_i64((int64_t)(uint8_t)({x}))"),
            CTy::U16 => format!("lx_str_from_i64((int64_t)(uint16_t)({x}))"),
            CTy::U32 => format!("lx_str_from_i64((int64_t)(uint32_t)({x}))"),
            CTy::F64 => format!("lx_str_from_f64({x})"),
            CTy::Char => format!("lx_str_from_cp({x})"),
            CTy::Named(n) => {
                let sig = self.methods.get(&(n.clone(), "to_string".to_string()))?;
                if matches!(sig.self_kind, SelfKind::Value) {
                    format!("{n}_to_string({x})")
                } else {
                    format!("{n}_to_string(&{x})")
                }
            }
            CTy::Tuple(_) => format!("{}_to_string({x})", t.c()),
            _ => return None,
        })
    }

    /// 元组的 `to_string` 辅助函数：先出原型，函数体放在所有用户函数之后
    fn tuple_to_string_fns(&self) -> (String, String) {
        let mut protos = String::new();
        let mut defs = String::new();
        let mut order = self.tuple_order.clone();
        order.sort_by_key(|items| tuple_depth(items));
        for items in order {
            if !items.iter().all(|i| self.displayable(i)) {
                continue;
            }
            let name = tuple_name(&items);
            protos.push_str(&format!("static lx_str {name}_to_string({name} v);\n"));
            defs.push_str(&format!("static lx_str {name}_to_string({name} v) {{\n"));
            defs.push_str("    lx_str r = (lx_str){ \"(\", INT64_C(1) };\n");
            for (i, t) in items.iter().enumerate() {
                if i > 0 {
                    defs.push_str("    r = lx_str_concat(r, (lx_str){ \", \", INT64_C(2) });\n");
                }
                let Some(e) = self.display_of(t, &format!("v.f{i}")) else {
                    continue;
                };
                defs.push_str(&format!("    r = lx_str_concat(r, {e});\n"));
            }
            defs.push_str("    r = lx_str_concat(r, (lx_str){ \")\", INT64_C(1) });\n");
            defs.push_str("    return r;\n}\n");
        }
        (protos, defs)
    }

    /// 把任意 Display 值转成 `lx_str`，供模板插值与 `to_string` 复用。
    fn to_string_expr(&mut self, a: &Expr, x: String, t: CTy) -> String {
        match t {
            CTy::Str => x,
            CTy::Bool => format!(
                "(({x}) ? ((lx_str){{ \"true\", INT64_C(4) }}) : ((lx_str){{ \"false\", INT64_C(5) }}))"
            ),
            CTy::I8 => format!("lx_str_from_i64((int64_t)(int8_t)({x}))"),
            CTy::I16 => format!("lx_str_from_i64((int64_t)(int16_t)({x}))"),
            CTy::I32 | CTy::I64 | CTy::Isize => format!("lx_str_from_i64((int64_t)({x}))"),
            CTy::Usize => format!("lx_str_from_u64({x})"),
            CTy::U64 => format!("lx_str_from_u64({x})"),
            CTy::U8 => format!("lx_str_from_i64((int64_t)(uint8_t)({x}))"),
            CTy::U16 => format!("lx_str_from_i64((int64_t)(uint16_t)({x}))"),
            CTy::U32 => format!("lx_str_from_i64((int64_t)(uint32_t)({x}))"),
            CTy::F64 => format!("lx_str_from_f64({x})"),
            CTy::Char => format!("lx_str_from_cp({x})"),
            CTy::Tuple(_) => format!("{}_to_string({x})", t.c()),
            CTy::Named(n) => {
                if let Some(sig) = self
                    .methods
                    .get(&(n.clone(), "to_string".to_string()))
                    .cloned()
                {
                    let arg = if matches!(sig.self_kind, SelfKind::Value) {
                        x
                    } else if is_place_expr(a) {
                        format!("&{x}")
                    } else {
                        format!("&(({}[]){{ {x} }})[0]", n)
                    };
                    format!("{n}_to_string({arg})")
                } else {
                    self.err(
                        "LX0251",
                        format!("类型 `{n}` 没有实现 Display，不能插值"),
                        a.span,
                    );
                    "((lx_str){ \"\", INT64_C(0) })".into()
                }
            }
            other => {
                self.err("LX0251", format!("{} 不支持字符串插值", other.c()), a.span);
                "((lx_str){ \"\", INT64_C(0) })".into()
            }
        }
    }

    fn print_call(&mut self, args: &[Expr], newline: bool) -> String {
        let mut fmt = String::new();
        let mut vals: Vec<(String, CTy)> = Vec::new();
        let mut decls: Vec<String> = Vec::new();
        let id = self.block_id;
        self.block_id += 1;
        for (i, a) in args.iter().enumerate() {
            let (x, t) = self.expr(a);
            let t = t.unwrap_or(CTy::I32);
            let mut value = (x, t);
            // `char` 是 32 位码点，`%c` 只吐一个字节；先编码成 UTF-8 再走字符串路径
            if value.1 == CTy::Char {
                value = (format!("lx_str_from_cp({})", value.0), CTy::Str);
            }
            // 自定义类型走 Display：调用它的 to_string
            if let CTy::Named(n) = &value.1 {
                if let Some(sig) = self
                    .methods
                    .get(&(n.clone(), "to_string".to_string()))
                    .cloned()
                {
                    let arg = if matches!(sig.self_kind, SelfKind::Value) {
                        value.0.clone()
                    } else if is_place_expr(a) {
                        format!("&{}", value.0)
                    } else {
                        format!("&(({n}[]){{ {} }})[0]", value.0)
                    };
                    value = (format!("{n}_to_string({arg})"), CTy::Str);
                }
            }
            // 元组走逐元素拼接的辅助函数
            if let CTy::Tuple(_) = &value.1 {
                value = (format!("{}_to_string({})", value.1.c(), value.0), CTy::Str);
            }
            if value.1 == CTy::Str {
                // 先求值到临时变量，避免 `printf` 为了 len/data 重复求值表达式。
                let var = format!("_ps{id}_{i}");
                decls.push(format!("lx_str {var} = {};", value.0));
                fmt.push_str("%.*s");
                vals.push((var, CTy::Str));
                continue;
            }
            fmt.push_str(match value.1 {
                // 窄整数在 printf 变参里都会被提升成 `int`，所以统一 `%d`
                CTy::I8 | CTy::I16 | CTy::U8 | CTy::U16 => "%d",
                CTy::I32 => "%d",
                CTy::U32 => "%u",
                CTy::I64 | CTy::Isize => "%lld",
                CTy::U64 | CTy::Usize => "%llu",
                CTy::F64 => "%g",
                CTy::Bool => "%s",
                CTy::Unit => "",
                _ => {
                    self.err(
                        "LX0251",
                        "`print`/`println` 暂不支持该类型（自定义类型需要 `impl Display` 提供 `to_string`）",
                        Span::default(),
                    );
                    ""
                }
            });
            vals.push(value);
        }
        if newline {
            fmt.push_str("\\n");
        }
        let mut printf = format!("printf(\"{fmt}\"");
        for (x, t) in vals {
            printf.push_str(", ");
            if t == CTy::Bool {
                printf.push_str(&format!("({x} ? \"true\" : \"false\")"));
            } else if t == CTy::Str {
                printf.push_str(&format!("(int)({x}).len, ({x}).data"));
            } else if matches!(t, CTy::I64 | CTy::Isize) {
                // LP64 平台上 `int64_t` 是 `long`，直接配 `%lld` 会告警
                // （Linux 的 -Wformat 会点名），这里统一显式转 `long long`。
                printf.push_str(&format!("(long long)({x})"));
            } else if t == CTy::U64 || t == CTy::Usize {
                printf.push_str(&format!("(unsigned long long)({x})"));
            } else {
                printf.push_str(&x);
            }
        }
        printf.push(')');
        if decls.is_empty() {
            printf
        } else {
            format!(
                "__extension__ ({{ {} {}; (void)0; }})",
                decls.join(" "),
                printf
            )
        }
    }
}

fn arm_value(body: &str, bt: &Option<CTy>, ret_ty: &Option<CTy>) -> String {
    match ret_ty {
        Some(r) => format!("m_val = {};", coerce(bt, r, body.to_string())),
        None => format!("{};", body),
    }
}

/// 分支体 + 末尾析构块；没有析构时不留空行
/// 变体载荷的初始化项：`()` 载荷没有数据，占位字段写 0（C 里没有 `void` 字段）
fn variant_field_init(name: &str, fty: &CTy, value: String) -> String {
    if *fty == CTy::Unit {
        format!(".{name} = 0")
    } else {
        format!(".{name} = {value}")
    }
}

fn join_drops(body: String, drops: &str) -> String {
    let d = drops.trim_end();
    if d.is_empty() {
        body
    } else {
        format!("{body}\n{d}")
    }
}

/// 以 `self` 为根的静态字段路径；动态索引/调用一律返回 None（§7.1）。
fn self_field_path(e: &Expr) -> Option<Vec<String>> {
    match &e.kind {
        ExprKind::SelfExpr => Some(Vec::new()),
        ExprKind::Field { base, name } => {
            let mut p = self_field_path(base)?;
            p.push(name.clone());
            Some(p)
        }
        ExprKind::Group(x) => self_field_path(x),
        _ => None,
    }
}

fn collect_self_moves_block(b: &Block, out: &mut Vec<Vec<String>>) {
    for st in &b.stmts {
        collect_self_moves_stmt(st, out);
    }
}

fn collect_self_moves_stmt(st: &Stmt, out: &mut Vec<Vec<String>>) {
    match &st.kind {
        StmtKind::Let { init, .. } => {
            if let Some(p) = self_field_path(init)
                && !p.is_empty()
            {
                out.push(p);
            }
            collect_self_moves_expr(init, out);
        }
        StmtKind::Expr { expr, .. } => collect_self_moves_expr(expr, out),
        StmtKind::Assign { value, .. } => collect_self_moves_expr(value, out),
        StmtKind::Defer(e) | StmtKind::ErrDefer(e) => collect_self_moves_expr(e, out),
        StmtKind::Return(Some(e)) | StmtKind::Break(Some(e)) => collect_self_moves_expr(e, out),
        StmtKind::While { cond, body } => {
            collect_self_moves_expr(cond, out);
            collect_self_moves_block(body, out);
        }
        StmtKind::Loop(body) => collect_self_moves_block(body, out),
        StmtKind::For { iter, body, .. } => {
            collect_self_moves_expr(iter, out);
            collect_self_moves_block(body, out);
        }
        _ => {}
    }
}

fn collect_self_moves_expr(e: &Expr, out: &mut Vec<Vec<String>>) {
    match &e.kind {
        ExprKind::Block(b) | ExprKind::Loop(b) => collect_self_moves_block(b, out),
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            collect_self_moves_expr(cond, out);
            collect_self_moves_block(then_block, out);
            if let Some(e) = else_ {
                collect_self_moves_expr(e, out);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            collect_self_moves_expr(scrutinee, out);
            for a in arms {
                if let Some(g) = &a.guard {
                    collect_self_moves_expr(g, out);
                }
                collect_self_moves_expr(&a.body, out);
            }
        }
        ExprKind::Closure { body, .. } => match body {
            ClosureBody::Expr(x) => collect_self_moves_expr(x, out),
            ClosureBody::Block(b) => collect_self_moves_block(b, out),
        },
        ExprKind::Call { callee, args } => {
            collect_self_moves_expr(callee, out);
            for a in args {
                collect_self_moves_expr(a, out);
            }
        }
        ExprKind::Binary { lhs, rhs, .. } => {
            collect_self_moves_expr(lhs, out);
            collect_self_moves_expr(rhs, out);
        }
        ExprKind::StructLit { fields, rest, .. } => {
            for f in fields {
                if let Some(v) = &f.value {
                    collect_self_moves_expr(v, out);
                }
            }
            if let Some(r) = rest {
                collect_self_moves_expr(r, out);
            }
        }
        ExprKind::Array(items) | ExprKind::Tuple(items) => {
            for i in items {
                collect_self_moves_expr(i, out);
            }
        }
        ExprKind::Unary { expr, .. } => collect_self_moves_expr(expr, out),
        ExprKind::Index { base, index } => {
            collect_self_moves_expr(base, out);
            collect_self_moves_expr(index, out);
        }
        ExprKind::Try(x) => collect_self_moves_expr(x, out),
        ExprKind::Cast { expr, .. } => collect_self_moves_expr(expr, out),
        ExprKind::Group(x) => collect_self_moves_expr(x, out),
        _ => {}
    }
}

/// 值位置表达式以哪个局部量为根（`a`、`a.b`、`a.b.c`），动态索引不算。
fn place_root(e: &Expr) -> Option<(String, Vec<String>)> {
    match &e.kind {
        ExprKind::Path(p) if p.len() == 1 => Some((p[0].clone(), Vec::new())),
        ExprKind::Field { base, name } => {
            let (root, mut path) = place_root(base)?;
            path.push(name.clone());
            Some((root, path))
        }
        ExprKind::Group(x) => place_root(x),
        _ => None,
    }
}

/// 生成 extern fn 的 C 声明（C99 原型）：
/// - `borrow` 的 `str`/`&str` 拆成 `const char *aN, int64_t aN_len`（P4 方案 B）；
/// - 其余按 CTy 的 C 类型直接发（`Ptr<T>` 统一 `void*`）。
fn extern_c_decl(ext: &ExternSig) -> String {
    let mut ps: Vec<String> = Vec::new();
    for (i, (t, k)) in ext.params.iter().zip(ext.kinds.iter()).enumerate() {
        match k {
            ExternKind::BorrowStr => {
                ps.push(format!("const char *a{i}"));
                ps.push(format!("int64_t a{i}_len"));
            }
            _ => ps.push(format!("{} a{i}", t.c())),
        }
    }
    let params = if ps.is_empty() {
        "void".to_string()
    } else {
        ps.join(", ")
    };
    format!("extern {} {}({});", ext.ret.c(), ext.symbol, params)
}

fn fn_params(sig: &FnSig) -> String {
    if sig.params.is_empty() {
        return "void".into();
    }
    sig.params
        .iter()
        .enumerate()
        .map(|(i, t)| match t {
            CTy::Array(elem, _) => format!("{} a{i}[]", elem.c()),
            _ => format!("{} a{i}", t.c()),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn method_params(self_ty: &str, sig: &MethodSig) -> String {
    let mut parts = Vec::new();
    match sig.self_kind {
        SelfKind::Value => parts.push(format!("{self_ty} v_self")),
        SelfKind::Ref => parts.push(format!("const {self_ty} *v_self")),
        SelfKind::RefMut => parts.push(format!("{self_ty} *v_self")),
        SelfKind::Static => {}
    }
    for (i, t) in sig.params.iter().enumerate() {
        parts.push(match t {
            CTy::Array(elem, _) => format!("{} a{i}[]", elem.c()),
            _ => format!("{} a{i}", t.c()),
        });
    }
    parts.join(", ")
}

/// 隐式转换：只在需要收窄/提升时加 C 强转
/// 数组变量的初始化器只能是花括号列表：表达式臂把 `[1, 2, 3]` 生成成复合字面量
/// `((int32_t[3]){1, 2, 3})`（它是左值、能取地址，别处都要这个形态），但
/// `int32_t v[3] = ((int32_t[3]){...});` 在 GCC 下直接报
/// "array initialized from non-constant array expression"（clang 当扩展放过）。
/// 这里把同型的复合字面量剥成花括号，只在变量声明的初始化位置用。
fn array_init_brace(e: &str, elem: &CTy, n: usize) -> Option<String> {
    let pfx = format!("(({}[{}]){{", elem.c(), n);
    if e.starts_with(&pfx) && e.ends_with("})") {
        Some(format!("{{{}}}", &e[pfx.len()..e.len() - 2]))
    } else {
        None
    }
}

/// 窄整数右值落地：掩码取值再翻转符号位，不依赖「越界强转」的实现定义行为。
/// `uint8_t` 与 `int8_t` 的转换在 C 里对越界值是 implementation-defined，
/// 先在 `uint64_t` 上截位、再做一次「异或符号位 - 偏移」就完全在定义域内。
fn narrow_wrap(t: &CTy, x: &str) -> String {
    match t {
        CTy::U8 => format!("((uint8_t)((uint64_t)({x}) & UINT64_C(0xFF)))"),
        CTy::U16 => format!("((uint16_t)((uint64_t)({x}) & UINT64_C(0xFFFF)))"),
        CTy::I8 => format!(
            "((int8_t)((int64_t)(((uint64_t)({x}) & UINT64_C(0xFF)) ^ UINT64_C(0x80)) - 128))"
        ),
        CTy::I16 => format!(
            "((int16_t)((int64_t)(((uint64_t)({x}) & UINT64_C(0xFFFF)) ^ UINT64_C(0x8000)) - 32768))"
        ),
        other => format!("(({}){})", other.c(), x),
    }
}

/// `as` 到整数类型：加宽/同宽直接强转（定义域内可逆），收窄走掩码。
fn int_cast(to: &CTy, x: &str) -> String {
    match to {
        CTy::I8 | CTy::I16 | CTy::U8 | CTy::U16 => narrow_wrap(to, x),
        other => format!("(({}){})", other.c(), x),
    }
}

/// 整数字面量的 C 形态：`i64` 用 `INT64_C` 避开 `int` 溢出，其余用裸数字
/// （窄宽度装得进 `int`，落地时由声明类型截断）。
/// 二元运算两侧的共同类型：与 sema 的 `promote_numeric` 一一对应（SPEC §12）。
///
/// 只有三条：同型不动；浮点参与取 `f64`；两侧同为整数且**同符号**时取宽的那个
/// （同宽时 `isize`/`usize` 优先，与 `wide_int_union` 的口径一致）。
/// 符号混合返回 `None`——sema 已经拒了，这里不替它猜。
fn promote_cty(a: &CTy, b: &CTy) -> Option<CTy> {
    if a == b {
        return Some(a.clone());
    }
    if a == &CTy::F64 || b == &CTy::F64 {
        return if a.is_num() && b.is_num() {
            Some(CTy::F64)
        } else {
            None
        };
    }
    let (wa, sa) = int_width(a)?;
    let (wb, sb) = int_width(b)?;
    if sa != sb {
        return None;
    }
    if wa != wb {
        return Some(if wa > wb { a.clone() } else { b.clone() });
    }
    // 同宽同符号但名字不同：只有 `i64`/`isize` 与 `u64`/`usize` 两组
    let prefer = if sa { CTy::Isize } else { CTy::Usize };
    Some(if a == &prefer {
        a.clone()
    } else if b == &prefer {
        b.clone()
    } else {
        a.clone()
    })
}

/// 整数类型的 (位宽, 是否有符号)；非整数返回 `None`。
fn int_width(t: &CTy) -> Option<(u32, bool)> {
    Some(match t {
        CTy::I8 => (8, true),
        CTy::I16 => (16, true),
        CTy::I32 => (32, true),
        CTy::I64 | CTy::Isize => (64, true),
        CTy::U8 => (8, false),
        CTy::U16 => (16, false),
        CTy::U32 => (32, false),
        CTy::U64 | CTy::Usize => (64, false),
        _ => return None,
    })
}

/// 无后缀整数字面量：会跟随对面类型落地，也是 sema 侧 `num_pair` 的判定依据。
fn is_bare_int_lit(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Int { suffix: None, .. })
}

fn int_literal(digits: &str, t: &CTy) -> String {
    if matches!(t, CTy::I64 | CTy::Isize) {
        format!("INT64_C({digits})")
    } else if matches!(t, CTy::U64 | CTy::Usize) {
        format!("UINT64_C({digits})")
    } else {
        digits.to_string()
    }
}

/// 64 位整数族：`i64`/`isize`/`usize` 在语义上同族（混算保持族内类型、
/// impl 表键独立），但 C 表示已分家——`usize` 落 `uint64_t`，其余两个
/// 落 `int64_t`。族内互转是位模式恒等（C 隐式转换安全）。
fn is_wide_int(t: &CTy) -> bool {
    matches!(t, CTy::I64 | CTy::Isize | CTy::Usize)
}

/// 同族混算的结果类型：同类型保持本类型；否则 `isize` > `usize` > `i64`。
/// 三种都落 `int64_t`，所以发出去的 C 文本与改前（一律 `i64`）逐字相同，
/// 只有静态类型更精确——这样 `let n: usize = 1; (n + 1).abs()` 之类也能找到
/// `impl usize` 的方法。
fn wide_int_union(a: &CTy, b: &CTy) -> Option<CTy> {
    if !is_wide_int(a) && !is_wide_int(b) {
        return None;
    }
    if a == b {
        return Some(a.clone());
    }
    if *a == CTy::Isize || *b == CTy::Isize {
        return Some(CTy::Isize);
    }
    if *a == CTy::Usize || *b == CTy::Usize {
        return Some(CTy::Usize);
    }
    Some(CTy::I64)
}

fn coerce(from: &Option<CTy>, to: &CTy, x: String) -> String {
    match (from, to) {
        (Some(a), b) if a == b => x,
        // `i64`/`isize`/`usize` 共用 `int64_t`：互转在 C 侧是恒等转换
        (Some(a), b) if is_wide_int(a) && is_wide_int(b) => x,
        // 目标收窄：一律走掩码截断，别把实现定义留给 C 的隐式转换
        (_, b) if b.is_narrow_int() => narrow_wrap(b, &x),
        // 窄类型提升到更宽的类型：C 的整型提升方向正确，不需要显式强转
        (Some(a), _) if a.is_narrow_int() => x,
        // 字面量与窄类型提升：C 侧隐式转换即可，不需要显式强转
        (Some(CTy::I32), CTy::F64)
        | (Some(CTy::I32), CTy::I64)
        | (Some(CTy::I32), CTy::Isize)
        | (Some(CTy::I32), CTy::Usize)
        | (Some(CTy::I32), CTy::U32)
        | (Some(CTy::I32), CTy::U64)
        | (Some(CTy::U32), CTy::F64)
        | (Some(CTy::U32), CTy::I64)
        | (Some(CTy::U32), CTy::Isize)
        | (Some(CTy::U32), CTy::Usize)
        | (Some(CTy::U32), CTy::U64) => x,
        (Some(CTy::F64), CTy::I32) => format!("((int32_t){x})"),
        (Some(CTy::F64), CTy::U32) => format!("((uint32_t){x})"),
        (Some(CTy::F64), CTy::I64 | CTy::Isize) => format!("((int64_t){x})"),
        (Some(CTy::F64), CTy::Usize) => format!("((uint64_t){x})"),
        (Some(CTy::F64), CTy::U64) => format!("((uint64_t){x})"),
        (Some(CTy::I64 | CTy::Isize | CTy::Usize), CTy::I32) => format!("((int32_t){x})"),
        (Some(CTy::I64 | CTy::Isize | CTy::Usize), CTy::U32) => format!("((uint32_t){x})"),
        (Some(CTy::I64 | CTy::Isize | CTy::Usize), CTy::U64) => format!("((uint64_t){x})"),
        (Some(CTy::U32), CTy::I32) => format!("((int32_t){x})"),
        (Some(CTy::U64), CTy::I32) => format!("((int32_t){x})"),
        (Some(CTy::U64), CTy::U32) => format!("((uint32_t){x})"),
        _ => x,
    }
}

fn c_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out
}

/// `char` 字面量的 C 形式。`char` 是 32 位码点，所以只有 ASCII 可打印区用
/// C 字符字面量（生成出来的 C 好读），其余一律写 `UINT32_C(0x…)`：C 的
/// `'\x4E2D'` 是实现定义的多字符常量，塞不下 > 0xFF 的码点（`'中'` 曾因此
/// 生成非法 C，cc 直接拒）。
fn c_char_lit(c: char) -> String {
    let cp = c as u32;
    if (0x20..=0x7E).contains(&cp) {
        format!("'{}'", c_ascii_escape(c))
    } else {
        format!("UINT32_C(0x{cp:X})")
    }
}

/// 只处理 ASCII 可打印字符的转义（`c_char_lit` 的非 ASCII 分支不经过这里）。
fn c_ascii_escape(c: char) -> String {
    match c {
        '\'' => "\\'".to_string(),
        '\\' => "\\\\".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse_program;

    fn gen_c(src: &str) -> (String, Vec<Diag>) {
        let mut diags = Vec::new();
        let toks = lex(src, &mut diags);
        let prog = parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "语法错误：{diags:?}");
        generate(&prog)
    }

    /// 站点编号由发射顺序决定，断言不应当耦合具体编号——这里按「语句内容」找
    /// 包着它的 `LX_GUARD(rep, <site>, ...)`，返回站点编号（§9.3）
    fn guard_site(c: &str, rep: &str, needle: &str) -> Option<u16> {
        let pfx = format!("LX_GUARD({rep}, ");
        for line in c.lines() {
            let line = line.trim();
            let Some(rest) = line.strip_prefix(&pfx) else {
                continue;
            };
            let Some((site, tail)) = rest.split_once(", ") else {
                continue;
            };
            if tail.contains(needle) {
                return site.parse().ok();
            }
        }
        None
    }

    /// C14：多文件程序切成「运行库 + 头文件 + 每模块一个单元」
    #[test]
    fn split_puts_each_module_in_its_own_unit() {
        let src = "fn main() {\n    print(util::square(3))\n}\n\
                   mod util {\n    pub fn square(x: i32): i32 { x * x }\n}\n";
        let mut diags = Vec::new();
        let toks = lex(src, &mut diags);
        let prog = parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "语法错误：{diags:?}");
        let (files, d) = generate_split(&prog, None, &default_loc);
        assert!(d.is_empty(), "实际：{d:?}");
        let keys: Vec<&str> = files.units.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"util"), "模块单元缺失：{keys:?}");
        assert!(keys.contains(&""), "包根单元缺失：{keys:?}");
        assert!(keys.contains(&"*entry"), "入口单元缺失：{keys:?}");

        let util = &files
            .units
            .iter()
            .find(|(k, _)| k == "util")
            .expect("util 单元")
            .1;
        assert!(util.contains("lx_util__square"), "{util}");
        assert!(
            !util.contains("static int32_t lx_util__square"),
            "切分后用户函数不能带 static：{util}"
        );
        // 头文件里有跨单元原型，且不含函数体
        assert!(
            files.prog_header.contains("lx_util__square("),
            "{}",
            files.prog_header
        );
        assert!(
            !files.prog_header.contains("return x * x"),
            "{}",
            files.prog_header
        );
        // 运行库外置：.c 里没有 static 定义，头文件里没有函数体
        assert!(
            files.rt_source.starts_with("#include \"lx_rt.h\""),
            "{}",
            files.rt_source
        );
        assert!(
            !files.rt_source.contains("static void *lx_gc_new"),
            "{}",
            files.rt_source
        );
        assert!(
            files.rt_header.contains("lx_gc_new(size_t n);"),
            "{}",
            files.rt_header
        );
        assert!(files.rt_header.contains("extern"), "{}", files.rt_header);
    }

    #[test]
    fn test_mode_emits_named_dispatch() {
        let mut diags = Vec::new();
        let toks = lex("#[test]\nfn adds() {\n    assert(1 == 1)\n}\n", &mut diags);
        let prog = parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "语法错误：{diags:?}");
        let (c, d) = generate_tests(&prog, &["adds".to_string()]);
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("static int lx_test_dispatch"), "{c}");
        assert!(c.contains("lx_adds();"), "应调用测试函数：{c}");
        assert!(c.contains("puts(\"adds\")"), "应支持 --list：{c}");
        assert!(!c.contains("lx_main();"), "测试模式不应调用用户 main");
    }

    #[test]
    fn emits_c_for_scalars() {
        let (c, d) = gen_c(
            "fn add(a: i32, b: i32): i32 { a + b }\n\
             fn main() {\n\
                 let x = 2\n\
                 print(add(x, 3))\n\
                 println(add(x, 4))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("static int32_t lx_add"));
        assert!(c.contains("printf(\"%d\""), "print 不应带换行");
        assert!(c.contains("printf(\"%d\\n\""), "println 应带换行");
        // 入口收参数：`args()` 要用 `argc/argv`（程序名在 runtime 侧跳过）
        assert!(c.contains("int main(int argc, char **argv)"));
    }

    #[test]
    fn map_iterators_carry_the_table_and_skip_dead_buckets() {
        let (c, d) = gen_c(
            "fn main() {\n\
                let mut m: Map<i32, str> = Map::new()\n\
                m.insert(1, \"a\")\n\
                m.remove(1)\n\
                let ks = m.keys().collect()\n\
                let ps = m.pairs().collect()\n\
                let vs = m.values().count()\n\
                println(ks.len())\n\
            }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("typedef struct { lx_map_i32_s src; int64_t i; } lx_is"),
            "状态结构应内嵌表句柄：{c}"
        );
        assert!(
            c.contains("if (s->src.st[_j] == 1)"),
            "应跳过空槽与墓碑：{c}"
        );
        assert!(
            c.contains(".f0 = s->src.keys[_j], .f1 = s->src.vals[_j]"),
            "pairs 应吐出键值元组：{c}"
        );
        assert!(
            c.contains("*out = s->src.vals[_j]"),
            "values 应取值数组：{c}"
        );
    }

    #[test]
    fn slice_combinators_expand_on_the_slice_handle() {
        let (c, d) = gen_c(
            "fn main() {\n\
                let mut v: Vec<i32> = Vec::new()\n\
                v.push(4)\n\
                let s = &v[0..1]\n\
                let t = s.map((x) => x + 1)\n\
                let u = s.iter().filter((x) => x > 1).collect()\n\
                println(t.len())\n\
            }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_slice_i32 _src"),
            "组合子应以切片句柄展开：{c}"
        );
        assert!(
            c.contains("typedef struct { lx_slice_i32 src; int64_t i; } lx_is"),
            "切片迭代器状态应存句柄副本：{c}"
        );
        assert!(
            c.contains("lx_vec_i32_push(&_out"),
            "切片组合子的结果应落进新 Vec：{c}"
        );
    }

    #[test]
    fn zip_takes_vec_or_slice_on_either_side() {
        let (c, d) = gen_c(
            "fn main() {\n\
                let mut v: Vec<i32> = Vec::new()\n\
                v.push(1)\n\
                let a = [9, 8]\n\
                let r = &a[..]\n\
                let z = v.zip(r)\n\
                let s = &v[0..2]\n\
                let mut w: Vec<i32> = Vec::new()\n\
                w.push(7)\n\
                let y = s.zip(w)\n\
                println(z.len())\n\
            }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_slice_i32 _osrc"),
            "Vec 作接收者时 zip 的另一方可以是切片：{c}"
        );
        assert!(
            c.contains("lx_vec_i32 _osrc"),
            "切片作接收者时 zip 的另一方可以是 Vec：{c}"
        );
    }

    #[test]
    fn shadow_rebind_in_same_scope_gets_new_slot() {
        // 同一作用域重复绑定是语言允许的，但 C 不能有两个同名声明——
        // 哪怕类型相同（`int32_t v_a` 写两遍）也是 redefinition。
        let (c, d) = gen_c(
            "fn main() {\n\
                let a = 1\n\
                let b = a\n\
                let a = true\n\
                let m: i32 = 4\n\
                let m = m * 2\n\
                println(b)\n\
                println(a)\n\
                println(m)\n\
            }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert_eq!(c.matches("int32_t v_a = 1;").count(), 1);
        assert!(!c.contains("bool v_a = "), "shadow 复用了同名 C 变量：{c}");
        assert!(c.contains("bool v_a_r"), "重复绑定应换名：{c}");
        // 读侧必须跟着换名，而 shadow 之前那次读取仍指旧槽
        assert!(c.contains("printf(\"%s\\n\", (v_a_r"), "读不到新槽位：{c}");
        assert!(c.contains("(v_m * 2)"), "初始化仍应读上一个绑定：{c}");
        assert!(
            c.contains("printf(\"%d\\n\", v_m_r"),
            "自引用 shadow 后要读新槽：{c}"
        );
    }

    #[test]
    fn nested_block_bindings_do_not_leak_out() {
        // 块结束后必须把类型表恢复回去：否则块外的同名变量会按块内的类型打印，
        // 值直接错（曾把整数 1 打成 "true"）。
        let (c, d) = gen_c(
            "fn main() {\n\
                let x = 1\n\
                { let x = true }\n\
                println(x)\n\
            }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("printf(\"%d\\n\", v_x)"),
            "块内绑定污染了外层类型：{c}"
        );
    }

    #[test]
    fn emits_c_for_struct_and_method() {
        let (c, d) = gen_c(
            "struct Point { x: f64, y: f64 }\n\
             impl Point {\n\
                 fn norm(&self): f64 { self.x * self.x + self.y * self.y }\n\
             }\n\
             fn main() {\n\
                 let mut p = Point { x: 3.0, y: 4.0 }\n\
                 p.x = 1.0\n\
                 print(p.norm())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct Point"));
        assert!(c.contains("Point_norm"));
        assert!(c.contains("v_self->x"));
    }

    #[test]
    fn emits_c_for_enum_and_match() {
        let (c, d) = gen_c(
            "struct P { x: f64 }\n\
             enum E { A(P, f64), B, }\n\
             impl E {\n\
                 fn score(&self): f64 {\n\
                     match self {\n\
                         E::A(_, r) => r,\n\
                         E::B => 0.0,\n\
                     }\n\
                 }\n\
             }\n\
             fn main() {\n\
                 let a = E::A(P { x: 1.0 }, 2.0)\n\
                 print(a.score())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct E"));
        assert!(c.contains("union"));
        assert!(c.contains("switch (m_scrut.tag)"));
        assert!(c.contains(".u.A"));
    }

    #[test]
    fn match_guard_falls_through_to_next_arm() {
        let (c, d) = gen_c(
            "enum Sign { Neg(i32), Zero, Pos(i32), }\n\
             fn classify(s: Sign): i32 {\n\
                 match s {\n\
                     Sign::Neg(n) if n < 0 => 0 - n,\n\
                     Sign::Neg(n) => n,\n\
                     Sign::Pos(n) if n > 0 => n,\n\
                     Sign::Pos(_) => 0,\n\
                     Sign::Zero => 0,\n\
                 }\n\
             }\n\
             fn main() {\n\
                 println(classify(Sign::Pos(5)))\n\
                 println(classify(Sign::Neg(-3)))\n\
                 println(classify(Sign::Pos(-2)))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            !c.contains("switch (m_scrut.tag)"),
            "有守卫时应使用 if 链：{c}"
        );
        assert!(c.contains("(m_scrut).tag == 0"), "应按 tag 判断：{c}");
        assert!(c.contains("if (v_n < 0)"), "应生成守卫条件：{c}");
        assert!(c.contains("goto m_end_"), "每个分支执行完应跳到末尾：{c}");
    }

    #[test]
    fn nested_variant_pattern_checks_inner_tag() {
        let (c, d) = gen_c(
            "enum Inner { A(i32), B, }\n\
             enum Outer { Wrap(Inner), Empty, }\n\
             fn pick(o: Outer): i32 {\n\
                 match o {\n\
                     Outer::Wrap(Inner::A(v)) => v,\n\
                     Outer::Wrap(Inner::B) => 0 - 1,\n\
                     Outer::Empty => 0 - 2,\n\
                 }\n\
             }\n\
             fn main() { println(pick(Outer::Wrap(Inner::A(5)))) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("(m_scrut).tag == 0 && ((m_scrut).u.Wrap.f0).tag == 0"),
            "嵌套模式应把两层 tag 用 && 串起来：{c}"
        );
        assert!(
            c.contains("v_v = ((m_scrut).u.Wrap.f0).u.A.f0"),
            "内层字段应彻底展开：{c}"
        );
    }

    #[test]
    fn nested_pattern_with_guard() {
        let (c, d) = gen_c(
            "enum Inner { A(i32), B, }\n\
             enum Outer { Wrap(Inner), Empty, }\n\
             fn pick(o: Outer): i32 {\n\
                 match o {\n\
                     Outer::Wrap(Inner::A(v)) if v > 10 => v * 2,\n\
                     Outer::Wrap(Inner::A(v)) => v,\n\
                     _ => 0,\n\
                 }\n\
             }\n\
             fn main() { println(pick(Outer::Wrap(Inner::A(20)))) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("if (v_v > 10)"),
            "守卫条件应作用在内层绑定上：{c}"
        );
        assert!(
            !c.contains("switch (m_scrut.tag)"),
            "嵌套 + 守卫必须走 if 链：{c}"
        );
    }

    #[test]
    fn for_loop_over_open_range_starts_at_zero() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut sum = 0\n\
                 for i in ..4 { sum += i }\n\
                 println(sum)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("= 0; v_i < 4;"), "`..4` 应从 0 开始：{c}");
    }

    #[test]
    fn for_loop_range_end_follows_len_type() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let a = [5, 6, 7]\n\
                 let mut total = 0\n\
                 for i in 0..a.len() { total += a[i] }\n\
                 println(total)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("int64_t v_i"),
            "`0..len()` 的循环变量应是 int64_t：{c}"
        );
    }

    #[test]
    fn monomorphizes_generic_function() {
        let (c, d) = gen_c(
            "fn id<T>(v: T): T { v }\n\
             fn main() {\n\
                 print(id(3))\n\
                 print(id(2.5))\n\
                 print(id(\"s\"))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("static int32_t lx_id__i32"));
        assert!(c.contains("static double lx_id__f64"));
        assert!(c.contains("static lx_str lx_id__s"));
        assert!(c.contains("lx_id__i32(v_3)") || c.contains("lx_id__i32(3)"));
        assert!(
            c.matches("static int32_t lx_id__i32").count() >= 2,
            "应有前向声明+定义"
        );
    }

    #[test]
    fn generic_call_inside_generic_function() {
        let (c, d) = gen_c(
            "fn show<T: Display>(v: T) { print(v) }\n\
             fn twice<T: Display>(v: T) { show(v) show(v) }\n\
             fn main() { twice(1) twice(\"x\") }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_twice__i32"));
        assert!(c.contains("lx_twice__s"));
        assert!(c.contains("lx_show__i32"));
        assert!(c.contains("lx_show__s"));
    }

    #[test]
    fn monomorphizes_generic_struct() {
        let (c, d) = gen_c(
            "struct Pair<T> { a: T, b: T }\n\
             fn mk<T>(x: T, y: T): Pair<T> { Pair { a: x, b: y } }\n\
             fn main() {\n\
                 let p: Pair<i32> = Pair { a: 1, b: 2 }\n\
                 print(p.b)\n\
                 let q = mk(2.5, 3.5)\n\
                 print(q.b)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct Pair__i32"));
        assert!(c.contains("typedef struct Pair__f64"));
        assert!(c.contains("((Pair__i32){"));
        assert!(c.contains("static Pair__f64 lx_mk__f64"));
        assert!(
            !c.contains("typedef struct Pair {"),
            "不应生成未特化的 Pair"
        );
    }

    #[test]
    fn monomorphizes_method_own_type_param() {
        let (c, d) = gen_c(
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
                 let r = Pair { a: 1, b: 2 }\n\
                 let s = r.map((v) => v * 2)\n\
                 println(s.a)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("Pair__i32__f64_map"));
        assert!(c.contains("static Pair__f64 Pair__i32__f64_map"));
        assert!(c.contains("Pair__i32__i32_map"), "闭包实参应推断出 U=i32");
        assert!(
            c.contains("lx_fnwrap"),
            "普通函数需要 thunk 包成 lx_closure"
        );
        assert!(c.contains("lx_lambda"), "闭包字面量应生成 lambda");
    }

    #[test]
    fn free_fn_arg_to_closure_param_gets_thunk() {
        // 普通函数名传给 fn(...) 形参：必须包成带 void* env 的 thunk，
        // 不能把 `int32_t (int32_t)` 直接塞进 lx_closure。
        let (c, d) = gen_c(
            "fn apply(f: fn(i32): i32, x: i32): i32 { f(x) }\n\
             fn square(x: i32): i32 { x * x }\n\
             fn main() { println(apply(square, 3)) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_fnwrap"),
            "普通函数实参要包成 lx_closure thunk"
        );
        assert!(
            !c.contains("lx_apply(lx_square"),
            "函数指针不能直接当 lx_closure 实参：{c}"
        );

        // 泛型函数特化之后同样要包 thunk
        let (c2, d2) = gen_c(
            "fn apply<T>(f: fn(T): T, x: T): T { f(x) }\n\
             fn square(x: i32): i32 { x * x }\n\
             fn main() { println(apply(square, 3)) }",
        );
        assert!(d2.is_empty(), "实际：{d2:?}");
        assert!(c2.contains("lx_fnwrap"), "泛型函数的实参也要包 thunk：{c2}");
    }

    #[test]
    fn match_arm_block_bodies() {
        let (c, d) = gen_c(
            "enum Maybe<T> { None, Some(T) }\n\
             fn describe<T: Display>(m: Maybe<T>) {\n\
                 match m {\n\
                     Maybe::Some(x) => { println(x) },\n\
                     Maybe::None => { println(\"none\") },\n\
                 }\n\
             }\n\
             fn value(m: Maybe<i32>): i32 {\n\
                 match m {\n\
                     Maybe::Some(x) => { let y = x + 1\n y },\n\
                     Maybe::None => { 0 },\n\
                 }\n\
             }\n\
             fn main() {\n\
                 let a = Maybe::Some(3)\n\
                 describe(a)\n\
                 println(value(Maybe::Some(4)))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("m_blk"), "块值应走语句表达式");
    }

    #[test]
    fn monomorphizes_generic_method() {
        let (c, d) = gen_c(
            "struct Pair<T> { a: T, b: T }\n\
             impl Pair<T> {\n\
                 fn first(&self): T { self.a }\n\
                 fn swap(self): Pair<T> { Pair { a: self.b, b: self.a } }\n\
             }\n\
             fn main() {\n\
                 let p = Pair { a: 1, b: 2 }\n\
                 print(p.first())\n\
                 let r = Pair { a: 1.5, b: 2.5 }\n\
                 print(r.swap().first())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("Pair__i32_first"));
        assert!(c.contains("Pair__f64_swap"));
        assert!(c.contains("Pair__f64_first"));
        assert!(!c.contains("Pair_first"), "不应生成未特化的方法");
        // 右值接收者不能直接取地址，必须走复合字面量数组
        assert!(c.contains("&((Pair__f64[]){"));
    }

    #[test]
    fn monomorphizes_generic_method_with_own_params_on_generic_target() {
        // 泛型 impl 目标 + 方法自带泛型：两段实参都要拼进名字
        let (c, d) = gen_c(
            "struct Holder<T> { v: T }\n\
             impl Holder<T> {\n\
                 fn peek(&self): T { self.v }\n\
                 fn wrap<U>(&self, x: U): Option<U> { Option::Some(x) }\n\
             }\n\
             fn main() {\n\
                 let h = Holder { v: 7 }\n\
                 print(h.peek())\n\
                 match h.wrap(\"abc\") {\n\
                     Option::Some(x) => print(x),\n\
                     Option::None => print(0),\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("Holder__i32_peek"), "自目标单态化：{c}");
        assert!(
            c.contains("Holder__i32__s_wrap"),
            "方法自带泛型实参应拼进符号：{c}"
        );
        assert!(!c.contains("Holder__i32_wrap"), "不应生成未特化的名字");
    }

    #[test]
    fn monomorphizes_generic_method_on_builtin_target() {
        // `impl str { fn tag<U>(&self, x: U) }`：声明侧符号是 `lx_impl_str_*`，
        // 单态化后的名字要在同一族里，且原型与函数体都要落地
        let (c, d) = gen_c(
            "impl str {\n\
                 fn tag<U>(&self, x: U): Option<U> { Option::Some(x) }\n\
             }\n\
             fn main() {\n\
                 match \"hi\".tag(9) {\n\
                     Option::Some(n) => print(n),\n\
                     Option::None => print(0),\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_impl_str__i32_tag"),
            "名字应为 lx_impl_str__<实参>_tag：{c}"
        );
        // `len()` 这类内建方法仍照常可用
        let (c2, d2) = gen_c("fn main() { print(\"abc\".len()) }");
        assert!(d2.is_empty(), "实际：{d2:?}");
        assert!(c2.contains("lx_str_len"));
    }

    #[test]
    fn monomorphizes_generic_enum() {
        let (c, d) = gen_c(
            "enum Maybe<T> { None, Some(T) }\n\
             fn unwrap_or<T>(m: Maybe<T>, d: T): T {\n\
                 match m { Maybe::Some(x) => x, Maybe::None => d }\n\
             }\n\
             fn main() {\n\
                 let a = Maybe::Some(7)\n\
                 let b: Maybe<i32> = Maybe::None\n\
                 print(unwrap_or(a, 0))\n\
                 print(unwrap_or(b, -1))\n\
                 let f = Maybe::Some(2.5)\n\
                 print(unwrap_or(f, 0.0))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct Maybe__i32"));
        assert!(c.contains("typedef struct Maybe__f64"));
        assert!(c.contains("((Maybe__i32){ .tag = 1"));
        assert!(
            !c.contains("typedef struct Maybe {"),
            "不应生成未特化的 Maybe"
        );
    }

    #[test]
    fn trait_impl_method_and_print_display() {
        let (c, d) = gen_c(
            "struct C { r: f64 }\n\
             impl Display for C {\n\
                 fn to_string(self): str { \"c\" }\n\
             }\n\
             fn main() {\n\
                 let x = C { r: 1.0 }\n\
                 print(x)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("static lx_str C_to_string"));
        assert!(c.contains("C_to_string(v_x)"));
    }

    #[test]
    fn noncapturing_closure_becomes_fn_pointer() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let f = (x: f64) => x * 2.0\n\
                 print(f(3.0))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_lambda_1(void *_env, double a0)"));
        assert!(c.contains("v_f.fn"));
    }

    #[test]
    fn capturing_closure_gets_environment_struct() {
        let (c, d) = gen_c(
            "fn make(start: i32): fn mut(): i32 {\n\
                 let mut count = start\n\
                 return () => {\n count += 1\n count }\n\
             }\n\
             fn main() {\n let mut c = make(1)\n print(c())\n print(c())\n }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct lx_env_1"));
        assert!(c.contains("lx_gc_alloc(sizeof(lx_env_1))"));
        assert!(c.contains(".fn = (void*)&lx_lambda_1"));
        assert!(c.contains("v_c.fn"));
    }

    #[test]
    fn closure_capture_is_lifted_to_heap_cell() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut x = 0\n\
                 let mut f = () => { x += 1; x }\n\
                 println(f())\n\
                 println(x)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_cell_x"), "实际：{c}");
        assert!(c.contains("int32_t *x;"), "闭包环境应保存指针：{c}");
        assert!(c.contains("e->x = _cell_x"), "实际：{c}");
        assert!(
            c.contains("(*((lx_env_") && c.contains(")->x)"),
            "实际：{c}"
        );
    }

    #[test]
    fn captured_param_with_drop_is_not_dropped_locally() {
        // §17.7：被捕获的形参已装进 GC 单元，函数出口不再对栈槽跑 glue
        // （之前这里会生成指向未声明标识符的非法 C）
        let (c, d) = gen_c(
            "struct Res { id: i32 }\n\
             impl Res { fn drop() { println(self.id) } }\n\
             fn take(r: Res): i32 {\n\
                 let g = () => r.id\n\
                 println(g())\n\
                 1\n\
             }\n\
             fn main() { println(take(Res { id: 2 })) }",
        );
        assert!(d.iter().all(|x| x.code == "W0111"), "只应剩捕获告警：{d:?}");
        assert!(c.contains("_cell_r"), "形参应提升到 GC 单元：{c}");
        assert!(!c.contains("&v_r"), "被捕获的形参不该有栈槽：{c}");
    }

    #[test]
    fn for_range_binding_capture_is_lifted() {
        let (c, d) =
            gen_c("fn main() {\n for i in 0..3 {\n let f = () => i\n println(f())\n }\n }");
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_cell_i"), "循环变量应提升：{c}");
        assert!(c.contains("__idx"), "捕获后应使用临时循环变量：{c}");
        assert!(c.contains("e->i = _cell_i"), "实际：{c}");
        assert!(!c.contains("v_i"), "不应再生成栈变量：{c}");
    }

    #[test]
    fn for_vec_binding_capture_is_lifted() {
        let (c, d) = gen_c(
            "fn main() {\n let mut v: Vec<i32> = Vec::new()\n v.push(1)\n\
             for x in v {\n let f = () => x\n println(f())\n }\n }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_cell_x"), "Vec 元素绑定应提升：{c}");
        assert!(c.contains("e->x = _cell_x"), "实际：{c}");
        assert!(!c.contains("v_x"), "不应再生成栈变量：{c}");
    }

    #[test]
    fn for_slice_binding_capture_is_lifted() {
        let (c, d) = gen_c(
            "fn main() {\n let a = [10, 20, 30]\n let s = &a[..]\n\
             for x in s {\n let f = () => x\n println(f())\n }\n }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_cell_x"), "元素绑定应提升：{c}");
        assert!(c.contains("e->x = _cell_x"), "实际：{c}");
        assert!(!c.contains("v_x"), "不应再生成栈变量：{c}");
    }

    #[test]
    fn match_binding_capture_is_lifted() {
        let (c, d) = gen_c(
            "enum Slot { Empty, One(i32) }\n\
             fn main() {\n let s = Slot::One(7)\n\
             match s {\n Slot::One(x) => {\n let f = () => x\n println(f())\n },\n\
             Slot::Empty => println(0),\n }\n }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_cell_x"), "match 绑定应提升：{c}");
        assert!(c.contains("m_scrut.u.One.f0"), "实际：{c}");
        assert!(c.contains("e->x = _cell_x"), "实际：{c}");
        assert!(!c.contains("v_x"), "不应再生成栈变量：{c}");
    }

    #[test]
    fn struct_array_field_uses_brace_initializer() {
        let (c, d) = gen_c(
            "struct Tag { tags: [str; 2] }\n\
             fn main() {\n let t = Tag { tags: [\"a\", \"bb\"] }\n\
             println(t.tags[1].len())\n }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_str tags[2]"), "实际：{c}");
        assert!(c.contains(".tags = {"), "数组字段必须用花括号初始化：{c}");
        assert!(
            !c.contains(".tags = (("),
            "不能把复合字面量赋给数组字段：{c}"
        );
    }

    #[test]
    fn array_binding_uses_brace_initializer() {
        // GCC 不接受 `int32_t v[3] = ((int32_t[3]){...});`
        // （"array initialized from non-constant array expression"），数组变量的
        // 初始化器必须是花括号列表；`[1, 2, 3]` 在表达式位置的复合字面量要剥掉。
        let (c, d) = gen_c(
            "fn main() {\n let a: [i32; 3] = [10, 20, 30]\n let b = [1, 2, 3]\n println(a[0] + b[2])\n }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("int32_t v_a[3] = {10, 20, 30};"), "实际：{c}");
        assert!(c.contains("int32_t v_b[3] = {1, 2, 3};"), "实际：{c}");
    }

    #[test]
    fn array_len_and_is_empty_methods() {
        let (c, d) =
            gen_c("fn main() {\n let a = [1, 2, 3]\n println(a.len())\n println(a.is_empty())\n }");
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("INT64_C(3)"), "数组 .len() 应折叠为常量：{c}");
        assert!(
            c.contains("(INT64_C(3) == INT64_C(0))"),
            "数组 .is_empty() 应折叠：{c}"
        );
    }

    #[test]
    fn string_runtime_helpers_and_ops() {
        let (c, d) = gen_c(
            "fn main() {\n let a = \"hi\"\n let b = \"!\"\n let c = a + b\n\
             println(c.len())\n println(a < b)\n\
             if a == \"hi\" { println(\"eq\") }\n }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct lx_str"), "实际：{c}");
        assert!(c.contains("lx_str_concat("), "实际：{c}");
        assert!(c.contains("lx_str_eq("), "实际：{c}");
        assert!(c.contains("lx_str_cmp("), "实际：{c}");
        assert!(c.contains("lx_str_len("), "实际：{c}");
        assert!(
            c.contains("if (lx_str_eq("),
            "字符串条件必须有外层括号：{c}"
        );
    }

    #[test]
    fn template_interpolation_and_string_slice_codegen() {
        let (c, d) = gen_c(
            r#"fn main() {
                let name = "x"
                let n = 1
                println(`hi ${name} ${n}`)
                let s = """a
b"""
                println(s[1..2])
                println(s[1])
            }"#,
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_str_from_i64"), "整数插值应转字符串：{c}");
        assert!(c.contains("lx_str_at"), "字符串单下标应生成 lx_str_at：{c}");
        assert!(
            c.contains("lx_str_slice("),
            "字符串切片应走运行时 helper：{c}"
        );
        assert!(c.contains("%.*s"), "字符串输出应按 len 截断：{c}");
    }

    #[test]
    fn closure_returning_closure_is_inferred() {
        let (c, d) = gen_c(
            "fn main() {\n let make = () => {\n let mut y = 1\n\
             let mut g = () => { y += 1; y }\n g\n }\n\
             let mut h = make()\n println(h())\n println(h())\n }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_closure v_h"), "返回闭包应推成闭包类型：{c}");
        assert!(c.contains("v_h.fn"), "实际：{c}");
    }

    #[test]
    fn match_whole_binding_capture_is_lifted() {
        let (c, d) = gen_c(
            "enum Slot { Empty, One(i32) }\n\
             fn main() {\n let s = Slot::One(7)\n\
             match s {\n v => {\n let f = () => v\n\
             match f() {\n Slot::One(n) => println(n),\n Slot::Empty => println(0),\n }\n },\n }\n }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_cell_v"), "整体绑定应提升：{c}");
        assert!(
            c.contains("*_cell_v") && c.contains("= m_scrut"),
            "实际：{c}"
        );
        assert!(c.contains("e->v = _cell_v"), "实际：{c}");
    }

    #[test]
    fn uncaptured_closure_param_stays_on_stack() {
        let (c, d) = gen_c(
            "fn apply(f: fn(i32): i32, x: i32): i32 {\n f(x)\n }\n\
             fn main() {\n let g = (x: i32) => x + 1\n println(apply(g, 1))\n }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(!c.contains("_cell_f"), "不应提升未捕获参数：{c}");
        assert!(c.contains("v_f.fn"), "实际：{c}");
    }

    #[test]
    fn captured_closure_can_be_called() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut n = 1\n\
                 let f = (x: i32) => x + n\n\
                 let mut g = () => {\n\
                     println(f(2))\n\
                     n += 1\n\
                 }\n\
                 g()\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_cell_f"), "闭包变量应提升：{c}");
        assert!(c.contains("(*_cell_f"), "调用应走堆单元：{c}");
        assert!(c.contains(".fn"), "实际：{c}");
    }

    #[test]
    fn if_condition_has_single_parens() {
        let (c, d) = gen_c("fn main() {\n let i = 1\n if i == 1 { println(\"one\") }\n }");
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(!c.contains("if (("), "不应出现重复括号：{c}");
        assert!(c.contains("if (v_i == 1)"), "实际：{c}");
    }

    #[test]
    fn tuple_generates_struct_and_field_access() {
        let (c, d) = gen_c(
            "fn divmod(a: i32, b: i32): (i32, i32) { (a / b, a % b) }\n\
             fn main() {\n\
                 let t = divmod(17, 5)\n\
                 println(t.1)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct lx_tup_i32_i32"), "实际：{c}");
        assert!(c.contains(".f0 = "), "实际：{c}");
        assert!(c.contains(".f1"), "实际：{c}");
    }

    #[test]
    fn let_tuple_pattern_destructures() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let (a, b) = (1, 2)\n\
                 println(a + b)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains(".f0"), "实际：{c}");
        assert!(c.contains(".f1"), "实际：{c}");
    }

    #[test]
    fn tuple_print_builds_string_via_helper() {
        let (c, d) = gen_c("fn main() {\n let t = (1, \"hi\")\n println(t)\n }");
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("static lx_str lx_tup_i32_s_to_string(lx_tup_i32_s v);"),
            "实际：{c}"
        );
        assert!(c.contains("lx_str_concat"), "实际：{c}");
    }

    #[test]
    fn literal_pattern_in_variant_uses_comparison() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let x: Option<i32> = Option::Some(1)\n\
                 match x {\n\
                     Option::Some(0) => { println(\"zero\") },\n\
                     Option::Some(n) => { println(n) },\n\
                     Option::None => { println(\"none\") }\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("== (0)") || c.contains("(0) =="), "实际：{c}");
    }

    #[test]
    fn tuple_match_generates_field_comparisons() {
        // 非枚举被匹配值：没有 tag，按成员逐条 if 比较
        let (c, d) = gen_c(
            "fn f(t: (i32, i32)): i32 {\n\
                 match t {\n\
                     (0, y) => { y },\n\
                     (x, _) => { x },\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("(m_scrut).f0) == (0)") || c.contains("(m_scrut).f0 == (0)"),
            "应按 .f0 比较：{c}"
        );
        assert!(
            !c.contains("switch (m_scrut.tag)"),
            "元组不应走 switch：{c}"
        );
    }

    #[test]
    fn or_patterns_generate_disjunction() {
        // 标量字面量 `1 | 2`：if 链里拼 `||`，不走 switch
        let (c, d) = gen_c(
            "fn f(n: i32): str {\n\
                 match n {\n\
                     1 | 2 => { \"a\" },\n\
                     _ => { \"b\" },\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("(m_scrut) == (1) || (m_scrut) == (2)"),
            "应生成 || 析取：{c}"
        );
        assert!(!c.contains("switch (m_scrut.tag)"), "不该走 switch：{c}");
    }

    #[test]
    fn enum_or_pattern_and_str_literals() {
        // 枚举变体析取（含带字段）与字符串字面量析取
        let (c, d) = gen_c(
            "enum E { A, B(i32), C }\n\
             fn f(e: E): i32 {\n\
                 match e {\n\
                     E::A | E::C | E::B(0) => { 1 },\n\
                     _ => { 0 },\n\
                 }\n\
             }\n\
             fn g(s: str): i32 {\n\
                 match s {\n\
                     \"on\" | \"开\" => { 1 },\n\
                     _ => { 0 },\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("(m_scrut).tag == 0 ||"), "tag 析取：{c}");
        assert!(
            c.contains("(m_scrut).tag == 1 &&"),
            "带字段分支要 && 内连：{c}"
        );
        // 字符串字面量编译成 ((lx_str){...}) 复合字面量，两个比较用 || 连
        let a1 = "lx_str_eq(m_scrut, ((lx_str){ \"on\"";
        let a2 = " || lx_str_eq(m_scrut, ((lx_str){ \"开\"";
        assert!(
            c.contains(a1) && c.contains(a2),
            "str 用 lx_str_eq 析取：{c}"
        );
    }

    #[test]
    fn vec_pattern_emits_len_guard_and_data_index() {
        // Vec：句柄整体拷贝，运行期先查 .len（短路保护后面的 .data 读取）再取元素
        let (c, d) = gen_c(
            "fn f(v: Vec<i32>): i32 {\n\
                 match v {\n\
                     [7] => { 1 },\n\
                     [h, ..] => { h },\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_vec_i32 m_scrut ="),
            "Vec 句柄拷贝进 m_scrut：{c}"
        );
        assert!(
            c.contains("(m_scrut).len == (int64_t)1"),
            "定长分支查相等：{c}"
        );
        assert!(
            c.contains("(m_scrut).len >= (int64_t)1"),
            "带 .. 分支查大于等于：{c}"
        );
        assert!(
            c.contains("((int32_t*)(m_scrut).data)[0]"),
            "元素经 void* 转元素指针访问：{c}"
        );
    }

    #[test]
    fn fixed_array_pattern_uses_pointer_alias_without_len() {
        // 静态数组：m_scrut 用元素指针别名，长度编译期已知，不生成运行期 .len 检查
        let (c, d) = gen_c(
            "fn g(a: [i32; 3]): i32 {\n\
                 match a {\n\
                     [0, 0, 0] => { 0 },\n\
                     [x, ..] => { x },\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("const int32_t *m_scrut ="),
            "数组名衰减为指针别名：{c}"
        );
        assert!(c.contains("(m_scrut)[0]"), "元素用指针下标：{c}");
        assert!(
            !c.contains("(m_scrut).len"),
            "静态数组不该有运行期长度检查：{c}"
        );
        assert!(c.contains("(m_scrut)[2]"), "定长模式展开到第三项：{c}");
    }

    #[test]
    fn or_pattern_with_bindings_splits_into_arms() {
        // `A(x) | B(x) => …` 在语法层展开成两条分支：两个 case 共用同一段分支体
        let (c, d) = gen_c(
            "enum Shape {\n\
                 Circle(i32),\n\
                 Square(i32),\n\
                 Point,\n\
             }\n\
             fn area(s: Shape): i32 {\n\
                 match s {\n\
                     Shape::Circle(r) | Shape::Square(r) => { r * r }\n\
                     Shape::Point => { 0 }\n\
                 }\n\
             }\n\
             fn main() { println(area(Shape::Circle(3))) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("case 0: {"), "Circle 分支在：{c}");
        assert!(c.contains("case 1: {"), "Square 分支在：{c}");
        // 无绑定的 `|` 不进 switch，走 if 链（这里只看绑定展开后的绑定变量名）
        assert!(c.contains("int32_t v_r"), "绑定变量落在各自的 case 里：{c}");
    }

    #[test]
    fn match_binding_body_infers_let_type() {
        // 回归：`let x = match …` 且所有分支结果都是模式绑定变量时，
        // 需在推断返回类型前把绑定登记进 env（元组/数组都受影响）
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(5)\n\
                 let head = match v {\n\
                     [h, ..] => { h },\n\
                 }\n\
                 println(head)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("int32_t m_val"), "let 类型应被推断为 i32：{c}");
        assert!(c.contains("int32_t v_h"), "元素绑定 h：{c}");
    }

    #[test]
    fn array_pattern_leading_rest_takes_from_tail() {
        // `..` 在开头：静态数组用编译期下标（3 项取 [2]），Vec 用运行期 `.len - 1`
        let (c, d) = gen_c(
            "fn g(a: [i32; 3]): i32 {\n\
                 match a {\n\
                     [.., b] => { b },\n\
                 }\n\
             }\n\
             fn f(v: Vec<i32>): i32 {\n\
                 match v {\n\
                     [.., t] => { t },\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("(m_scrut)[2]"), "静态数组贴尾取最后一项：{c}");
        assert!(
            c.contains("((int32_t*)(m_scrut).data)[(m_scrut).len - 1]"),
            "Vec 贴尾用运行期长度：{c}"
        );
        assert!(
            c.contains("(m_scrut).len >= (int64_t)1"),
            "前导 .. 也补长度守卫：{c}"
        );
    }

    #[test]
    fn array_pattern_middle_rest_takes_both_ends() {
        // `[a, .., b]`：头尾各取一项
        let (c, d) = gen_c("fn h(a: [i32; 3]): i32 { match a { [x, .., y] => { x + y } } }");
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("(m_scrut)[0]"), "头部项取 [0]：{c}");
        assert!(c.contains("(m_scrut)[2]"), "尾部项取 [2]：{c}");
    }

    #[test]
    fn array_pattern_shape_errors() {
        // 固定数组长度不符在语义层报 LX0241；标量误用数组模式由代码生成兜底报 LX0251
        let (_, d1) = gen_c("fn g(a: [i32; 3]): i32 { match a { [x, y, z, w] => x, [..] => 0 } }");
        assert!(
            d1.iter().any(|x| x.code == "LX0241"),
            "长度不符应 LX0241：{d1:?}"
        );
        let (_, d2) = gen_c("fn g(n: i32): i32 { match n { [x] => x, _ => 0 } }");
        assert!(
            d2.iter().any(|x| x.code == "LX0241" || x.code == "LX0251"),
            "标量数组模式应报错：{d2:?}"
        );
    }

    #[test]
    fn loop_value_emits_statement_expr_with_result_var() {
        // `let x = loop { … break n*2 }`：语句表达式 + 结果变量，break 处赋值再跳出
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut n = 0\n\
                 let x = loop {\n\
                     n += 1\n\
                     if n == 3 { break n * 2 }\n\
                 }\n\
                 println(x)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("int32_t m_loop"), "应有 int32 结果变量：{c}");
        assert!(c.contains("while (1) {"), "值 loop 编译成 while(1)：{c}");
        assert!(
            c.contains("m_loop0 = v_n * 2;"),
            "带值 break 写入结果变量：{c}"
        );
        // 结果变量在语句表达式末尾被取出
        assert!(c.contains("m_loop0;"), "末尾取出结果：{c}");
    }

    #[test]
    fn loop_value_runs_defer_before_break() {
        // break 值先写入结果变量，再执行循环体内的 defer，最后跳出
        let (c, d) = gen_c(
            "fn bump() { print(1) }\n\
             fn main() {\n\
                 let v = loop {\n\
                     defer bump()\n\
                     break 7\n\
                 }\n\
                 println(v)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 结果变量编号会随程序变化，按内容片段判序；跳出走 `goto lx_brk_*`
        // （C 的 `break` 会被 `match` 的 `switch` 抢走），从 defer 之后找
        let assign = c.find("= 7;").unwrap();
        let defer = c.find("lx_bump();").unwrap();
        let brk = defer + c[defer..].find("goto lx_brk_").unwrap();
        assert!(
            assign < defer && defer < brk,
            "顺序应为 赋值<defer<goto lx_brk：{c}"
        );
    }

    #[test]
    fn struct_match_binds_named_members() {
        let (c, d) = gen_c(
            "struct P { x: i32, y: i32 }\n\
             fn f(p: P): i32 {\n\
                 match p {\n\
                     P { x: 0, y, .. } => { y },\n\
                     P { x, .. } => { x },\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("(m_scrut).x) == (0)") || c.contains("(m_scrut).x == (0)"),
            "应比较字段 x：{c}"
        );
        assert!(
            c.contains("v_y = (m_scrut).y") || c.contains("v_y = ((m_scrut).y)"),
            "应绑定字段 y：{c}"
        );
    }

    #[test]
    fn enum_named_variant_pattern_and_construction_roundtrip() {
        let (c, d) = gen_c(
            "enum C { Rgb { r: i32, g: i32, b: i32 }, Named(str) }\n\
             fn f(c: C): i32 {\n\
                 match c {\n\
                     C::Rgb { r: 255, .. } => 1,\n\
                     C::Rgb { r, g: 0, b: 0 } => { r },\n\
                     C::Named(s) => 0 - 1,\n\
                     _ => 0,\n\
                 }\n\
             }\n\
             fn main() { println(f(C::Rgb { r: 8, g: 0, b: 0 })) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains(".tag == 0"), "具名变体模式要先比 tag：{c}");
        assert!(c.contains(".u.Rgb.r"), "应展开到 union 字段：{c}");
        assert!(
            c.contains(".tag = 0, .u.Rgb = { .r = 8, .g = 0, .b = 0 }"),
            "构造应生成复合字面量：{c}"
        );
    }

    #[test]
    fn match_as_let_value_infers_type() {
        // `match` 作 let 初值：无期望类型时从分支体推断
        let (c, d) = gen_c(
            "fn main() {\n\
                 let t = (1, 2)\n\
                 let r = match t {\n\
                     (1, _) => \"one\",\n\
                     _ => \"other\",\n\
                 }\n\
                 println(r)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("m_val;"), "match 作值应产出语句表达式值：{c}");
    }

    #[test]
    fn match_without_fallback_arm_gets_runtime_panic() {
        // 没有 `_`/绑定兜底时补运行期防落空（元组不做穷尽性检查）
        let (c, d) = gen_c(
            "fn f(t: (i32, i32)) {\n\
                 match t {\n\
                     (7, 8) => { println(1) },\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("没有匹配的分支"), "应生成落空 panic：{c}");
    }

    #[test]
    fn enum_typedef_ordered_before_tuple_using_it() {
        // 元组含枚举时，枚举 typedef 必须排在元组 typedef 前
        let (c, d) = gen_c(
            "enum Flag { Yes(i32), No }\n\
             fn f(t: (Flag, i32)): i32 {\n\
                 match t {\n\
                     (Flag::Yes(v), n) => { v + n },\n\
                     (Flag::No, n) => { n },\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        let e = c.find("} Flag;").expect("应有 Flag typedef");
        let t = c.find("lx_tup_").expect("应有元组 typedef");
        assert!(e < t, "枚举 typedef 应在元组之前：{c}");
        assert!(c.contains("(m_scrut).f1"), "元组成员比较：{c}");
        assert!(c.contains(".f0).tag == 0"), "枚举成员比 tag：{c}");
    }

    #[test]
    fn struct_field_can_be_enum_declared_later() {
        // 枚举声明在 struct 之后也能当字段；typedef 依赖排序保证 Flag 先于 Pair
        let (c, d) = gen_c(
            "struct Pair { b: Flag }\n\
             enum Flag { Yes(i32), No }\n\
             fn probe(pr: Pair): i32 {\n\
                 match pr.b {\n\
                     Flag::Yes(v) => { v },\n\
                     Flag::No => 0 - 1,\n\
                 }\n\
             }\n\
             fn main() { println(probe(Pair { b: Flag::Yes(7) })) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        let e = c.find("} Flag;").expect("Flag typedef");
        let t = c.find("} Pair;").expect("Pair typedef");
        assert!(e < t, "枚举 typedef 应在 struct 之前：{c}");
        assert!(
            c.contains("Flag m_scrut = v_pr.b;"),
            "应把字段值取进 m_scrut：{c}"
        );
    }

    #[test]
    fn struct_generic_enum_field_infers_from_expected() {
        // 字段声明 `Option<i32>`；构造时裸 `Option::None` 依期望类型落地
        let (c, d) = gen_c(
            "struct Cfg { opt: Option<i32> }\n\
             fn main() {\n\
                 let c = Cfg { opt: Option::None }\n\
                 println(c.opt.unwrap_or(3))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("Option__i32 opt;"), "字段应用实例化类型：{c}");
    }

    #[test]
    fn recursive_struct_via_vec_is_allowed() {
        // `Vec` 是堆间接，自引用节点合法
        let (c, d) = gen_c(
            "struct Node { kids: Vec<Node> }\n\
             fn main() {\n\
                 let n = Node { kids: Vec::new() }\n\
                 println(n.kids.len())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_vec_"), "应生成 Vec 实例：{c}");
    }

    #[test]
    fn direct_field_cycle_reports_lx0250() {
        // 同尺寸成环是无限大的 C 类型，必须报诊断而不是吐坏 C
        let (_c, d) = gen_c("struct M { n: N }\n struct N { m: M }\n fn main() { print(1) }");
        assert!(
            d.iter()
                .any(|x| x.code == "LX0250" && x.msg.contains("循环")),
            "应报字段循环：{d:?}"
        );
    }

    #[test]
    fn open_range_for_generates_unbounded_loop() {
        // `for i in 0..` 没有上界：条件留空，靠 break 退出
        let (c, d) = gen_c("fn main() {\n for i in 0.. {\n print(i)\n }\n }");
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("for (int32_t v_i = 0; ; v_i += 1)"), "实际：{c}");
    }
    #[test]
    fn if_expression_generates_value() {
        let (c, d) = gen_c(
            "fn pick(n: i32): i32 {\n\
                 if n > 0 { 1 } else { 0 }\n\
             }\n\
             fn main() {\n\
                 let v = if pick(1) > 0 { 10 } else { 20 }\n\
                 println(v)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("m_if"), "if 值应借用语句表达式承接");
        assert!(c.contains("return __extension__"), "块尾 if 应作为返回值");
    }

    #[test]
    fn associated_function_emits_and_generic_target_instantiates() {
        let (c, d) = gen_c(
            "struct Point { x: i32, y: i32 }\n\
             impl Point {\n\
                 fn new(x: i32, y: i32): Point { Point { x: x, y: y } }\n\
             }\n\
             struct Pair<T> { a: T, b: T }\n\
             impl Pair<T> {\n\
                 fn new(a: T, b: T): Pair<T> { Pair { a: a, b: b } }\n\
             }\n\
             fn main() {\n\
                 let p = Point::new(1, 2)\n\
                 println(p.x)\n\
                 let q = Pair::new(3, 4)\n\
                 println(q.a)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("static Point Point_new"), "实际：{c}");
        assert!(c.contains("static Pair__i32 Pair__i32_new"), "实际：{c}");
    }

    #[test]
    fn vec_runtime_and_index_are_emitted() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(1)\n\
                 v.push(2)\n\
                 v[0] = 9\n\
                 println(v.len())\n\
                 println(v[0])\n\
                 let mut s = 0\n\
                 for x in v { s += x }\n\
                 println(s)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct lx_vec_i32"), "实际：{c}");
        assert!(c.contains("lx_vec_i32_push"), "实际：{c}");
        assert!(c.contains("lx_vec_i32_check"), "实际：{c}");
        assert!(c.contains("for (int64_t __i"), "实际：{c}");
        assert!(c.contains(".data"), "下标应通过 data 指针访问");
    }

    #[test]
    fn vec_of_struct_uses_struct_element_type() {
        let (c, d) = gen_c(
            "struct P { x: i32 }\n\
             fn main() {\n\
                 let mut v: Vec<P> = Vec::new()\n\
                 v.push(P { x: 1 })\n\
                 println(v[0].x)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_vec_TP"), "实际：{c}");
        assert!(c.contains("sizeof(P)"), "实际：{c}");
    }

    #[test]
    fn vec_return_function_keeps_loop_body_as_statement() {
        let (c, d) = gen_c(
            "fn make(n: i32): Vec<i32> {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 for i in 0..n { v.push(i) }\n\
                 v\n\
             }\n\
             fn main() { println(make(3).len()) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("static lx_vec_i32 lx_make"), "实际：{c}");
        assert!(
            !c.contains("return lx_vec_i32_push"),
            "循环体不应把 push 当返回值"
        );
        assert!(c.contains("return v_v;"), "块尾 Vec 应作为返回值");
    }

    #[test]
    fn slice_typedef_and_range_are_emitted() {
        let (c, d) = gen_c(
            "fn sum(s: &[i32]): i32 {\n\
                 let mut t = 0\n\
                 for x in s { t += x }\n\
                 t\n\
             }\n\
             fn main() {\n\
                 let a = [1, 2, 3, 4]\n\
                 println(sum(&a[1..3]))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct lx_slice_i32"), "实际：{c}");
        assert!(c.contains("lx_slice_i32_range"), "实际：{c}");
        assert!(c.contains("lx_slice_i32_check"), "实际：{c}");
    }

    #[test]
    fn slice_index_and_len_generate_checks() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let a = [5, 6, 7]\n\
                 let s = &a[..]\n\
                 println(s.len())\n\
                 println(s[1])\n\
                 println(s.is_empty())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_check") && c.contains(".data"), "实际：{c}");
        assert!(c.contains("_len"), "实际：{c}");
    }

    #[test]
    fn mutable_slice_writes_and_param() {
        let (c, d) = gen_c(
            "fn fill(s: &mut [i32], v: i32) {\n\
                 let n = s.len() as i32\n\
                 for i in 0..n { s[i] = v }\n\
             }\n\
             fn main() {\n\
                 let mut a = [1, 2, 3]\n\
                 fill(&mut a[..], 9)\n\
                 println(a[0])\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct lx_slice_i32"), "实际：{c}");
        assert!(c.contains("lx_fill"), "实际：{c}");
        assert!(
            !c.contains("(&lx_slice"),
            "`&mut [T]` 应保持胖指针，不应取地址：{c}"
        );
    }

    #[test]
    fn vec_pop_option_and_slice_helpers_are_emitted() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(1)\n\
                 let o = v.pop()\n\
                 match o { Option::Some(x) => println(x), Option::None => println(0) }\n\
                 let mut a = [1, 2, 3]\n\
                 let s = &mut a[..]\n\
                 s.fill(7)\n\
                 s.swap(0, 2)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct Option__i32"), "实际：{c}");
        assert!(
            c.contains("lx_vec_i32_pop") && c.contains(".u.Some.f0"),
            "实际：{c}"
        );
        assert!(
            c.contains("lx_slice_i32_fill") && c.contains("lx_slice_i32_swap"),
            "实际：{c}"
        );
    }

    #[test]
    fn option_methods_and_question_are_emitted() {
        let (c, d) = gen_c(
            "fn take(v: &mut Vec<i32>): Option<i32> {\n\
                 let x = v.pop()?\n\
                 Option::Some(x + 1)\n\
             }\n\
             fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(1)\n\
                 let a = v.pop().unwrap_or(0)\n\
                 let b = v.pop().unwrap_or_else(() => 42)\n\
                 let c = v.pop().is_none()\n\
                 println(a)\n\
                 println(b)\n\
                 println(c)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_try") && c.contains(".u.Some.f0"), "实际：{c}");
        assert!(c.contains("lx_vec_i32_pop"), "实际：{c}");
        assert!(c.contains("_opt") && c.contains(".tag =="), "实际：{c}");
    }

    #[test]
    fn result_constructors_and_question_are_emitted() {
        let (c, d) = gen_c(
            "fn get(n: i32): Result<i32, str> {\n\
                 if n < 0 { return Result::Err(\"bad\") }\n\
                 Result::Ok(n + 1)\n\
             }\n\
             fn main() {\n\
                 let r: Result<i32, str> = Result::Ok(7)\n\
                 match r {\n\
                     Result::Ok(x) => println(x),\n\
                     Result::Err(e) => println(e),\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("Result__i32__s"), "实际：{c}");
        assert!(c.contains(".u.Ok.f0") && c.contains(".u.Err"), "实际：{c}");
    }

    #[test]
    fn result_methods_are_emitted() {
        let (c, d) = gen_c(
            "fn get(n: i32): Result<i32, str> {\n\
                 if n < 0 { return Result::Err(\"bad\") }\n\
                 Result::Ok(n + 1)\n\
             }\n\
             fn main() {\n\
                 let a: Result<i32, str> = Result::Ok(3)\n\
                 println(a.is_ok())\n\
                 println(a.is_err())\n\
                 println(get(2).unwrap_or(-1))\n\
                 println(get(-2).unwrap_or_else(() => -2))\n\
                 println(get(4).expect(\"need ok\"))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_res") && c.contains(".u.Ok.f0"), "实际：{c}");
        assert!(c.contains("_f") && c.contains(".env"), "实际：{c}");
    }

    #[test]
    fn option_ok_or_are_emitted() {
        let (c, d) = gen_c(
            "fn errmsg(): str { \"empty\" }\n\
             fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(1)\n\
                 match v.pop().ok_or(\"empty\") {\n\
                     Result::Ok(x) => println(x),\n\
                     Result::Err(e) => println(e),\n\
                 }\n\
                 match v.pop().ok_or_else(errmsg) {\n\
                     Result::Ok(x) => println(x),\n\
                     Result::Err(e) => println(e),\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("Result__i32__s") && c.contains("u.Ok.f0"),
            "实际：{c}"
        );
        assert!(
            c.contains("u.Err.f0") && c.contains("lx_closure"),
            "实际：{c}"
        );
    }

    #[test]
    fn result_ok_err_are_emitted() {
        let (c, d) = gen_c(
            "fn get(n: i32): Result<i32, str> {\n\
                 if n < 0 { return Result::Err(\"bad\") }\n\
                 Result::Ok(n + 1)\n\
             }\n\
             fn main() {\n\
                 let a: Result<i32, str> = Result::Ok(3)\n\
                 match a.ok() { Option::Some(x) => println(x), Option::None => println(-1) }\n\
                 match get(-1).err() { Option::Some(e) => println(e), Option::None => println(\"none\") }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("Option__i32") && c.contains("Option__s"),
            "实际：{c}"
        );
        assert!(
            c.contains("u.Some.f0 = _res") && c.contains("u.Err.f0"),
            "实际：{c}"
        );
    }

    /// `?` 传播是函数出口之一，必须与 `return` 一样先跑已登记的 defer
    /// B9.2：map 的新元素类型来自闭包体推断，不是容器元素类型
    #[test]
    fn map_uses_inferred_element_type() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new();\n\
                 v.push(1)\n\
                 let w = v.map((x) => x > 0)\n\
                 println(w.len())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_vec_b_push(&_out"),
            "map 应生成 bool 元素的新向量：{}",
            c.lines()
                .find(|l| l.contains(".map") || l.contains("_out"))
                .unwrap_or("")
        );
        // 反推成 str 时同样按 str 建向量
        let (c2, d2) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new();\n\
                 let w = v.map((x) => \"a\")\n\
                 println(w.len())\n\
             }",
        );
        assert!(d2.is_empty(), "实际：{d2:?}");
        assert!(c2.contains("lx_vec_s_new()"), "map 到 str 应建 str 向量");
    }

    #[test]
    fn eager_chain_combinators_expand_in_statement_expr() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new();\n\
                 let t = v.take(2)\n\
                 let s = v.skip(1)\n\
                 let e = v.enumerate()\n\
                 let z = v.zip(v)\n\
                 let r = v.reduce((a, b) => a + b)\n\
                 println(t.len())\n\
                 println(s.len())\n\
                 println(e.len())\n\
                 println(z.len())\n\
                 match r {\n\
                     Option::Some(x) => println(x),\n\
                     Option::None => println(0),\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // take/skip：数量夹紧到 [0, len]
        assert!(c.contains("if (_n"), "take/skip 应夹紧数量：{c}");
        // enumerate/zip：元组元素按 .f0/.f1 装配
        assert!(c.contains(".f0 = _i"), "enumerate 应写入下标");
        assert!(
            c.contains(".f1 = ((int32_t *)_osrc"),
            "zip 应写入另一侧元素"
        );
        assert!(c.contains("lx_tup_"), "enumerate/zip 应生成元组类型");
        // reduce：空表产出 None，非空 Some
        assert!(c.contains("_has"), "reduce 需要空表标记");
        assert!(c.contains("Option__i32 _r"), "reduce 应返回 Option");
    }

    /// B9.2b：惰性链生成「状态结构体 + next 函数」，句柄按值传参所以能在链上流动
    /// 惰性链的 `chain(other)` / `step_by(n)`：两条上游句柄 + 步长游标
    #[test]
    fn iter_lazy_chain_and_step_by_lower_to_state() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut a: Vec<i32> = Vec::new();\n\
                 a.push(1)\n\
                 let mut b: Vec<i32> = Vec::new();\n\
                 b.push(2)\n\
                 println(a.iter().chain(b.iter()).count())\n\
                 println(a.iter().step_by(2).count())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // chain：状态里放两条同元素类型的句柄
        assert!(
            c.contains("lx_iter_i32 a; lx_iter_i32 b;"),
            "chain 状态应持有两侧句柄：{c}"
        );
        assert!(
            c.contains("if (s->a.nx(s->a.st, out)) return true; return s->b.nx(s->b.st, out);"),
            "chain 应先掏完左链再接右链：{c}"
        );
        // step_by：状态里放步长与待跳计数，初始化时把 <1 钳到 1
        assert!(
            c.contains("lx_iter_i32 up; int64_t n; int64_t skip;"),
            "step_by 状态应带步长与跳过计数：{c}"
        );
        assert!(
            c.contains("if (_sp") && c.contains("->n < 1) _sp"),
            "step_by 应把 <1 的步长钳到 1：{c}"
        );
        assert!(
            c.contains("s->skip = s->n - 1; return true;"),
            "step_by 取到一个后应重置跳过计数：{c}"
        );
    }

    #[test]
    fn iter_rev_buffers_upstream_then_walks_back() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut a: Vec<i32> = Vec::new();\n\
                 a.push(1)\n\
                 a.push(2)\n\
                 println(a.iter().rev().count())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 状态里放缓冲与倒着走的下标
        assert!(
            c.contains("lx_vec_i32 buf; int64_t i;"),
            "rev 状态应带内部缓冲与倒序下标：{c}"
        );
        // 构造期把上游抽空进缓冲
        assert!(
            c.contains("while (_h") && c.contains("lx_vec_i32_push(&_b"),
            "rev 应在构造期把上游抽进缓冲：{c}"
        );
        // 下标从 len-1 起，取到头就结束
        assert!(c.contains(".len - 1"), "rev 的下标应从 len - 1 起：{c}");
        assert!(
            c.contains("if (s->i < 0) return false;") && c.contains("s->i -= 1; return true;"),
            "rev 的 next 应倒着取并递减下标：{c}"
        );
    }

    #[test]
    fn iter_flat_map_lowers_to_state_and_next() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut a: Vec<i32> = Vec::new();\n\
                 a.push(1)\n\
                 let mut b: Vec<i32> = Vec::new();\n\
                 b.push(2)\n\
                 println(a.iter().flat_map((x) => b.iter()).count())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 状态里要同时放上游句柄、当前子句柄、闭包与「子链是否在用」标志
        assert!(
            c.contains("lx_iter_i32 up; lx_iter_i32 inner; lx_closure f; int has;"),
            "flat_map 状态应带上游 / 子句柄 / 闭包 / 标志：{c}"
        );
        // 先掏空子链，取空后再向上游要下一个元素换新子链
        assert!(
            c.contains("if (s->has) { if (s->inner.nx(s->inner.st, out)) return true;"),
            "flat_map 应先取当前子链：{c}"
        );
        assert!(
            c.contains("if (!s->up.nx(s->up.st, &_x") && c.contains("s->has = 1;"),
            "flat_map 子链取空后应向上游要一个元素并换新子链：{c}"
        );
        // 闭包调用的返回类型就是子句柄类型
        assert!(
            c.contains("((lx_iter_i32 (*)(void*, int32_t))s->f.fn)(s->f.env, _x"),
            "flat_map 闭包应返回子迭代器句柄：{c}"
        );
    }

    #[test]
    fn iter_chain_lowers_to_state_and_next() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new();\n\
                 v.push(1)\n\
                 let it = v.iter().map((x) => x > 0).take(2)\n\
                 println(it.count())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 句柄 typedef：{状态指针, next 函数指针}
        assert!(
            c.contains("typedef struct { void *st; bool (*nx)(void *, bool *out); } lx_iter_b;"),
            "应有 bool 元素的句柄 typedef"
        );
        // 每个适配器一个状态结构体与 next
        // take 的状态游标挂在上游 map 的句柄上（元素类型已是 bool）
        assert!(
            c.contains("typedef struct { lx_iter_b up; int64_t n; int64_t i; } lx_is"),
            "take 的状态应带上限与游标"
        );
        assert!(c.contains("static bool lx_is"), "应前置声明 next");
        assert!(
            c.contains(".nx(.st, &__x") || c.contains(".nx(_h"),
            "消费端应调用 next"
        );
        // 状态走托管分配，且句柄登记成 GC 根
        assert!(
            c.contains("lx_gc_alloc(sizeof(lx_is"),
            "迭代器状态应走 lx_gc_alloc"
        );
        assert!(
            c.contains("lx_gc_push(&v_it"),
            "持有迭代器的局部应登记为根，否则里面的闭包环境会被提前回收"
        );
    }

    #[test]
    fn iter_for_loop_and_zip_drain_the_chain() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new();\n\
                 v.push(1)\n\
                 let w: Vec<str> = v.iter().map((x) => \"a\")\n\
                 for p in v.iter().enumerate() {\n\
                     println(p.1)\n\
                 }\n\
                 println(w.len())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("for (;;) {"), "for 应展开成 next 驱动的无限循环");
        assert!(c.contains("break;"), "耗尽时 break");
        assert!(c.contains("out->f0 = s->i;"), "enumerate 写入下标");
    }

    /// C11：闭包环境与捕获单元走托管分配，分配后立刻按值兜住根
    #[test]
    fn closure_env_and_cells_are_gc_managed() {
        let (c, d) = gen_c(
            "fn mk(k: i32): fn(i32): i32 {\n\
                 let base = k\n\
                 (x: i32) => x + base\n\
             }\n\
             fn main() { let f = mk(1); println(f(2)) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_gc_alloc(sizeof(lx_env_"),
            "闭包环境应走托管分配：{c}"
        );
        assert!(c.contains("lx_gc_keep(e)"), "环境分配后应立即兜根");
        assert!(
            c.contains("lx_gc_alloc(sizeof(*_cell_"),
            "捕获单元应走托管分配"
        );
        assert!(c.contains("lx_gc_keep(_cell_"), "捕获单元应登记为根");
    }

    /// C11：可能持有托管指针的栈槽要登记成根，作用域进出成对还原
    #[test]
    fn closure_slots_and_scopes_are_registered_as_roots() {
        let (c, d) = gen_c(
            "fn mk(k: i32): fn(i32): i32 {\n\
                 (x: i32) => x + k\n\
             }\n\
             fn main() { let f = mk(1); println(f(2)) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_gc_scope_push();"), "块进入应取根栈标记");
        assert!(c.contains("lx_gc_scope_pop();"), "块退出应还原根栈");
        assert!(
            c.contains("lx_gc_push(&v_f, sizeof(v_f) / sizeof(void *));"),
            "闭包局部变量应登记为根区间"
        );
        // 纯标量局部不参与扫描（DESIGN §14.1）
        let (plain, _) = gen_c("fn main() { let n = 1\n println(n) }");
        assert!(!plain.contains("lx_gc_push(&v_n"), "整数局部不该登记根");
    }

    /// C11.4：对象头压到一个 size_t（标记位占用最低位，尺寸一律 16 的倍数），
    /// 侵入式链表换成统一登记数组，并按 §20.2 上固定尺寸等级 + 空闲链复用
    #[test]
    fn gc_header_is_packed_and_uses_size_classes() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(7)\n\
                 let mut m: Map<i32, i32> = Map::new()\n\
                 m.insert(1, 2)\n\
                 println(v[0] + m.get_or(1, 0))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 头里不再有 next，标记位挤进 size 的最低位
        assert!(
            !c.contains("struct lx_gc_hdr *next;") && !c.contains("int marked;"),
            "对象头没压下来：{}",
            c.lines()
                .skip_while(|l| !l.contains("typedef struct lx_gc_hdr"))
                .take(4)
                .collect::<Vec<_>>()
                .join(" ")
        );
        assert!(
            c.contains("#define LX_GC_BYTES(h) ((h)->size & ~(size_t)LX_GC_MARK)")
                && c.contains("size = (size + 15) & ~(size_t)15;"),
            "标记位需要 16 对齐的尺寸才成立"
        );
        // 侵入式链表去掉后，登记数组是唯一对象表
        assert!(
            !c.contains("lx_gc_hdr *lx_gc_all")
                && !c.contains("h->next")
                && c.contains("static lx_gc_hdr **lx_gc_objs;"),
            "侵入式链表还没去掉（注意 lx_gc_alloc 里含 lx_gc_all 子串，别用裸串判断）"
        );
        // §20.2 固定等级与空闲链
        assert!(
            c.contains("#define LX_GC_CLASS_MAX 512")
                && c.contains("static lx_gc_hdr *lx_gc_free[LX_GC_NCLASSES];"),
            "缺少固定尺寸等级"
        );
        assert!(
            c.contains("lx_gc_free[cls] = *(lx_gc_hdr **)LX_GC_PAYLOAD(f);")
                && c.contains("lx_gc_reused += 1;"),
            "分配没有走同级空闲链复用"
        );
        assert!(
            c.contains("*(lx_gc_hdr **)LX_GC_PAYLOAD(h) = lx_gc_free[c];"),
            "清扫没有归还空闲链"
        );
        // 新建块与复用块共用同一段收尾，登记不可能只写一半
        assert!(
            c.contains("lx_gc_finish(f)") && c.contains("lx_gc_finish(h)"),
            "两条分配路径没有共用收尾"
        );
        // 退出时清空空闲链，ASan 才只剩真问题
        assert!(
            c.contains("for (int c = 0; c < LX_GC_NCLASSES; c += 1) {"),
            "空闲链没有随程序退出释放"
        );
    }

    /// C11.5（§20.2 + §24.7）：512B–32KiB 的中对象走档位池，>32KiB 走独立路径
    #[test]
    fn gc_medium_objects_use_size_classes_with_page_granularity() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let s = \"ab\".repeat(600)\n\
                 println(s.len())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("static const size_t lx_gc_big_sizes[]")
                && c.contains("32768 }")
                && c.contains("#define LX_GC_BIG_MAX ((size_t)32 * 1024)"),
            "缺少中对象档位表或大对象阈值"
        );
        // 档位表下限段不能直接按 4KiB 取整，否则 600B 的对象会浪费 6 倍
        assert!(
            c.contains("640, 768, 1024, 1280, 1536, 2048, 3072,"),
            "512B–4KiB 段缺少细档位"
        );
        // 4KiB 以上一律整页
        assert!(
            c.contains("4096, 6144, 8192, 12288, 16384, 24576, 32768"),
            "4KiB 以上没有按整页分档"
        );
        // 分配与清扫两侧都要走档位（只做一侧等于内存泄漏或按错尺寸复用）
        assert!(
            c.contains("big = lx_gc_big_class(size, &want);")
                && c.contains("lx_gc_free_big[big] = *(lx_gc_hdr **)LX_GC_PAYLOAD(f);"),
            "分配没有走中对象空闲链"
        );
        assert!(
            c.contains("(c = lx_gc_big_exact(bs)) >= 0") && c.contains("lx_gc_free_big[c] = h;"),
            "清扫没有把中对象块还回档位链"
        );
        // 退出时中对象链也要清掉，否则 ASan 看到假泄漏
        assert!(
            c.contains("for (size_t c = 0; c < LX_GC_NBIG; c += 1) {"),
            "中对象空闲链没有随程序退出释放"
        );
    }

    /// C11.5（§24.7/§24.8）：堆上限与阻塞点
    #[test]
    fn gc_heap_cap_and_blocking_points_are_wired() {
        let (c, d) = gen_c("fn main() { println(1) }");
        assert!(d.is_empty(), "实际：{d:?}");
        // 堆上限：环境变量配置，逼近时先回收，仍装不下才终止
        assert!(
            c.contains("getenv(\"LX_GC_MAX_HEAP\")")
                && c.contains("lx_gc_committed + total > lx_gc_max_heap")
                && c.contains("panic: out of memory (heap cap %zu)"),
            "缺少 §24.7 的堆上限联动"
        );
        // 阻塞点：进入后不触发回收，退到最外层补一次
        assert!(
            c.contains("void lx_gc_blocking_enter(void) {\n    lx_gc_t.blocking += 1;\n    lx_gc_mark_waiter();\n}")
                && c.contains("void lx_gc_blocking_exit(void) {"),
            "缺少 §24.8 的阻塞点"
        );
        assert!(
            c.contains("if (LX_GC_ON && !lx_gc_t.blocking && !collected")
                && c.contains("int trigger = lx_gc_t.blocking == 0 && LX_GC_ON")
                && c.contains("lx_gc_collect_locked();"),
            "阻塞期没有真正挡住回收"
        );
        assert!(c.contains("blocked=%zu"), "诊断输出没有阻塞计数");
    }

    /// C11.3：阈值走 DESIGN §19.2 的存活堆比例增长，比较口径是已提交字节，
    /// 另外补上大对象处理、分配失败先 GC 重试、以及 `LX_GC_STATS` 诊断
    #[test]
    fn gc_threshold_is_adaptive() {
        let (c, d) = gen_c(
            "fn mk(k: i32): fn(i32): i32 {\n\
                 (x: i32) => x + k\n\
             }\n\
             fn main() {\n\
                 let f = mk(1)\n\
                 println(f(2))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // §19.2：H_next = L + max(L × G, M)
        assert!(
            c.contains("#define LX_GC_GROWTH_PCT 50")
                && c.contains("#define LX_GC_MIN_GROWTH (1 << 18)")
                && c.contains("size_t grow = (lx_gc_committed * (size_t)LX_GC_GROWTH_PCT) / 100;")
                && c.contains(
                    "if (grow < (size_t)LX_GC_MIN_GROWTH) grow = (size_t)LX_GC_MIN_GROWTH;"
                )
                && c.contains("lx_gc_threshold = lx_gc_committed + grow;"),
            "缺少 §19.2 的自适应阈值公式"
        );
        // §24.7 P1-07：与已提交字节比较，不是累计分配量，也不是存活字节
        assert!(
            c.contains("lx_gc_committed + total >= lx_gc_threshold"),
            "触发口径不是已提交字节"
        );
        // §19.1 末句：单块就吃掉阈值一半以上时抬一次阈值
        assert!(
            c.contains("if (LX_GC_ON && total * 2 >= lx_gc_threshold)"),
            "缺少大对象分配的特殊处理"
        );
        // §24.7：分配失败先回收重试一次，再 panic 终止（阻塞期内不回收）
        assert!(
            c.contains("if (!h && LX_GC_ON && !lx_gc_t.blocking && !oom_retry)")
                && c.contains("oom_retry = 1;"),
            "分配失败没有先 GC 重试"
        );
        // §19.3 允许内存统计与诊断，但不向语言层开放手动回收
        assert!(
            c.contains("if (!getenv(\"LX_GC_STATS\")) return;") && c.contains("lx_gc_report();"),
            "缺少 LX_GC_STATS 诊断输出"
        );
        assert!(
            !c.contains("    lx_gc_collect();\n    lx_gc_free_all();"),
            "main 里不该出现手动回收调用"
        );
    }

    /// M1（§17.1 的运行时前提）：GC 多线程化——TLS 私有状态、线程注册表、
    /// 分配锁停世。单线程快路径（lx_gc_mt==0）行为与原实现一致。
    /// M8（§16.7）：`with_timeout` 站点级 poll 的完整形态——先 poll 内层、
    /// Ready 写 Ok、到点取消自己计时器写 Err(Timeout::Expired)、无 waker 退化。
    #[test]
    fn with_timeout_emits_timer_wrapper() {
        let src = r#"
async fn slow(): i32 {
    sleep(50.ms).await
    1
}
async fn use_it(): i32 {
    let r = with_timeout(deadline_in(10.ms), slow()).await
    match r {
        Result::Ok(v) => v,
        Result::Err(t) => -1,
    }
}
fn main() {
    task_group {
        let h = spawn use_it().await
        println(h.await)
    }
}
"#;
        let (c, d) = gen_c(src);
        assert!(d.is_empty(), "实际：{d:?}");
        // 内建单变体类型 + 自己实例化（否则 Result 的 typedef 缺少依赖）
        assert!(
            c.contains("typedef struct Timeout { int32_t tag; } Timeout;"),
            "缺少 Timeout"
        );
        assert!(
            c.contains("typedef struct Result__i32__TTimeout"),
            "缺少 Result 实例"
        );
        assert!(c.contains("typedef struct lx_wt_env"));
        // 站点级 poll，必须先定义后引用
        let def = c
            .find("static int lx_wtpoll_1(void *_envv")
            .expect("缺少 lx_wtpoll_1");
        let use_ = c
            .find("_wf->fn = &lx_wtpoll_1;")
            .expect("没有引用 lx_wtpoll_1");
        assert!(def < use_, "站点级 poll 定义在引用之后");
        // Ready → Ok；到点 → Err(Timeout::Expired)；都要取消自己的计时器
        assert!(c.contains("_r->tag = 0;  /* Ok */") && c.contains("_r->tag = 1;  /* Err */"));
        assert!(c.contains("_r->u.Err.f0.tag = 0;  /* Timeout::Expired */"));
        assert!(c.contains("if (!e->tok) e->tok = lx_timer_register(e->deadline, _w);"));
        assert!(c.contains("if (e->tok) { lx_timer_cancel(e->tok); e->tok = 0; }"));
        // 无 waker 退化同步轮询（1ms 一醒）
        assert!(c.contains("lx_sleep_blocking(1);"), "缺少阻塞退化");
        // 占位符必须已回填
        assert!(
            !c.contains("/*__LX_TIMER_POLLS__*/"),
            "站点级 poll 占位符未回填"
        );
    }

    /// M8（§16.7）：`race` 每次先 poll a 再 b，先 Ready 者胜，结果拷自身。
    #[test]
    fn race_emits_two_branch_poll() {
        let src = r#"
async fn slow(): i32 {
    sleep(50.ms).await
    1
}
async fn quick(): i32 {
    2
}
async fn pick(): i32 {
    race(slow(), quick()).await
}
fn main() {
    task_group {
        let h = spawn pick().await
        println(h.await)
    }
}
"#;
        let (c, d) = gen_c(src);
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("typedef struct lx_race_env"));
        let def = c
            .find("static int lx_racepoll_1(void *_envv")
            .expect("缺少 lx_racepoll_1");
        let use_ = c
            .find("_rf->fn = &lx_racepoll_1;")
            .expect("没有引用 lx_racepoll_1");
        assert!(def < use_, "站点级 poll 定义在引用之后");
        // 先 a 后 b，各拷自己的结果槽
        let a_i = c.find("if (!e->a->fn(").expect("缺少 a 分支");
        let b_i = c.find("if (!e->b->fn(").expect("缺少 b 分支");
        assert!(a_i < b_i, "race 分支顺序不对");
        assert!(c.contains("memcpy(_ret, (char *)e->a + sizeof(lx_future), sizeof(int32_t));"));
        assert!(c.contains("memcpy(_ret, (char *)e->b + sizeof(lx_future), sizeof(int32_t));"));
    }

    /// M8（§16.7）：future 级取消——`lx_future` 带 `cancelled` 位与 `cancel` 钩子，
    /// 超时 / 落败分支就地取消内层（摘掉计时器，不留陈旧唤醒）；取消后重复 poll 幂等。
    #[test]
    fn future_cancel_hook_wired() {
        let src = r#"
async fn slow(): i32 {
    sleep(50.ms).await
    1
}
async fn quick(): i32 {
    2
}
async fn pick(): i32 {
    let r = with_timeout(deadline_in(10.ms), slow()).await
    race(slow(), quick()).await
}
fn main() {
    task_group {
        let h = spawn pick().await
        println(h.await)
        println(pending_timers())
    }
}
"#;
        let (c, d) = gen_c(src);
        assert!(d.is_empty(), "实际：{d:?}");
        // 结构：状态位 + 钩子（取消必须可重入且幂等）
        assert!(c.contains("int cancelled;"), "lx_future 缺少 cancelled 位");
        assert!(
            c.contains("void (*cancel)(void *env);"),
            "lx_future 缺少 cancel 钩子"
        );
        assert!(
            c.contains("if (!f || f->cancelled) return;"),
            "取消未做幂等短路"
        );
        // 三个构造点各自挂自己的钩子
        assert!(
            c.contains("_f->cancel = &lx_sleep_cancel;"),
            "sleep 未挂 cancel"
        );
        assert!(
            c.contains("_wf->cancel = &lx_wt_cancel;"),
            "with_timeout 未挂 cancel"
        );
        assert!(
            c.contains("_rf->cancel = &lx_race_cancel;"),
            "race 未挂 cancel"
        );
        // 超时 = 取消内层；race 胜者取消落败分支
        assert!(c.contains("lx_future_cancel(e->inner);"), "超时未取消内层");
        assert!(c.contains("lx_future_cancel(e->a);"), "race 未取消 a");
        assert!(c.contains("lx_future_cancel(e->b);"), "race 未取消 b");
        // 取消后重复 poll 幂等：sleep 的 st == 2 直接 Ready
        assert!(
            c.contains("if (e->st == 2) return 0;"),
            "sleep 取消后未短路"
        );
        // 可观测性：内建 pending_timers() 直通运行时
        assert!(c.contains("lx_timer_pending()"), "缺少 pending_timers 映射");
    }

    /// M7 状态机里匹配绑定没有 C 声明可写：载荷绑定必须只赋值（槽位是 e->v_*）。
    #[test]
    fn match_binding_in_state_machine_has_no_decl() {
        let src = r#"
async fn f(): i32 {
    sleep(1.ms).await
    let o = Option::Some(5)
    match o {
        Option::Some(v) => v,
        Option::None => 0,
    }
}
fn main() {
    task_group {
        let h = spawn f().await
        println(h.await)
    }
}
"#;
        let (c, d) = gen_c(src);
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            !c.contains("int32_t (e->v_v)"),
            "状态机体里给提升槽位写了 C 声明"
        );
    }

    #[test]
    fn gc_runtime_is_thread_ready() {
        let (c, d) = gen_c("fn main() { println(1) }");
        assert!(d.is_empty(), "实际：{d:?}");
        // 根栈 / keepbuf / 影子标记栈 / 阻塞计数都搬进 per-thread 状态
        assert!(
            c.contains("static __thread lx_gc_tls lx_gc_t;")
                && c.contains("void **keepbuf;")
                && c.contains("lx_gc_mark *mstack;")
                && c.contains("int blocking;"),
            "每线程私有状态没有搬进 TLS"
        );
        // 线程注册表：回收扫的是"每个线程"的根栈与 keepbuf，不再是全局一份
        assert!(
            c.contains("for (lx_gc_tls *t = lx_gc_threads; t; t = t->next)")
                && c.contains("lx_gc_threads = &lx_gc_t;")
                && c.contains("lx_gc_thread_exit(void)"),
            "缺少线程注册表与扫描"
        );
        // 停世即大锁：分配与回收同锁，回收期间 mutator 全部停住
        assert!(
            c.contains("static pthread_mutex_t lx_gc_alloc_mtx = PTHREAD_MUTEX_INITIALIZER;")
                && c.contains("lx_gc_collect_locked();"),
            "缺少分配锁停世"
        );
        // 多线程开关：第二个线程注册才置位，单线程保持无锁快路径
        assert!(
            c.contains("__atomic_store_n(&lx_gc_mt, 1, __ATOMIC_RELEASE);")
                && c.contains("static void lx_gc_lock(void) { if (lx_gc_mt_load()) pthread_mutex_lock(&lx_gc_alloc_mtx); }"),
            "缺少 lx_gc_mt 快路径开关"
        );
        // 停世握手：回收者请求全员停车（want_stop/park 计数/condvar），
        // 等 parked + 执行器安全阻塞到齐才开始扫；mutator 在每次 GC 操作
        // 的出口响应请求（写完缓冲再停车，杜绝 alloc→keep 空窗被收）。
        assert!(
            c.contains("static void lx_gc_safepoint(void)"),
            "缺少安全点函数"
        );
        assert!(
            c.contains("while (lx_gc_parked + lx_gc_safe_blocked < others)"),
            "缺少停车计数等待"
        );
        assert!(
            c.contains(
                "while (lx_gc_want_stop)\n            pthread_cond_wait(&lx_gc_resume_cv, &lx_gc_park_mtx);"
            ),
            "缺少 resume 等待"
        );
        assert!(
            c.contains("lx_gc_t.keepbuf[lx_gc_t.keep_n++] = payload;\n    /* 出口安全点"),
            "keep 缺少出口安全点"
        );
        // 执行器等待点登记为安全阻塞，回收不必等空闲/等句柄的线程停车
        assert!(
            c.contains("lx_gc_mark_waiter();") && c.contains("lx_gc_unmark_waiter();"),
            "执行器等待点没有接入停世协议"
        );
        assert!(c.contains("#include <pthread.h>"), "缺少 pthread 头");
    }

    /// M1（§17.1）：执行器运行时——本地 deque + 注入队列 + steal 队尾 +
    /// 任务体 Panic 记 outcome 不杀线程 + 同步阻塞等待（决定 B）。
    #[test]
    fn executor_runtime_is_emitted() {
        let (c, d) = gen_c("fn main() { println(1) }");
        assert!(d.is_empty(), "实际：{d:?}");
        // 取活顺序：本地队头 → 注入队列 → 从别的线程队列队尾窃取
        let pop = c.find("t = lx_rt_deque_pop(lx_rt_local);").unwrap();
        let inject = c.find("t = lx_rt_inject_pop();").unwrap();
        let steal = c.find("t = lx_rt_steal();").unwrap();
        assert!(pop < inject && inject < steal, "worker 取活顺序不对");
        assert!(
            c.contains("while (p->next) { prev = p; p = p->next; }"),
            "steal 没有从队尾取（FIFO）"
        );
        // worker 内 Panic：装 unwind 帧捕获，记 outcome、复位 panicking
        assert!(
            c.contains("t->panicked = 1;")
                && c.contains("t->panic_msg = lx_panic_msg;")
                && c.contains("lx_panicking = 0;"),
            "任务体 Panic 没有被捕获成 outcome"
        );
        // 决定 B：句柄等待 = 同步阻塞；收工 join 全部 worker
        assert!(
            c.contains("while (!t->done) pthread_cond_wait(&t->cv, &t->mtx);")
                && c.contains("pthread_join(lx_rt_tids[i], NULL);"),
            "缺少阻塞等待与 shutdown join"
        );
        // 默认核数 + LX_THREADS 覆盖（决定 C）
        assert!(
            c.contains("getenv(\"LX_THREADS\")") && c.contains("sysconf(_SC_NPROCESSORS_ONLN)"),
            "缺少 worker 数配置"
        );
        // Windows / MinGW 没有 sysconf，核数要走 Win32（CI 的 win 冒烟就栽在这）
        assert!(
            c.contains("#ifdef _WIN32") && c.contains("GetSystemInfo(&si);"),
            "缺少 Windows 核数分支"
        );
    }

    #[test]
    fn spawn_thread_is_wired_end_to_end() {
        let (c, d) = gen_c(
            "fn main() {\n    let h = spawn_thread { 42 }\n    let v = h.await\n    println(v)\n    let h2 = spawn_thread { 7 }\n    println(0)\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 运行时：句柄是 GC 对象，结果槽内联其后（GC 扫描经句柄可达）
        assert!(
            c.contains("typedef struct lx_thread_handle")
                && c.contains("sizeof(int32_t), &lx_thread_body_")
                && c.contains("static void *lx_thread_body_")
                && c.contains("memcpy(lx_thread_ret(_h), &_r, sizeof(_r));")
                && c.contains("void *lx_thread_wait(lx_thread_handle *h)"),
            "spawn_thread 运行时没有接上"
        );
        // 句柄局部量登记成根（env 与结果槽都经它保活）
        assert!(
            c.contains("lx_gc_push(&v_h, sizeof(v_h) / sizeof(void *));"),
            "句柄没有登记成 GC 根"
        );
        // await：memcpy 回传结果值
        assert!(
            c.contains("memcpy(&_v") && c.contains("sizeof(_v"),
            "await 没有把结果从句柄拷出"
        );
        // 块退出自动 join（等待而非取消，§17.4）：h 被 await（视为移出），
        // 未等待的 h2 由函数出口补 join
        assert!(
            c.contains("lx_thread_ensure_join(LX_RELOAD(v_h2));"),
            "块退出没有自动 join 未等待的句柄"
        );
        // trampoline 捕 panic 记 outcome、复位 panicking、退出注销 GC TLS
        assert!(
            c.contains("_h->has_panic = 1;") && c.contains("lx_gc_thread_exit();"),
            "线程体缺少 panic 捕获 / GC 注销"
        );
    }

    #[test]
    fn block_value_survives_trailing_cleanup() {
        // 块尾要补 defer 清理 + rethrow（§5.1 / §9.4），尾表达式不再是语句表达式的
        // 最后一句。没有期望类型时也必须先把值落进临时量，否则整块降成 void，
        // C 侧报 "initializing 'int32_t' with an expression of incompatible type 'void'"。
        let (c, d) = gen_c(
            "fn main() {\n    let x = {\n        let a = 1\n        let b = 2\n        a + b\n    }\n    println(x)\n}\n",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 声明、赋值、交出三步都落在 `m_blk` 临时量上
        assert!(c.matches("m_blk").count() >= 3, "块值没有落到临时量：{c}");
    }

    #[test]
    fn closure_block_tail_enum_variant_keeps_value() {
        // 闭包块体的尾表达式是无载荷 enum 变体（`E::B`，两段路径）时，块尾类型要
        // 能从符号表推出来。推不出来就会被当成 `()`：lambda 生成 `static void`，
        // 尾值变成 `(void)(((E){ .tag = 1 }))` 被丢掉，调用方读到的返回值是垃圾。
        let (c, d) = gen_c(
            "enum E {\n    A,\n    B\n}\nfn main() {\n    let f = () => {\n        let k = 1\n        E::B\n    }\n    match f() {\n        E::A => println(\"a\")\n        E::B => println(\"b\")\n    }\n}\n",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            !c.contains("static void lx_lambda_1"),
            "闭包块被压成 void，尾值丢了：{c}"
        );
        assert!(
            c.contains("lx_lambda_1(void *_env) {"),
            "找不到闭包函数定义：{c}"
        );
    }

    #[test]
    fn defer_byval_read_scalar_enters_frame_slot() {
        // ③ §9 阶段 2：defer 体按值读的标量搬进帧值槽（静态存储期），不再靠
        // `volatile`。值槽是 arena 里的对象，C11 7.13.2.1 管不到它。
        let (c, d) = gen_c(
            "fn f(): i64 {\n    let mut k = 0_i64\n    defer println(k)\n    k = 7\n    panic(\"boom\")\n    0\n}\nfn main() { println(f()) }\n",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_frg_") && c.contains("->v_k ="),
            "defer 按值读的标量没进帧值槽：{c}"
        );
        assert!(
            !c.contains("volatile int64_t v_k"),
            "标量还在靠 volatile：{c}"
        );
    }

    #[test]
    fn addr_scalar_enters_frame_slot() {
        // ③ §9 阶段 3：取过地址的标量也进值槽。留在栈上时 -O2 读回寄存器残值
        //（实测 4484040919）；进链后是 `__thread` 静态存储期，取址自然变成
        // `&_fr{fid}->v_k`，形参 `T *` 收的是普通指针，没有 `volatile` 传染。
        let (c, d) = gen_c(
            "fn bump(p: &mut i64) { *p = *p + 1 }\nfn f(): i64 {\n    let mut k = 0_i64\n    defer println(k)\n    let mut i = 0_i64\n    while i < 3 {\n        bump(&mut k)\n        i += 1\n    }\n    panic(\"boom\")\n    0\n}\nfn main() { println(f()) }\n",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            !c.contains("volatile int64_t v_k"),
            "取过地址的标量不该加 volatile：{c}"
        );
        assert!(c.contains("->v_k"), "取过地址的标量没进值槽：{c}");
        assert!(
            c.contains("bump(&_fr") || c.contains("bump((&_fr"),
            "取址没落到值槽上：{c}"
        );
    }

    #[test]
    fn defer_byval_read_aggregate_enters_frame_slot() {
        // 聚合量进值槽：加限定符会让 GC 根 / drop 的 `&slot` 撞 `T *` 形参
        //（已实测有警告），阶段 1 起改走静态存储期的值槽。
        let (c, d) = gen_c(
            "struct P { x: i64 }\nfn f() {\n    let p = P { x: 1 }\n    defer println(p.x)\n    panic(\"boom\")\n}\nfn main() { f() }\n",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(!c.contains("volatile P v_p"), "聚合量不该加 volatile：{c}");
        assert!(c.contains("P v_p"), "`p` 的声明不见了：{c}");
    }

    #[test]
    fn try_early_return_exits_frame_chain() {
        // `?` 提前返回同样是一次函数出口：只跑 defer/cleanup 就 `return` 会把
        // 展开帧留在链上（payload 帧不回收，arena 水位不归零）。
        let (c, d) = gen_c(
            "struct P { x: i64 }\nfn wrap(n: i64): Option<i64> {\n    if n < 0 { Option::None } else { Option::Some(n) }\n}\nfn f(n: i64): Option<i64> {\n    let mut s = P { x: 0_i64 }\n    defer println(s.x)\n    s.x = n\n    let v = wrap(n)?\n    Option::Some(v + s.x)\n}\nfn main() {\n    let _r = f(-1)\n}\n",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        let line = c
            .lines()
            .find(|l| l.contains(" = lx_wrap("))
            .expect("找不到 `?` 的展开语句");
        assert!(
            line.contains("lx_frame_exit();") || line.contains("lx_slot_exit(&_lx_u"),
            "`?` 早退没弹帧链：{line}"
        );
        // 阶段 5：块级单帧只剩值槽要退，控制流链由函数级 `_lx_fn` 一次退完
        assert!(
            line.contains("lx_unwind_top = _lx_fn.prev;"),
            "`?` 早退没退出函数帧链：{line}"
        );
        assert!(
            line.contains("lx_frame_retire_flush();"),
            "`?` 早退没有回收待释放帧：{line}"
        );
    }

    #[test]
    fn cleanup_report_crosses_protection_boundaries() {
        let (c, d) = gen_c(
            "fn f(n: i64): i64 { n }\nfn main() {\n    task_group {\n        let h = spawn f(1)\n        let v: i64 = h.await\n        println(v)\n        println(cleanup_task_total(&h))\n        println(cleanup_task_panic(&h))\n        println(cleanup_task_cancelled(&h))\n    }\n}\n",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // §9.4 归并：只搬记录不分配
        assert!(
            c.contains(
                "static void lx_cleanup_merge(lx_cleanup_report *dst, const lx_cleanup_report *src)"
            ) && c.contains("lx_cleanup_merge(lx_cleanup_sink, r);"),
            "归并入口没有接上"
        );
        // §10.4：任务体是保护边界，入口把 sink 指向自己的报告、出口还原
        assert!(
            c.contains("lx_cleanup_report *_lx_sink = lx_cleanup_sink;")
                && c.contains("lx_cleanup_sink = &_h->cleanup;")
                && c.contains("lx_cleanup_sink = LX_RELOAD(_lx_sink);"),
            "任务体没有把报告汇到边界"
        );
        // 取消不算失败：只留标志，不进 total()
        assert!(
            c.contains("if (_h->cancelled) _h->cleanup.cancelled = 1;"),
            "取消标志没有落到边界报告"
        );
        // 边界向组归并（O(1)，句柄释放前完成）
        assert!(
            c.contains("lx_cleanup_merge(&g->cleanup, &h->cleanup);")
                && c.contains("lx_task_group_task_done(_h);"),
            "组没有接收子任务报告"
        );
        // 函数出口 flush（形参 / 块尾 / 提前 return 三处都发）
        assert!(
            c.matches("lx_cleanup_flush(&_lx_rep);").count() >= 3,
            "函数出口没有统一 flush"
        );
        // 读取接口：从句柄上的报告取（`&h` 是二级指针，要先解一层）
        assert!(
            c.contains("lx_cleanup_total(&((*(")
                && c.contains("cleanup.has_panic != 0")
                && c.contains("cleanup.cancelled != 0"),
            "边界报告的读取接口没有接上"
        );
        // 清理路径本身不分配：flush 只归并 + 清零；spill 只在 main 的退出钩子里
        let fs = c
            .find("static void lx_cleanup_flush(lx_cleanup_report *r) {")
            .expect("没有 flush 定义");
        let fe = fs + c[fs..].find("\n}\n").expect("flush 没有结尾");
        let flush = &c[fs..fe];
        assert!(
            !flush.contains("spill") && !flush.contains("malloc"),
            "清理路径上调了 spill / 分配：{flush}"
        );
        assert_eq!(c.matches("lx_cleanup_spill(&_lx_rep);").count(), 1);
    }
    #[test]
    fn task_group_is_wired_end_to_end() {
        let (c, d) = gen_c(
            "fn f(n: i64): i64 { n * 2 }\nfn main() {\n    task_group {\n        let h = spawn f(21)\n        let v = h.await\n        println(v)\n    }\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 运行时：组是 malloc 的引用计数结构；句柄是 malloc 的纯 C 结构
        assert!(
            c.contains("typedef struct lx_task_group")
                && c.contains("static lx_task_handle *lx_task_spawn(")
                && c.contains("void lx_task_group_end(lx_task_group *g)")
                && c.contains("void *lx_task_wait(lx_task_handle *h)")
                && c.contains("void lx_task_handle_release(lx_task_handle *h)"),
            "task_group / spawn 运行时没有接上"
        );
        // spawn：闭包提交 managed 任务（lx_rt_run 跑完自回收），任务体包装带
        // TLS 上下文保存/恢复 + panic 捕获 + 组计数归还
        assert!(
            c.contains("lx_rt_submit_ex(body, h, 1);")
                && c.contains("static void lx_task_body_")
                && c.contains("memcpy(lx_task_ret(_h), &_r, sizeof(_r));")
                && c.contains("lx_task_group_task_done(_h);"),
            "spawn 没有接上执行器"
        );
        // §16.6：正常退出取块值后 drain（结构化并发）
        assert!(
            c.contains("lx_task_group_end(_tg"),
            "task_group 块退出没有 drain"
        );
        // §17.7：块进入时登记到 TLS 父链，组级取消才能一路向下传
        assert!(
            c.contains("lx_task_group_enter(_tg"),
            "task_group 块没有登记父链"
        );
        // await：memcpy 回传结果值
        assert!(
            c.contains("lx_task_wait(") && c.contains("sizeof(_v"),
            "await 没有把结果从句柄拷出"
        );
    }

    #[test]
    fn executor_wakes_idle_worker_on_local_push() {
        // §17.1：工作线程里 spawn 只把任务压进自己的 deque，提交者往往随即
        // 阻塞在 lx_task_wait 上——不顺手唤醒一个空闲 worker，任务就没人
        // 偷（空闲线程只在 inject 入队时被广播），于是偶发挂死。
        let (c, d) = gen_c(
            "fn f(n: i64): i64 { n }\nfn main() {\n    task_group {\n        let h = spawn f(1)\n        println(h.await)\n    }\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        let i = c
            .find("lx_rt_deque_push(lx_rt_local, t)")
            .expect("没有本地入队");
        let seg: String = c[i..].chars().take(600).collect();
        assert!(
            seg.contains("pthread_cond_signal(&lx_rt_idle_cv);"),
            "本地入队没有唤醒空闲 worker：{seg}"
        );
        // 唤醒必须持 inject 锁：空闲线程正在该锁上等 condvar
        assert!(
            seg.contains("pthread_mutex_lock(&lx_rt_inject_mtx);"),
            "唤醒没有持 inject 锁：{seg}"
        );
    }

    #[test]
    fn task_group_end_runs_on_early_return_path() {
        // §16.6：`return` 提前离开 task_group 块也要 drain（走 defer 机制）
        let (c, d) = gen_c(
            "fn f(n: i64): i64 { n }\nfn g(): i64 {\n    task_group {\n        let h = spawn f(1)\n        if n_exists() { return 1 }\n        let v = h.await\n        v\n    }\n}\nfn n_exists(): bool { false }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // §17.7：`return` 提前离开先发组级取消，再走 abort（取消 + drain）——
        // 否则句柄释放的 drain 会阻塞等长任务跑满，取消形同虚设
        assert!(
            c.contains("lx_task_group_cancel(_tg") && c.contains("lx_task_group_abort(_tg"),
            "return 路径没有先取消再 drain task_group"
        );
    }

    #[test]
    fn spawn_handle_release_waits_on_scope_exit() {
        // 句柄先于块结束离开作用域：释放路径 = 等待 + 归还组引用
        let (c, d) = gen_c(
            "fn f(n: i64): i64 { n }\nfn main() {\n    task_group {\n        {\n            let h = spawn f(1)\n            (void)0\n        }\n        println(0)\n    }\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_task_handle_release(LX_RELOAD(v_h));"),
            "句柄作用域退出没有等待并归还组引用"
        );
    }

    #[test]
    fn spawn_blocking_is_wired_end_to_end() {
        let (c, d) = gen_c(
            "blocking fn rd(n: i64): i64 { n * 2 }\nfn main() {\n    let h = spawn_blocking rd(21)\n    let v = h.await\n    println(v)\n    task_group {\n        let h2 = spawn_blocking rd(1)\n        let v2 = h2.await\n        println(v2)\n    }\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 阻塞池运行时：独立队列 + 懒启动（默认 2×核数，LX_BLOCKING 覆盖）
        assert!(
            c.contains("static void *lx_rt_blocking_main(void *arg)")
                && c.contains("lx_rt_blocking_kickoff(void)")
                && c.contains("getenv(\"LX_BLOCKING\")")
                && c.contains("(c > 0 ? (int)c : 1) * 2"),
            "阻塞池运行时没有接上"
        );
        // spawn_blocking：同 spawn 的任务体包装，提交走阻塞队列，组可 NULL
        assert!(
            c.contains("static lx_task_handle *lx_task_spawn_blocking(")
                && c.contains("lx_rt_submit_blocking(body, h, 1);")
                && c.contains("lx_task_spawn_blocking(&_st")
                && c.contains("if (g) {"),
            "spawn_blocking 没有接上阻塞池"
        );
        // shutdown 停阻塞池
        assert!(
            c.contains("lx_rt_bstopping = 1;") && c.contains("pthread_join(lx_rt_btids[i], NULL);"),
            "shutdown 没有停阻塞池"
        );
        // 组内 spawn_blocking 计入组（第二个调用传 _tgN）；块外传 NULL
        assert!(c.contains(", _tg"), "组内 spawn_blocking 没有计入组 drain");
        assert!(
            c.contains("(lx_task_group *)0);"),
            "块外 spawn_blocking 没有传 NULL 组"
        );
    }

    #[test]
    fn blocking_pool_kickoff_is_serialized_and_wakes_one_worker() {
        // M9（§17.5）：懒启动只有一个赢家；提交只唤醒一个 worker
        let (c, d) = gen_c(
            "blocking fn rd(n: i64): i64 { n }
fn main() {
    let h = spawn_blocking rd(1)
    println(h.await)
}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 建池锁：kickoff 全程持锁，避免并发首提各建一套线程
        assert!(
            c.contains("static pthread_mutex_t lx_rt_bstart_mtx = PTHREAD_MUTEX_INITIALIZER;"),
            "懒启动没有建池锁"
        );
        let i = c
            .find("lx_rt_blocking_kickoff(void) {")
            .expect("没有 kickoff");
        let seg: String = c[i..].chars().take(900).collect();
        assert!(
            seg.contains("pthread_mutex_lock(&lx_rt_bstart_mtx);")
                && seg.contains("pthread_mutex_unlock(&lx_rt_bstart_mtx);"),
            "kickoff 没有在锁内判定/建池：{seg}"
        );
        // 提交走 signal；broadcast 只留给 shutdown（唤醒所有空闲线程退出）
        assert!(
            c.contains("pthread_cond_signal(&lx_rt_bq_cv);"),
            "提交阻塞任务没有唤醒 worker"
        );
        assert_eq!(
            c.matches("pthread_cond_broadcast(&lx_rt_bq_cv);").count(),
            1,
            "阻塞队列的 broadcast 只应在 shutdown 出现一次"
        );
    }

    #[test]
    fn blocking_task_body_suspends_and_returns_to_blocking_pool() {
        // M9（§17.16）：阻塞池也有自己的队列，阻塞任务体里的真挂起合法——
        // 挂起恢复经 lx_task_resubmit 按句柄的 blocking 标记回到阻塞池，
        // 不会被搬到工作池占 async worker
        let (c, d) = gen_c(
            "blocking fn rd(n: i64): i64 { n }
fn main() {
    let h = spawn_blocking {
        sleep(5).await
        rd(1)
    }
    println(h.await)
    println(on_blocking_pool())
}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 池归属标记 + 统一的重入队入口
        assert!(
            c.contains("h->blocking = 1;") && c.contains("static void lx_task_resubmit("),
            "阻塞句柄没有标记池归属 / 没有重入队入口"
        );
        assert!(
            c.contains("lx_rt_submit_blocking((void (*)(void *, lx_rt_task *))h->body_fn, h, 1);"),
            "lx_task_resubmit 的阻塞分支没有回到阻塞队列"
        );
        // 任务体的 poll 循环与 waker 恢复都走 lx_task_resubmit
        assert!(
            c.contains("lx_task_resubmit(_h);") && c.contains("lx_task_resubmit(h);"),
            "挂起恢复路径没有按池归属重入队"
        );
        // 阻塞 worker 线程置 TLS 标志，观测内建读它
        assert!(
            c.contains("lx_rt_in_blocking_worker = 1;") && c.contains("lx_on_blocking_pool()"),
            "阻塞池池归属观测没有接上"
        );
        // 阻塞任务体编译成可挂起的 poll 形态（不是同步 trampoline）
        assert!(c.contains("int _pr;"), "阻塞任务体没有编译成挂起可恢复形态");
    }

    #[test]
    fn handle_await_suspends_and_wakes_via_waiters() {
        // M10（§16.3）：async fn 顶层语句位置 await 句柄——生成句柄边界
        //（poll → 存 state → Pending 让出；Ready 取值），完成方经等待链唤醒
        let (c, d) = gen_c(
            "blocking fn rd(n: i64): i64 { n }
async fn w(): i64 {
    let b = spawn_blocking { rd(1) }
    let v: i64 = b.await
    v
}
fn main() {
    task_group {
        let h = spawn w().await
        let vv: i64 = h.await
        println(vv)
    }
    println(pending_timers())
}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("if (lx_task_await_poll(e->_p0, _w)) { e->_state = 1; lx_unwind_top = _lx_usm.prev; lx_gc_scope_pop(); return 1; }"),
            "没有生成句柄挂起边界（avam 没切出 case）"
        );
        assert!(
            c.contains("lx_task_await_done(e->_p0)"),
            "Ready 路径没有取句柄结果"
        );
        assert!(
            c.contains("lx_task_handle * _p0;"),
            "边界槽不是句柄类型（应存 lx_task_handle *）"
        );
        assert!(
            c.contains("typedef struct lx_hwait") && c.contains("lx_hwait *waiters;"),
            "句柄没有等待方链"
        );
        assert!(
            c.contains("static void lx_task_finish(lx_task_handle *h)")
                && c.contains("lx_task_finish(_h);"),
            "任务体没有走统一完成出口"
        );
        assert!(
            c.contains("lx_waker_wake(w->waker);"),
            "完成路径没有唤醒挂起的等待方"
        );
    }

    #[test]
    fn handle_await_at_task_group_top_level_flattens_into_state_machine() {
        // §16.3 + §16.6（M11）：语句位置的 `task_group` 展平进外层状态机——
        // 组上下文只在 case 0 初始化一次，组内顶层 `h.await` 切边界真挂起，
        // Pending 出口把 TLS 组上下文退回父组、恢复时接回来，退出走统一 drain。
        let (c, d) = gen_c(
            "blocking fn rd(n: i64): i64 { n }
async fn w(): i64 {
    let mut r: i64 = 0
    task_group {
        let b = spawn_blocking { rd(3) }
        let v: i64 = b.await
        r = v
    }
    r
}
fn main() {
    let h = spawn_blocking { rd(4) }
    println(h.await)
}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("e->_g0 = lx_task_group_new();")
                && c.contains("lx_task_group_enter(e->_g0);"),
            "组上下文没有落在状态机 env 槽里"
        );
        assert!(
            c.contains("if (lx_task_await_poll(e->_p0, _w)) { e->_state = 1; lx_task_group_suspend(e->_g0); lx_unwind_top = _lx_usm.prev; lx_gc_scope_pop(); return 1; }"),
            "组内顶层句柄 await 没有切成真挂起边界"
        );
        assert!(
            c.contains("lx_task_group_resume(e->_g0);"),
            "挂起恢复没有把组上下文接回 TLS"
        );
        assert!(
            c.contains("lx_task_group_end(e->_g0);"),
            "展平组退出没有走统一 drain"
        );
    }

    #[test]
    fn handle_await_in_nested_block_inside_task_group_stays_blocking() {
        // 展平只到组体顶层语句这一层：组体里的控制流块仍是嵌套位置，句柄
        // await 只能走同步等待（真挂起源在那层会被 sema E0408 拦下）
        let (c, d) = gen_c(
            "blocking fn rd(n: i64): i64 { n }
async fn w(fl: bool): i64 {
    task_group {
        let b = spawn_blocking { rd(3) }
        if fl {
            let v: i64 = b.await
            println(v)
        }
    }
    0
}
fn main() {
    let h = spawn_blocking { rd(4) }
    println(h.await)
}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            !c.contains("lx_task_await_poll(e->"),
            "组内控制流块里的句柄 await 不应切成真挂起"
        );
        assert!(c.contains("lx_task_wait("), "应保留同步等待");
    }

    #[test]
    fn handle_await_in_let_bound_task_group_stays_blocking() {
        // `let v = task_group { .. }` 不展平（组体是表达式块），保持 M10 的
        // 嵌套 + 同步阻塞语义
        let (c, d) = gen_c(
            "blocking fn rd(n: i64): i64 { n }
async fn w(): i64 {
    let g: i64 = task_group {
        let b = spawn_blocking { rd(3) }
        let v: i64 = b.await
        v
    }
    g
}
fn main() {
    let h = spawn_blocking { rd(4) }
    println(h.await)
}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_task_group *_tg"), "let 绑定的组仍走嵌套块");
        assert!(!c.contains("e->_g0"), "let 绑定的组不该展平进 env 槽");
    }

    #[test]
    fn async_fn_future_is_wired_end_to_end() {
        let (c, d) = gen_c(
            "async fn inner(n: i32): i32 { n * 2 }\nasync fn fetch(): i32 { inner(21).await }\nfn main() {\n    task_group {\n        let h = spawn fetch().await\n        let v = h.await\n        println(v)\n    }\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 运行时：Future 是 GC 对象（fn + env + 内联结果槽）；M7 poll 协议
        assert!(
            c.contains("typedef struct lx_future")
                && c.contains("int (*fn)(void *env, void *ret, void *waker);")
                && c.contains("lx_gc_alloc(sizeof(lx_future) + sizeof(int32_t))"),
            "Future 运行时没有接上"
        );
        // 非 suspending async fn 调用 = 构造（不执行）：per-site trampoline + env 打包
        assert!(
            c.contains("static int lx_async_tramp_")
                && c.contains("->fn = &lx_async_tramp_")
                && c.contains("typedef struct { int32_t f0; } _fe"),
            "async fn 调用没有构造 Future"
        );
        // trampoline 把 async fn 的结果 memcpy 进 future 的结果槽（Ready）
        assert!(
            c.contains("if (ret) { memcpy(ret, &_r, sizeof(_r)); }"),
            "trampoline 没有写结果槽"
        );
        // await：读内联结果槽（经 future 的根保持可达）；poll 调用带 waker 位
        assert!(
            c.contains("(char *)_fa") && c.contains("sizeof(lx_future), sizeof(_fr"),
            "await 没有从结果槽取值"
        );
        // 任务体包装闭包能拿到 await 的值（peek_ty 认识 Future）
        assert!(
            c.contains("static int32_t lx_lambda_"),
            "任务闭包尾类型没有推断成 Future 的 Output"
        );
    }

    #[test]
    fn async_main_gets_a_driver_wrapper() {
        // `async fn main` 真挂起时只有 `lx_main_poll` 状态机，原先 `int main`
        // 还在调不存在的 `lx_main`，链接期 `Undefined symbols: _lx_main`。
        // 现在入口要补一个驱动循环：env 零初始化 + 登记成 GC 根 + poll 到完成。
        let (c, d) = gen_c(
            "async fn add(a: i32, b: i32): i32 {\n    yield_now().await\n    a + b\n}\nasync fn main() {\n    let x = add(2, 3).await\n    println(x)\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_main_poll((void *)e, (void *)0, (void *)0))"),
            "入口没有 poll 驱动：{c}"
        );
        assert!(
            c.contains("lx_fe_main *e = (lx_fe_main *)lx_gc_alloc(sizeof(lx_fe_main));"),
            "入口没有为 main 的状态机申请 env：{c}"
        );
        assert!(
            c.contains("lx_gc_keep((void *)e);"),
            "main 的 env 没登记成 GC 根（poll 里的分配会把它收走）：{c}"
        );
    }

    #[test]
    fn map_upsert_with_closures_emits_lazy_call_and_slot_pointer() {
        // `get_or_insert_with`：默认值只在未命中时求值，插入后重取下标
        let (c, d) = gen_c(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n    m.insert(\"a\", 1)\n\
             let r = m.get_or_insert_with(\"b\", () => 2)\n    println(*r)\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_slot("), "没有槽位查找：{c}");
        assert!(
            c.contains("if (!_gif") && c.contains("_insert("),
            "默认值没有包在「未命中」分支里：{c}"
        );
        // `and_modify`：把 `&vals[i]` 交给闭包，返回是否命中
        let (c2, d2) = gen_c(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n    m.insert(\"a\", 1)\n\
             let b = m.and_modify(\"a\", (x: &mut i32) => { *x = *x + 1 })\n    println(b)\n}",
        );
        assert!(d2.is_empty(), "实际：{d2:?}");
        assert!(
            c2.contains("_amf") && c2.contains("vals[_ami"),
            "闭包没拿到槽位地址：{c2}"
        );
    }

    #[test]
    fn map_values_mut_yields_slot_addresses() {
        // 元素类型 `&mut V` 让 `next` 写的是表内槽位地址，`*v = …` 才落回缓冲区
        let (c, d) = gen_c(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n    m.insert(\"a\", 1)\n\
             for v in m.values_mut() {\n        *v = 9\n    }\n    println(m.get_or(\"a\", 0))\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("&s->src.vals[_j]"),
            "可变值迭代没有写槽位地址：{c}"
        );
        // 成对迭代把地址放在元组第二字段
        let (c2, d2) = gen_c(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n    m.insert(\"a\", 1)\n\
             for e in m.iter_mut() {\n        *e.1 = 5\n    }\n    println(m.get_or(\"a\", 0))\n}",
        );
        assert!(d2.is_empty(), "实际：{d2:?}");
        assert!(c2.contains(".f1 = &s->src.vals[_j]"), "{c2}");
    }

    #[test]
    fn map_get_or_insert_reloads_slot_after_insert() {
        // 插入可能扩容/重排，下标必须在插入后重算，否则写的是旧桶
        let (c, d) = gen_c(
            "fn main() {\n    let mut m: Map<str, i32> = Map::new()\n    let r = m.get_or_insert(\"a\", 3)\n    *r = *r + 1\n    println(m.get_or(\"a\", 0))\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("_slot("), "没有槽位查找：{c}");
        assert!(
            c.contains("_insert(") && c.contains("&("),
            "没有插入后重取地址：{c}"
        );
    }

    #[test]
    fn task_done_runs_before_finish_so_handle_is_not_used_after_release() {
        // 回归：任务体收尾若先 `lx_task_finish` 再 `lx_task_group_task_done`，
        // 等待方（release）拿到 done 就 free 句柄，worker 再读 h->group 是 UAF
        // ——Linux 上 `spawn { … }` + `h.await` 约三分之一概率 SIGSEGV。
        let (c, d) = gen_c(
            "fn main() {\n    task_group {\n        let h = spawn { println(7) }\n        let r = h.await\n        println(1)\n    }\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_task_group_task_done(_h);\n    lx_task_finish(_h);"),
            "任务体收尾顺序反了（不先归还组再置 done 会 UAF）：{c}"
        );
    }

    #[test]
    fn iter_mut_writes_element_address() {
        // `iter_mut` 的元素是 `&mut T`：句柄的 next 形参必须是 `T **out`，
        // 并且写的是元素地址（`*out = &data[i]`），循环展开才能 `*x = …` 落盘。
        let src = "fn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    for x in v.iter_mut() { *x = *x * 2 }\n    println(v[0])\n}";
        let (c, d) = gen_c(src);
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("bool (*nx)(void *, int32_t * *out); } lx_iter_mri32;"),
            "没有按 `&mut i32` 生成迭代器句柄：{c}"
        );
        assert!(
            c.contains("*out = &((int32_t *)s->src.data)[s->i];"),
            "next 没有写元素地址：{c}"
        );
        assert!(
            c.contains("int32_t * v_x = __x"),
            "循环变量不是 `&mut i32`（`int32_t *`）：{c}"
        );
    }

    #[test]
    fn env_builtins_emit_getenv_wrapper_and_option() {
        // `env(name)` 不能把 `getenv` 的指针直接塞进 `lx_str`：那块内存属于
        // 进程环境、且随时可能被 setenv 重写，必须先复制进 GC 堆。缺键落 None。
        let src = "fn main() {\n    println(env(\"HOME\").unwrap_or(\"none\"))\n    println(set_env(\"A\", \"b\"))\n}";
        let (c, d) = gen_c(src);
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("static bool lx_env_get(lx_str name, lx_str *out)"),
            "缺少读环境变量的 helper：{c}"
        );
        assert!(
            c.contains("static bool lx_env_set(lx_str name, lx_str val)"),
            "缺少写环境变量的 helper：{c}"
        );
        assert!(c.contains("if (lx_env_get("), "`env` 没有走 helper：{c}");
        assert!(c.contains("lx_env_set("), "`set_env` 没有走 helper：{c}");
        assert!(c.contains("_eo.tag = 1;"), "缺键没有落到 None：{c}");
    }

    #[test]
    fn random_builtins_emit_thread_local_and_empty_range_panic() {
        // 随机数状态必须线程私有（各 worker 一份，不抢全局锁、不进 GC 堆）；
        // `rand_range` 的空区间按 `0..n` 越界口径 panic，不静默给 lo。
        let src =
            "fn main() {\n    seed(1)\n    println(random())\n    println(rand_range(0, 10))\n}";
        let (c, d) = gen_c(src);
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("static __thread uint64_t lx_rand_state;"),
            "随机数状态不是线程私有的：{c}"
        );
        assert!(c.contains("static uint64_t lx_rand_next(void)"), "{c}");
        assert!(c.contains("lx_rand_seed("), "`seed` 没有接 helper：{c}");
        assert!(
            c.contains("if (_hi <= _lo) lx_panic_raise("),
            "空区间没有 panic：{c}"
        );
    }

    #[test]
    fn args_builtin_captures_argv_and_builds_vec() {
        // 入口必须收 `argc/argv` 并先交给 runtime（`args()` 才有东西可给）；
        // `args()` 把捕获的参数包成 `Vec<str>`，元素是 argv 视图、不复制字节。
        let src = "fn main() {\n    let a = args()\n    println(a.len())\n}";
        let (c, d) = gen_c(src);
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("int main(int argc, char **argv)"),
            "入口没有收参数：{c}"
        );
        assert!(
            c.contains("lx_args_capture(argc, argv);"),
            "入口没有交参数给 runtime：{c}"
        );
        assert!(
            c.contains("static void lx_args_capture(int argc, char **argv)"),
            "缺少参数捕获 helper：{c}"
        );
        assert!(c.contains("argv + 1"), "argv[0]（程序名）没有被跳过：{c}");
        assert!(
            c.contains("lx_arg_at(_ai)"),
            "`args()` 没有按序号取参数：{c}"
        );
        assert!(
            c.contains("for (int64_t _ai = 0; _ai < _an; _ai += 1)"),
            "`args()` 没有按长度遍历：{c}"
        );
    }

    #[test]
    fn wallclock_builtins_emit_utc_iso_and_panic_out_of_range() {
        // 墙钟必须与单调时钟分开：`unix_*` 读 `CLOCK_REALTIME`，`monotonic_ms`
        // 读已有的 `lx_now_ms`；`utc_iso` 在四位年域外 panic，不夹到 9999 输出错日期。
        let src = "fn main() {\n    println(unix_sec())\n    println(unix_ms())\n    println(monotonic_ms())\n    println(utc_iso(0))\n}";
        let (c, d) = gen_c(src);
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("static int64_t lx_wall_ms(void)"),
            "缺少墙钟毫秒 helper：{c}"
        );
        assert!(
            c.contains("static int64_t lx_wall_sec(void)"),
            "缺少墙钟秒 helper：{c}"
        );
        assert!(
            c.contains("static lx_str lx_utc_iso(int64_t sec)"),
            "缺少 UTC 格式化 helper：{c}"
        );
        assert!(c.contains("lx_wall_sec()"), "`unix_sec` 没接墙钟：{c}");
        assert!(c.contains("lx_wall_ms()"), "`unix_ms` 没接墙钟：{c}");
        assert!(c.contains("lx_utc_iso("), "`utc_iso` 没有走 helper：{c}");
        assert!(
            c.contains("utc_iso: 超出 0000-9999 年范围"),
            "越界没有 panic：{c}"
        );
        // 单调读数仍走原来的单调时钟，不能偷换成墙钟
        assert!(c.contains("int64_t lx_now_ms(void)"), "单调时钟被删了？{c}");
    }

    #[test]
    fn set_impl_methods_dispatch_as_set_not_map() {
        // 回归：`Set<T>` 在代码生成里是「值恒为 bool 的 Map」，早先只按 Map
        // 查方法表，`impl Set<T>` 里写的方法永远找不到（报「只支持直接函数
        // 调用」）。现在先按名字查 ("Set", 方法名)，命中就按 `Set__<T>` 单态化。
        let src = "impl<T: Ord> Set<T> {\n    fn has_one(&self, x: T): bool {\n        return self.contains(x)\n    }\n}\nfn main() {\n    let mut s: Set<i32> = Set::new()\n    s.insert(1)\n    let b = s.has_one(1)\n    println(b)\n}";
        let (c, d) = gen_c(src);
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("Set__i32_has_one"),
            "impl Set<T> 的方法没有按 Set 前缀单态化：{c}"
        );
        assert!(
            !c.contains("Map__i32__bool_has_one"),
            "impl Set<T> 的方法被错当成 Map 的方法"
        );
    }

    #[test]
    fn unit_future_still_allocates_the_future_itself() {
        // 回归：不挂起的 async fn 调用（trampoline 形态）返回 `()` 时，
        // 曾把 Future 的分配尺寸发成 `lx_gc_alloc(0)`——0 字节块随即被写入
        // fn/env/cancelled/cancel 四个字段，踩坏堆。macOS 分配器的富余量把
        // 它盖住了，glibc 上稳定报 `sysmalloc assertion`（CI ubuntu 红灯）。
        let src = "async fn work() {\n    println(7)\n}\nasync fn runner() {\n    let v = work().await\n    println(8)\n}\nfn main() {\n    task_group {\n        let h = spawn () => {\n            runner().await\n        }\n        h.await\n    }\n}";
        let (c, d) = gen_c(src);
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            !c.contains("lx_gc_alloc(0)"),
            "unit 结果的 Future 不能请求 0 字节"
        );
        assert!(
            c.contains("lx_future *_f1 = (lx_future *)lx_gc_alloc(sizeof(lx_future));"),
            "unit 结果的 Future 仍要占 sizeof(lx_future)"
        );
    }

    #[test]
    fn gc_alloc_clamps_zero_size_to_min_class() {
        // 运行时的兜底：0 字节请求贴档后 `size - LX_GC_CLASS_MIN` 无符号下溢，
        // 转 int 成负数导致 `lx_gc_free[cls]` 越界读（ASan global-buffer-overflow）。
        let (c, d) = gen_c("fn main() { println(1) }");
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("if (size < (size_t)LX_GC_CLASS_MIN) size = (size_t)LX_GC_CLASS_MIN;"),
            "lx_gc_alloc 没有 0 字节兜底"
        );
    }

    #[test]
    fn poll_prototypes_precede_definitions() {
        // M7 修补回归：poll 之间互相引用（跨 poll 构造 future），HashMap
        // 发射顺序不保证被引用者在前——必须有前置声明，否则 cc 报
        // use of undeclared identifier
        let src = "async fn work(n: i32): i32 {\n    yield_now().await\n    n + 1\n}\nfn main() {\n    task_group {\n        let h = spawn work(1).await\n        let v = h.await\n        println(v)\n    }\n}";
        let (c, _) = gen_c(src);
        let proto = c
            .find("static int lx_work_poll(void *_envv, void *_ret, void *_w);")
            .expect("poll 前置声明缺失");
        let def = c
            .find("static int lx_work_poll(void *_envv, void *_ret, void *_w) {")
            .expect("poll 定义缺失");
        assert!(proto < def, "poll 定义先于前置声明，跨 poll 引用会编译失败");
    }

    #[test]
    fn sleep_builds_timer_future() {
        let src = "async fn tick(ms: i64): i32 {\n    sleep(ms).await\n    1\n}\nfn main() {\n    task_group {\n        let h = spawn tick(10.ms).await\n        let v = h.await\n        println(v)\n    }\n}";
        let (c, _) = gen_c(src);
        assert!(c.contains("lx_sleep_poll"), "缺少 sleep poll");
        assert!(c.contains("lx_sleep_env"), "缺少 sleep env");
        assert!(c.contains("lx_timer_register"), "缺少计时器注册");
        assert!(
            c.contains("lx_deadline_in((int64_t)("),
            "sleep 实参未走 deadline_in 构造"
        );
    }

    #[test]
    fn deadline_in_builtin_emits_call() {
        let src = "fn main() {\n    let d = deadline_in(50.ms)\n    println(d > 0)\n}";
        let (c, _) = gen_c(src);
        assert!(
            c.contains("lx_deadline_in((int64_t)"),
            "deadline_in 未发射运行时调用"
        );
        assert!(c.contains("lx_now_ms"), "缺少单调时钟");
    }

    #[test]
    fn suspending_fn_becomes_poll_state_machine() {
        // M7：含 yield_now 的 async fn 编译成 poll 状态机（switch 分派恢复点），
        // 调用点构造 poll 形态的 Future；非 suspending 的 fetch 保持 M6 形态
        let (c, d) = gen_c(
            "async fn work(n: i32): i32 { yield_now().await n + 2 }\n\
             async fn fetch(): i32 { 42 }\n\
             async fn combo(n: i32): i32 {\n    let base = fetch().await\n    yield_now().await\n    base + n\n}\n\
             fn main() {\n    task_group {\n        let h = spawn combo(40).await\n        let v = h.await\n        println(v)\n    }\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // poll 状态机：env 布局（参数 + _state + _pK）+ switch 分派
        assert!(
            c.contains("static int lx_combo_poll(void *_envv, void *_ret, void *_w)")
                && c.contains("typedef struct lx_fe_combo {")
                && c.contains("int32_t _state;")
                && c.contains("switch (e->_state) {"),
            "suspending async fn 没有编译成 poll 状态机"
        );
        // 调用点构造 poll 形态 Future（不再走 per-site trampoline）
        assert!(
            c.contains("_f->fn = &lx_combo_poll;") && c.contains("_e->_state = 0;"),
            "调用点没有构造 poll 形态 Future"
        );
        // 挂起边界：Pending 存 state=k+1 让出（含 GC scope pop，防 mstack 失衡）；
        // 序言（非挂起语句）落在 case 0，边界 k 落在 case k+1——恢复重入直接
        // 跳进对应 case，序言不重跑；GC push 在 poll 入口每次调用配对执行
        assert!(
            c.contains("e->_state = 1; lx_unwind_top = _lx_usm.prev; lx_gc_scope_pop(); return 1;")
                && c.contains("lx_unwind_frame _lx_usm;")
                && c.contains("if (lx_setjmp(_lx_usm.jb) == 0) {")
                && c.contains("switch (e->_state) {\n    case 0: {")
                && c.contains("case 1: {\n    if (!e->_p0) {"),
            "挂起边界没有按 poll 协议让出（case 0 序言 / case k+1 边界 / 入口 push）"
        );
        // yieldnow 内建 poll：首次唤醒 waker 返回 Pending
        assert!(
            c.contains("static int lx_yieldnow_poll") && c.contains("lx_waker_wake(w);"),
            "yieldnow 挂起源没有接上"
        );
        // 非 suspending async fn 保持 M6 trampoline 形态
        assert!(
            c.contains("->fn = &lx_async_tramp_"),
            "非 suspending async fn 的 M6 形态丢了"
        );
        // 任务体任务化：poll 循环包装 + waker 重提交 + 持久根登记
        assert!(
            c.contains("lx_task_resubmit(_h);")
                && c.contains("_h->suspended = 1;")
                && c.contains("lx_gc_root_add(_h->tsm_env);")
                && c.contains("lx_gc_root_remove(_h->tsm_env);"),
            "任务体没有任务化（poll 循环 / waker 重提交 / 持久根）"
        );
        // waker：挂起态搬移 = 重新入队（inject 队列可被任意 worker 窃走）
        assert!(
            c.contains("static void lx_waker_wake(void *w)")
                && c.contains("h->suspended = 0;\n        h->queued = 1;"),
            "waker 没有接上挂起态搬移"
        );
    }

    #[test]
    fn cancel_and_check_cancelled_are_emitted() {
        let (c, d) = gen_c(
            "fn f(n: i64): i64 {\n    if check_cancelled() { return 0 }\n    n\n}\nfn main() {\n    task_group {\n        let h = spawn f(1)\n        h.cancel()\n        h.await\n        println(0)\n    }\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_task_cancel(v_h);") && c.contains("lx_check_cancelled()"),
            "cancel / check_cancelled 没有接上"
        );
    }

    #[test]
    fn gc_threshold_env_is_validated() {
        assert_eq!(parse_gc_threshold(None), 1 << 18);
        assert_eq!(parse_gc_threshold(Some("1048576")), 1048576);
        assert_eq!(parse_gc_threshold(Some("  65536 ")), 65536);
        assert_eq!(parse_gc_threshold(Some("0")), 1 << 18);
        assert_eq!(parse_gc_threshold(Some("4095")), 1 << 18);
        assert_eq!(parse_gc_threshold(Some("abc")), 1 << 18);
        assert_eq!(parse_gc_threshold(Some("-1")), 1 << 18);
        assert_eq!(parse_gc_threshold(Some("200000000000000000000")), 1 << 18);
    }

    /// C11.2：字符串、`Vec` 缓冲区、`Map` 的三张表都改成 GC 对象，
    /// 并给运行时补上"按对象起点二分解析内部指针"的能力
    #[test]
    fn buffers_are_gc_managed() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut a = \"ab\" + \"cd\"\n\
                 let b = a.trim()\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(1)\n\
                 let mut m: Map<i32, str> = Map::new()\n\
                 m.insert(1, b)\n\
                 println(v.len() + m.len())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("static void *lx_gc_new(size_t n);"),
            "缺少 lx_gc_new 前向声明"
        );
        assert!(
            c.contains("lx_gc_new") && !c.contains("char *nb = (char *)malloc("),
            "字符串拼接仍在使用裸 malloc"
        );
        assert!(
            c.contains("static int lx_gc_cmp_start(")
                && c.contains("static void lx_gc_build_starts(void)")
                && c.contains("h = lx_gc_find_containing(w)"),
            "缺少对象起点二分索引"
        );
        let mark_at = c.find("lx_gc_mark_all();").unwrap_or(0);
        let build_at = c.find("lx_gc_build_starts();").unwrap_or(usize::MAX);
        assert!(
            mark_at != 0 && build_at < mark_at,
            "索引没有在 marking 之前重建：build={build_at} mark={mark_at}"
        );
        assert!(
            c.contains("#define LX_GC_THRESHOLD 262144")
                && c.contains("lx_gc_committed += size + sizeof(lx_gc_hdr)"),
            "GC 阈值未按已提交字节累计"
        );
        assert!(
            c.contains("nd = lx_gc_alloc((size_t)nc * sizeof") && c.contains("lx_gc_keep(nd)"),
            "Vec 缓冲区未纳入 GC"
        );
        // 托管分支只换块，不释放旧块（旧块成了垃圾，下一轮回收处理）；
        // realloc 只保留在非托管模式下，语义与 C11.1 一致
        assert!(
            c.contains("nd = realloc(v->data,") && !c.contains("free(v->data)"),
            "Vec 增长在托管模式下不该主动释放旧缓冲区"
        );
        assert!(
            c.matches("if (!LX_GC_ON) {").count() >= 2,
            "Map 扩容/清空在托管模式下不该 free 旧表"
        );
        assert!(
            c.contains("(int32_t *)lx_gc_new((size_t)nc * sizeof(int32_t))")
                && c.contains("(unsigned char *)lx_gc_new((size_t)nc)")
                && c.contains("char *p = lx_gc_new((size_t)n + 1);"),
            "Map 的键表/状态表与字符串缓冲未纳入 GC"
        );
        assert!(c.contains("lx_gc_free_all();"), "main 末尾没有回收残留对象");
    }

    /// C11：`?` 传播的出口也要还原根栈，否则根栈会越过已死的栈帧
    #[test]
    fn try_propagation_restores_gc_scope() {
        let (c, d) = gen_c(
            "fn maybe(): Option<i32> { Option::None }\n\
             fn f(): Option<i32> {\n\
                 let g = mk()\n\
                 let v = maybe()?\n\
                 Option::Some(v)\n\
             }\n\
             fn mk(): fn(i32): i32 { (x: i32) => x }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        let at = c.find("lx_f(void) {").expect("应有 lx_f 定义");
        let body = &c[at..];
        let pop = body.find("lx_gc_scope_pop();").expect("函数体应有根栈还原");
        let prop = body.find("return ((Option").expect("应有 ? 的提前 return");
        assert!(
            body[..prop].contains("lx_gc_scope_pop()"),
            "? 传播前应先还原根栈：{body}"
        );
        let _ = (pop, at);
    }

    /// C11.2：闭包进了 `Vec`/`Map` 也照样能被扫到（缓冲本身是 GC 对象），
    /// 不再需要像 C11.1 那样整体停用回收
    #[test]
    fn closures_in_containers_keep_gc_enabled() {
        let (c, d) = gen_c(
            "fn mk(k: i32): fn(i32): i32 {\n\
                 (x: i32) => x + k\n\
             }\n\
             fn main() {\n\
                 let mut v: Vec<fn(i32): i32> = Vec::new();\n\
                 v.push(mk(1))\n\
                 println(v.len())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("#define LX_GC_ON 1"),
            "C11.2 之后缓冲本身被扫描，Vec<闭包> 不该再停用 GC：{}",
            c.lines().find(|l| l.contains("LX_GC_ON")).unwrap_or("")
        );
        let (plain, d2) = gen_c(
            "fn mk(k: i32): fn(i32): i32 {\n\
                 (x: i32) => x + k\n\
             }\n\
             fn main() { let f = mk(1); println(f(2)) }",
        );
        assert!(d2.is_empty(), "实际：{d2:?}");
        assert!(
            plain.contains("#define LX_GC_ON 1"),
            "普通闭包程序应启用 GC"
        );
    }

    #[test]
    fn try_operator_runs_defer_before_propagating() {
        let (c, d) = gen_c(
            "fn inner(): Result<i32, str> { Result::Err(\"bad\") }\n\
             fn f(): Result<i32, str> {\n\
                 defer println(\"try-cleanup\")\n\
                 let x = inner()?\n\
                 Result::Ok(x)\n\
             }\n\
             fn main() { println(f().is_ok()) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 只看 f 的函数体，别的函数里也有 `return ((Result`
        // 注意要用定义（`lx_f(void) {`），前置声明会先匹配到
        let at = c.find("lx_f(void) {").expect("应有 lx_f 定义");
        let body = &c[at..];
        let cleanup = body.find("\"try-cleanup\"").expect("应生成 try-cleanup");
        // Result 分支的提前返回是 `_rtryN` 局部（`Ok` 载荷类型可以不兼容，
        // 错误载荷按变体 memcpy）；设计稿 §5.3 要求错误值在清理之前构造好，
        // 所以「错误值构造（memcpy）」在 defer 前、「return _rtry」在 defer 后
        let build = body.find("memcpy(&_rtry").expect("应先构造错误值");
        let prop = body.find("return _rtry").expect("应生成 ? 的提前 return");
        assert!(
            build < cleanup,
            "错误值应先于清理构造（build@{build} vs cleanup@{cleanup}）"
        );
        assert!(
            cleanup < prop,
            "? 传播前应先执行 defer（cleanup@{cleanup} vs return@{prop}）"
        );
    }

    #[test]
    fn try_operator_on_option_runs_defer() {
        let (c, d) = gen_c(
            "fn none(): Option<i32> { Option::None }\n\
             fn g(): Option<i32> {\n\
                 defer println(\"opt-cleanup\")\n\
                 let x = none()?\n\
                 Option::Some(x)\n\
             }\n\
             fn main() { println(g().is_none()) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        let at = c.find("lx_g(void) {").expect("应有 lx_g 定义");
        let body = &c[at..];
        let cleanup = body.find("\"opt-cleanup\"").expect("应生成 opt-cleanup");
        let prop = body
            .find("return ((Option")
            .expect("应生成 ? 的提前 return");
        assert!(cleanup < prop, "Option 的 ? 也应先跑 defer");
    }

    fn defer_cleanup_is_emitted_on_return_and_break() {
        let (c, d) = gen_c(
            "fn log(x: str) { println(x) }\n\
             fn f(): i32 {\n\
                 defer log(\"cleanup\")\n\
                 1\n\
             }\n\
             fn g(): i32 {\n\
                 while true {\n\
                     defer log(\"g-loop\")\n\
                     return 7\n\
                 }\n\
                 0\n\
             }\n\
             fn main() {\n\
                 defer log(\"outer\")\n\
                 println(f())\n\
                 println(g())\n\
                 while true {\n\
                     defer log(\"loop\")\n\
                     break\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        let cleanup = c.find("\"cleanup\"").expect("应生成 cleanup");
        let ret = c.find("return _ret").expect("应生成 return 临时值");
        assert!(cleanup < ret, "defer 应在 return 之前执行：{c}");
        let loop_cleanup = c.find("\"loop\"").expect("应生成 loop cleanup");
        let brk = c.rfind("break;").expect("应生成 break");
        assert!(loop_cleanup < brk, "defer 应在 break 之前执行：{c}");
        assert!(c.contains("\"outer\""), "实际：{c}");
        assert!(c.contains("\"g-loop\""), "循环内 return 也应清理：{c}");
        assert!(c.contains("= 7;"), "循环内 return 的值应进临时变量：{c}");
    }

    #[test]
    fn for_loop_over_array_uses_element_pointer() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let a = [10, 20, 30]\n\
                 for x in a {\n\
                     println(x)\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("int32_t *__a"), "数组遍历应先取首元素指针：{c}");
        assert!(c.contains("int64_t __i"), "数组遍历应按索引循环：{c}");
        assert!(c.contains("< 3;"), "上界应是数组长度：{c}");
    }

    #[test]
    fn for_tuple_binding_over_array_fans_out_fields() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 for (a, b) in [(10, 20), (30, 40)] {\n\
                     println(a + b)\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("v_a ="), "元组第一项应绑到 a：{c}");
        assert!(c.contains("v_b ="), "元组第二项应绑到 b：{c}");
        assert!(c.contains(".f0"), "拆包应取 f0：{c}");
        assert!(c.contains(".f1"), "拆包应取 f1：{c}");
    }

    #[test]
    fn for_tuple_binding_over_map_pairs_fans_out_kv() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut m: Map<i32, str> = Map::new()\n\
                 m.insert(1, \"a\")\n\
                 for (k, v) in m.pairs() {\n\
                     println(k)\n\
                     println(v)\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("v_k ="), "键应绑到 k：{c}");
        assert!(c.contains("v_v ="), "值应绑到 v：{c}");
        assert!(c.contains(".f0"), "pairs 元组应取 f0：{c}");
        assert!(c.contains(".f1"), "pairs 元组应取 f1：{c}");
    }

    #[test]
    fn cast_between_char_and_u32() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let code: u32 = 'A' as u32\n\
                 let back = code as char\n\
                 println(back)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("uint32_t v_code = ((uint32_t)'A')"),
            "char 转 u32：{c}"
        );
        // `char` 现在落 `uint32_t`，不再是 C 的 `char`
        assert!(
            c.contains("uint32_t v_back = ((uint32_t)v_code)"),
            "u32 转 char：{c}"
        );
    }

    #[test]
    fn block_value_infers_tail_type() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let x = {\n\
                     let a = 1\n\
                     let b = 2\n\
                     a + b\n\
                 }\n\
                 println(x)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("__extension__ ({"), "块值应生成语句表达式：{c}");
    }

    #[test]
    fn u32_is_unsigned_in_c() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let big: u32 = 4000000000\n\
                 println(big)\n\
                 println(big / 2)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("uint32_t v_big"), "u32 应落地成 uint32_t：{c}");
        assert!(c.contains("printf(\"%u\\n\""), "u32 应按无符号打印：{c}");
        assert!(c.contains("(v_big / 2)"), "字面量应跟随 u32 宽度：{c}");
    }

    #[test]
    fn closure_param_type_inferred_from_callee_signature() {
        let (c, d) = gen_c(
            "fn apply(f: fn(i32): i32, x: i32): i32 { f(x) }\n\
             fn main() {\n\
                 println(apply((x) => x + 1, 4))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_apply("), "应生成对 apply 的调用：{c}");
    }

    // ---- A3：mod 限定名调用的代码生成 ----

    #[test]
    fn mod_qualified_call_lifts_inner_fn() {
        let (c, d) = gen_c(
            "mod m {\n\
                 pub fn f(x: i32): i32 { x + 1 }\n\
             }\n\
             fn main() {\n\
                 println(m::f(1))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // C13.3：模块内函数按全路径 mangle（`m::f` → `lx_m__f`）
        assert!(
            c.contains("static int32_t lx_m__f(int32_t"),
            "mod 内函数应生成 lx_m__f：{c}"
        );
        assert!(c.contains("lx_m__f(1)"), "m::f(1) 应调用 lx_m__f(1)：{c}");
    }

    #[test]
    fn nested_mod_and_mixed_calls() {
        let (c, d) = gen_c(
            "mod outer {\n\
                 mod inner {\n\
                     pub fn deep(x: i32): i32 { x * 3 }\n\
                 }\n\
                 pub fn helper(x: i32): i32 { x + 10 }\n\
                 pub fn use_inner(x: i32): i32 { helper(inner::deep(x)) }\n\
             }\n\
             fn top(x: i32): i32 { x * 2 }\n\
             fn main() {\n\
                 println(outer::inner::deep(2))\n\
                 println(outer::use_inner(1))\n\
                 println(top(4))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        for sym in [
            "lx_outer__inner__deep",
            "lx_outer__helper",
            "lx_outer__use_inner",
            "lx_top",
        ] {
            assert!(c.contains(sym), "缺少 {sym}：{c}");
        }
        // 限定调用与模块内相对调用都落到全路径 mangle 名
        assert!(
            c.contains("lx_outer__inner__deep(2)"),
            "限定调用应解析到 lx_outer__inner__deep：{c}"
        );
        assert!(c.contains("lx_outer__use_inner(1)"), "{c}");
    }

    #[test]
    fn qualified_enum_variant_construct_and_match() {
        // C13.3：`@m::C::Blue` 的构造与 match 模式都要落到 mangle 后的枚举上
        let (c, d) = gen_c(
            "mod m {\n\
                 pub enum C { Red, Blue }\n\
             }\n\
             fn main() {\n\
                 let x: @m::C = @m::C::Blue\n\
                 match x {\n\
                     @m::C::Red => println(1),\n\
                     @m::C::Blue => println(2),\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("typedef struct m__C"),
            "枚举类型名应 mangle 成 m__C：{c}"
        );
        assert!(c.contains(".tag = 1"), "Blue 的 tag 应是 1：{c}");
    }

    #[test]
    fn same_name_in_two_modules_coexist() {
        let (c, d) = gen_c(
            "mod a {\n\
                 pub fn f(): i32 { 1 }\n\
                 pub struct P { x: i32 }\n\
             }\n\
             mod b {\n\
                 pub fn f(): i32 { 2 }\n\
                 pub struct P { y: i32 }\n\
             }\n\
             fn main() {\n\
                 println(@a::f() + @b::f())\n\
                 let p: @a::P = @a::P { x: 1 }\n\
                 let q: @b::P = @b::P { y: 2 }\n\
                 println(p.x + q.y)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        for sym in ["lx_a__f", "lx_b__f", "a__P", "b__P"] {
            assert!(c.contains(sym), "缺少 {sym}：{c}");
        }
    }

    #[test]
    fn mod_generic_qualified_call() {
        let (c, d) = gen_c(
            "mod bx {\n\
                 pub fn id<T>(x: T): T { x }\n\
             }\n\
             fn main() {\n\
                 println(bx::id(42))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 泛型 mod 函数限定调用应触发单态化实例（模块前缀一起进符号名）
        assert!(
            c.contains("lx_bx__id__i32(42)"),
            "bx::id(42) 应生成单态化实例调用 lx_bx__id__i32(42)：{c}"
        );
    }

    #[test]
    fn qualified_call_unknown_fn_still_errors() {
        let (_c, d) = gen_c(
            "mod m {\n\
                 pub fn f(x: i32): i32 { x }\n\
             }\n\
             fn main() {\n\
                 println(m::nope(1))\n\
             }",
        );
        // 末段不是已注册函数时，仍应报 LX0250（而非静默生成错误代码）
        assert!(
            d.iter().any(|x| x.code == "LX0250"),
            "未知限定函数应报 LX0250：{d:?}"
        );
    }

    // ---- B7：字符串方法代码生成 ----

    #[test]
    fn str_methods_emit_runtime_calls() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 println(\"  hi  \".trim())\n\
                 println(\"abc\".contains(\"b\"))\n\
                 println(\"abc\".index_of(\"c\"))\n\
                 println(\"ab\".repeat(3))\n\
                 println(\"a-b\".replace(\"-\", \"+\"))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 运行期 helper 定义存在
        assert!(c.contains("static lx_str lx_str_trim("), "{c}");
        assert!(c.contains("static bool lx_str_contains("), "{c}");
        assert!(c.contains("static int64_t lx_str_index_of("), "{c}");
        // 调用点被翻译为对应 helper
        assert!(c.contains("lx_str_trim("), "{c}");
        assert!(c.contains("lx_str_contains("), "{c}");
        assert!(c.contains("lx_str_index_of("), "{c}");
        assert!(c.contains("lx_str_repeat("), "{c}");
        assert!(c.contains("lx_str_replace("), "{c}");
    }

    // `repeat` 是原语层的内建方法（一次分配 + memcpy，O(n)）；core/str.lx 不写同名
    // impl。回归点：一旦 core 里又出现 `fn repeat`，impl 会盖住内建方法，退化成
    // n 次拼接的 O(n²) 分配风暴（examples/gc_medium.lx 曾因 20000 次 repeat 跑 30s 无输出）。
    #[test]
    fn str_repeat_uses_runtime_primitive_not_core_impl() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 println(\"ab\".repeat(3))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            !c.contains("lx_impl_str_repeat"),
            "`repeat` 不该再生成 core impl：{c}"
        );
        let call: Vec<&str> = c
            .lines()
            .filter(|l| l.contains("printf") && l.contains("ab"))
            .collect();
        assert!(
            call.iter().any(|l| l.contains("lx_str_repeat(")),
            "调用点应直接发 lx_str_repeat：{call:?}"
        );
    }

    #[test]
    fn str_method_chain_nests_calls() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 println(\" x \".trim_start().len())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 链式：len 套在 trim_start 结果之上
        assert!(
            c.contains("lx_str_len(lx_str_trim_start("),
            "链式调用应嵌套生成：{c}"
        );
    }

    // ---- S1：标量数值方法 ----

    #[test]
    fn scalar_methods_emit_statement_expressions() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let a: i32 = -7\n\
                 println(a.abs())\n\
                 println(a.min(3))\n\
                 println(a.max(3))\n\
                 println(a.clamp(-5, 5))\n\
                 println(a.pow(2))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 接收者先落临时，避免副作用表达式被求值两次
        assert!(c.contains("int32_t _v ="), "{c}");
        assert!(c.contains("int32_t _lo ="), "{c}");
        assert!(c.contains("(_a < _b) ? _a : _b"), "{c}");
        assert!(c.contains("(_a > _b) ? _a : _b"), "{c}");
        // 整数幂按快速幂展开，不依赖 libm
        assert!(c.contains("while (_e > 0)"), "{c}");
        assert!(!c.contains("pow("), "不应调用 libm 的 pow：{c}");
    }

    #[test]
    fn float_methods_emit_libm_calls() {
        // 浮点 sqrt/floor/ceil/pow/powf 必须生成 libm 调用，且 preamble 带 math.h。
        let (c, d) = gen_c(
            "fn main() {\n\
                 let x: f64 = 2.25\n\
                 println(x.sqrt())\n\
                 println(x.floor())\n\
                 println(x.ceil())\n\
                 println(x.pow(3))\n\
                 println(x.powf(1.5))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("#include <math.h>"), "缺 math.h：{c}");
        assert!(c.contains("sqrt(_v)"), "{c}");
        assert!(c.contains("floor(_v)"), "{c}");
        assert!(c.contains("ceil(_v)"), "{c}");
        // pow 的指数 u32 转 double；powf 指数保持 f64 原样（字面量 1.5 不加强转）
        assert!(c.contains("pow(_v, (double)"), "{c}");
        assert!(c.contains("pow(_v, 1.5)"), "{c}");
    }

    #[test]
    fn scalar_methods_bind_receiver_once() {
        // f() 这类有副作用的接收者只能出现一次
        let (c, d) = gen_c(
            "fn pick(): i32 { -3 }\n\
             fn main() { println(pick().abs()) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert_eq!(c.matches("lx_pick()").count(), 1, "{c}");
    }

    #[test]
    fn char_literal_escapes_control_bytes() {
        // `'\r'` 若原样写进 C，`'` 之间插入真回车会把字面量截断，整行语法崩掉
        let (c, d) = gen_c("fn main() { let a = '\\r'; println(a as u32) }");
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains(r"'\r'"), "{c}");
        assert!(!c.contains("'\r'"), "字符字面量里不应出现真回车：{c}");
    }

    #[test]
    fn if_branch_tail_expr_is_not_returned() {
        // 语句位置的 if 分支，块尾表达式求值后丢弃；曾经生成 `return <void 调用>`
        let (c, d) = gen_c(
            "fn h(): i64 {\n\
                 let mut out: Vec<i64> = Vec::new()\n\
                 if out.len() == 0 { out.push(5) } else { out.push(6) }\n\
                 return out[0]\n\
             }\n\
             fn main() { println(h()) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            !c.contains("return lx_vec_i64_push"),
            "语句位置的 if 分支不应把块尾表达式当返回值：{c}"
        );
        assert!(c.contains("lx_vec_i64_push"), "{c}");
    }

    // ---- S2：字符串解析与切分 ----

    #[test]
    fn str_parse_methods_emit_option_wrappers() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 println(\"42\".to_i32().unwrap_or(0))\n\
                 println(\"42\".to_i64().unwrap_or(0))\n\
                 println(\"4.5\".to_f64().unwrap_or(0.0))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("static bool lx_str_parse_i64("), "{c}");
        assert!(c.contains("static bool lx_str_parse_i32("), "{c}");
        assert!(c.contains("static bool lx_str_parse_f64("), "{c}");
        assert!(c.contains("lx_str_parse_i32("), "{c}");
        // Option 变体 tag：Some=0 / None=1
        assert!(c.contains("_o.tag = 0;"), "{c}");
        assert!(c.contains("_o.tag = 1;"), "{c}");
    }

    #[test]
    fn str_split_methods_emit_vec_builders() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let cs = \"流星\".chars()\n\
                 println(cs.len())\n\
                 let ls = \"a\\nb\".lines()\n\
                 println(ls.len())\n\
                 let ps = \"a,b\".split(\",\")\n\
                 println(ps.len())\n\
                 println(\"a,b\".split(\",\").len())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("static int64_t lx_utf8_decode("), "{c}");
        assert!(c.contains("lx_vec_u32_push("), "{c}");
        assert!(c.contains("lx_vec_s_push("), "{c}");
        // 临时向量取长度：先落 _t 再取地址，不能对右值取地址
        assert!(c.contains("lx_vec_s _t ="), "{c}");
    }

    // ---- 内建类型 impl（`impl str { … }`）----

    #[test]
    fn builtin_impl_str_emits_proto_and_call() {
        let (c, d) = gen_c(
            "impl str {\n\
                 fn shout(&self): str {\n\
                     return self.to_upper() + \"!\"\n\
                 }\n\
             }\n\
             fn main() {\n\
                 println(\"hi\".shout())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 原型必须用 `lx_impl_` 前缀，否则调用点在定义之前（C99 不允许隐式声明）
        assert!(
            c.contains("static lx_str lx_impl_str_shout(lx_str v_self);"),
            "{c}"
        );
        assert!(c.contains("lx_impl_str_shout("), "{c}");
    }

    #[test]
    fn builtin_impl_overrides_builtin_method() {
        let (c, d) = gen_c(
            "impl str {\n\
                 fn len(&self): i64 {\n\
                     return 7\n\
                 }\n\
             }\n\
             fn main() {\n\
                 println(\"abc\".len())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 用户 impl 优先于内建 `lx_str_len`（与 sema 的顺序一致）
        assert!(c.contains("lx_impl_str_len("), "{c}");
    }

    #[test]
    fn builtin_impl_scalar_target() {
        let (c, d) = gen_c(
            "impl i32 {\n\
                 fn doubled(&self): i32 {\n\
                     return self * 2\n\
                 }\n\
             }\n\
             fn main() {\n\
                 println(21.doubled())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_impl_i32_doubled("), "{c}");
    }

    #[test]
    fn builtin_impl_narrow_ints_emit_real_width() {
        // 窄整数的 impl 已放开：`self` 按真宽度落成 `uint8_t`，返回值也留在本类型
        let (c, d) = gen_c(
            r"impl u8 {
    fn double(&self): u8 {
        return self + self
    }
}

fn main() {
    let a: u8 = 200
    println(a.double())
}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("uint8_t v_self"), "{c}");
        assert!(c.contains("lx_impl_u8_double("), "{c}");
    }

    #[test]
    fn builtin_impl_isize_usize_accepted() {
        // `isize`/`usize` 在 `CTy` 里是独立逻辑变体（C 侧仍与 `i64` 同为 `int64_t`），
        // impl 表键各归各的，不再报 LX0251；三张表同名方法互不串台。
        for ty in ["isize", "usize"] {
            let src = format!(
                r"impl {ty} {{
    fn f(&self): {ty} {{
        return self
    }}
}}

fn main() {{}}"
            );
            let (c, d) = gen_c(&src);
            assert!(d.is_empty(), "{ty}: {d:?}");
            assert!(
                c.contains(&format!("lx_impl_{ty}_f(")),
                "{ty} 的 impl 方法符号未发出：{c}"
            );
        }
    }

    // ---- B8：Map/Set 代码生成 ----

    #[test]
    fn map_methods_emit_runtime() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut m: Map<i32, str> = Map::new()\n\
                 m.insert(1, \"one\")\n\
                 println(m.get_or(1, \"?\"))\n\
                 println(m.contains_key(2))\n\
                 println(m.remove(1))\n\
                 println(m.len())\n\
                 m.clear()\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 句柄 typedef + 运行期函数
        assert!(
            c.contains("typedef struct lx_map_i32_s {"),
            "应有 lx_map_i32_s 句柄：{c}"
        );
        for f in [
            "lx_map_i32_s_new",
            "lx_map_i32_s_insert",
            "lx_map_i32_s_get_or",
            "lx_map_i32_s_contains",
            "lx_map_i32_s_remove",
            "lx_map_i32_s_clear",
            "lx_hash_i32",
            "lx_eq_i32",
        ] {
            assert!(c.contains(f), "缺少运行期函数 {f}：{c}");
        }
        assert!(c.contains("lx_map_i32_s_insert("), "insert 调用：{c}");
        assert!(c.contains("lx_map_i32_s_get_or("), "get_or 调用：{c}");
    }

    #[test]
    fn set_reuses_map_runtime_with_bool_value() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut s: Set<i32> = Set::new()\n\
                 println(s.insert(7))\n\
                 println(s.contains(7))\n\
                 println(s.len())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // Set<i32> == Map<i32, bool>，复用 lx_map_i32_b 句柄
        assert!(
            c.contains("typedef struct lx_map_i32_b {"),
            "Set 应复用 bool 值的 map 句柄：{c}"
        );
        // insert(k) 单参 → 传入恒 true
        assert!(
            c.contains("lx_map_i32_b_insert(") && c.contains(", true)"),
            "Set.insert 应以 true 作占位值：{c}"
        );
    }

    #[test]
    fn str_key_map_uses_fnv_hash() {
        let (c, _d) = gen_c(
            "fn main() {\n\
                 let mut m: Map<str, i32> = Map::new()\n\
                 m.insert(\"k\", 1)\n\
                 println(m.get_or(\"k\", 0))\n\
             }",
        );
        // 字符串键走 FNV helper + lx_str_eq
        assert!(c.contains("static uint64_t lx_hash_s(lx_str s)"), "{c}");
        assert!(c.contains("lx_eq_s"), "{c}");
        assert!(c.contains("lx_map_s_i32"), "应有 lx_map_s_i32 句柄：{c}");
    }

    #[test]
    fn vec_filter_expands_push_loop() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(1)\n\
                 let e = v.filter((x) => x > 2)\n\
                 println(e.len())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("_push(&_out"),
            "filter 应生成 push 到新 vec：{c}"
        );
        assert!(
            c.contains(".fn)(") && c.contains(".env"),
            "filter 应调用闭包：{c}"
        );
    }

    #[test]
    fn vec_fold_threads_accumulator() {
        let (c, d) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(3)\n\
                 let s = v.fold(0, (acc, x) => acc + x)\n\
                 println(s)\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 累加器以 _acc 承载，闭包以双参函数指针调用
        assert!(c.contains("_acc"), "应有累加器 _acc：{c}");
        assert!(
            c.contains(".fn)(") && c.contains(".env"),
            "fold 应调用闭包：{c}"
        );
        assert!(
            c.contains("_acc0 = 0") || c.contains("_acc"),
            "应有 acc 初始化：{c}"
        );
    }

    #[test]
    fn vec_any_all_short_circuit() {
        let (c, _d) = gen_c(
            "fn main() {\n\
                 let mut v: Vec<i32> = Vec::new()\n\
                 v.push(3)\n\
                 println(v.any((x) => x > 2))\n\
                 println(v.all((x) => x >= 0))\n\
             }",
        );
        assert!(c.contains("_r = true; break"), "any 应短路 true：{c}");
        assert!(c.contains("_r = false; break"), "all 应短路 false：{c}");
    }

    // ---- 析构代码生成（规范 §3、§4、§7.2）--------------------------------

    const DROP_SRC: &str = "struct L { n: i32 }\n\
        impl L {\n\
            fn drop() { println(self.n) }\n\
        }\n\
        struct S { first: L, second: L }\n\
        impl S {\n\
            fn drop() { println(0) }\n\
        }\n";

    fn after(c: &str, needle: &str) -> usize {
        c.find(needle).unwrap_or_else(|| panic!("找不到 {needle}"))
    }

    #[test]
    fn glue_releases_fields_in_reverse_declaration_order() {
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn main() {{ let s = S {{ first: L {{ n: 1 }}, second: L {{ n: 2 }} }} }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("static void lx_drop_S(S *p, lx_cleanup_report *r)"));
        // §4.4：用户析构先跑，再按声明逆序释放字段（second 在 first 之前）
        let user = after(&c, "S_drop(p);");
        let second = after(&c, "lx_drop_L(&p->second, r);");
        let first = after(&c, "lx_drop_L(&p->first, r);");
        assert!(
            user < second && second < first,
            "顺序不对：{user} {second} {first}"
        );
    }

    #[test]
    fn scope_exit_drops_locals_in_reverse_and_after_defers() {
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn main() {{\n\
                 let a = L {{ n: 1 }}\n\
                 defer println(9)\n\
                 let b = L {{ n: 2 }}\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        // §4.7：同一作用域先跑 defer，再逆序释放（b 先于 a）
        let defer_at = after(&c, "printf(\"%d\\n\", 9);");
        let b_at = after(&c, "lx_drop_L(&v_b, &_lx_rep);");
        let a_at = after(&c, "lx_drop_L(&v_a, &_lx_rep);");
        assert!(
            defer_at < b_at && b_at < a_at,
            "顺序不对：{defer_at} {b_at} {a_at}"
        );
    }

    #[test]
    fn try_propagation_drops_initialized_locals_in_reverse() {
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn g(): Result<i32, str> {{ Result::Err(\"x\") }}\n\
             fn f(): Result<i32, str> {{\n\
                 let a = L {{ n: 1 }}\n\
                 let b = L {{ n: 2 }}\n\
                 let v = g()?\n\
                 Result::Ok(v)\n\
             }}\n\
             fn main() {{ println(1) }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        // §4.2：`?` 同样是出口，必须先释放已初始化的局部量（b 先于 a），再交出 Err
        let line = c
            .lines()
            .find(|l| l.contains("_try") && l.contains("return"))
            .expect("应生成 `?` 的提前返回分支");
        let b_at = line
            .find("lx_drop_L(&v_b")
            .expect("`?` 分支缺少 v_b 的释放");
        let a_at = line
            .find("lx_drop_L(&v_a")
            .expect("`?` 分支缺少 v_a 的释放");
        assert!(b_at < a_at, "`?` 分支应逆序释放：{line}");
    }

    #[test]
    fn statement_temporary_is_dropped_at_statement_end() {
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn mk(): L {{ L {{ n: 7 }} }}\n\
             fn main() {{\n\
                 mk()\n\
                 println(1)\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        // §4.3：语句产生的临时拥有值在该语句结束时释放，早于后续语句
        let tmp_at = after(&c, "lx_drop_L(&_tmp");
        let print_at = after(&c, "printf(\"%d\\n\", 1);");
        assert!(tmp_at < print_at, "临时值应在语句结束处释放：{c}");
    }

    #[test]
    fn break_only_drops_scopes_inside_the_loop_body() {
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn main() {{\n\
                 let a = L {{ n: 1 }}\n\
                 let mut i = 0\n\
                 while i < 2 {{\n\
                     let b = L {{ n: 2 }}\n\
                     break\n\
                 }}\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        // §4.2：break 只是循环体出口，外层局部量 a 仍归函数出口释放，只能出现一次
        assert_eq!(
            c.matches("lx_drop_L(&v_a, &_lx_rep);").count(),
            1,
            "外层局部量不应在 break 上被释放：{c}"
        );
        assert!(c.contains("lx_drop_L(&v_b, &_lx_rep);"), "{c}");
    }

    #[test]
    fn place_expression_statement_is_not_dropped_as_temporary() {
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn main() {{\n\
                 let a = L {{ n: 1 }}\n\
                 a.n\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        // `a.n` 是 place（i32），语句本身不产生需要释放的临时值
        assert!(!c.contains("_tmp"), "place 语句不应合成临时值：{c}");
    }

    #[test]
    fn moved_local_is_dropped_only_once() {
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn take(x: L): i32 {{ 0 }}\n\
             fn main() {{\n\
                 let m = L {{ n: 5 }}\n\
                 take(m)\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        // 移出后 main 里不应再释放 v_m（形参 x 在 take 内部释放）
        assert!(
            !c.contains("lx_drop_L(&v_m, &_lx_rep);"),
            "m 已移出，不应重复释放：{c}"
        );
        assert!(
            c.contains("lx_drop_L(&v_x, &_lx_rep);"),
            "形参应按 §4.2 释放"
        );
    }

    #[test]
    fn field_moved_out_in_drop_body_is_skipped_by_glue() {
        let (c, d) = gen_c(
            "struct L { n: i32 }\n\
             impl L { fn drop() { println(self.n) } }\n\
             struct P { spare: L, active: L }\n\
             impl P {\n\
                 fn drop() {\n\
                     let c = self.active\n\
                     println(1)\n\
                 }\n\
             }\n\
             fn main() { let p = P { spare: L { n: 1 }, active: L { n: 2 } } }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // §7.2：drop 体内已移出的字段不再由 glue 释放
        assert!(c.contains("lx_drop_L(&p->spare, r);"), "{c}");
        assert!(
            !c.contains("lx_drop_L(&p->active, r);"),
            "active 已在 drop 体移出，glue 不应再释放：{c}"
        );
    }

    #[test]
    fn params_are_released_after_body_locals() {
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn work(p: L): i32 {{\n\
                 let q = L {{ n: 1 }}\n\
                 0\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        let q_at = after(&c, "lx_drop_L(&v_q, &_lx_rep);");
        let p_at = after(&c, "lx_drop_L(&v_p, &_lx_rep);");
        assert!(q_at < p_at, "形参应最后释放：{q_at} {p_at}");
    }

    // ---- 析构期间的 GC 根：出口清理不等于根已归还 -------------------------

    /// 带托管字段（`str`）的可析构类型：只有这种类型才需要析构期间重新登记根
    const DROP_GC_SRC: &str = "struct G { tag: str }\n\
        impl G {\n\
            fn drop() { println(self.tag) }\n\
        }\n";

    /// 在被析构目标附近找一次 `lx_gc_scope_push() … lx_gc_pop … lx_gc_scope_pop()`
    /// 包围，并断言中间登记的就是这个槽位
    fn assert_drop_rooted(c: &str, slot: &str) {
        let drop_at = after(c, &format!("lx_drop_G(&{slot}, &_lx_rep);"));
        let head = &c[..drop_at];
        let push_at = head
            .rfind(&format!(
                "lx_gc_push(&{slot}, sizeof({slot}) / sizeof(void *));"
            ))
            .unwrap_or_else(|| panic!("{slot} 析构前没有重新登记成根：{c}"));
        let scope_at = head[..push_at]
            .rfind("lx_gc_scope_push();")
            .expect("重新登记应发生在临时根作用域内");
        assert!(scope_at < push_at, "登记必须晚于开作用域：{c}");
        let tail = &c[drop_at..];
        let pop_rel = tail.find("lx_gc_scope_pop();").expect("析构后应还原根栈");
        assert!(pop_rel < 200, "临时根作用域应紧跟在析构之后收掉：{tail}");
    }

    #[test]
    fn destructor_re_registers_target_as_gc_root() {
        let (c, d) = gen_c(&format!(
            "{DROP_GC_SRC}fn main() {{\n\
                 let a = G {{ tag: \"x\" }}\n\
                 println(1)\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        assert_drop_rooted(&c, "v_a");
    }

    #[test]
    fn try_exit_drop_re_registers_target_as_gc_root() {
        let (c, d) = gen_c(&format!(
            "{DROP_GC_SRC}fn maybe(): Option<i32> {{ Option::None }}\n\
             fn f(): Option<i32> {{\n\
                 let a = G {{ tag: \"x\" }}\n\
                 let v = maybe()?\n\
                 Option::Some(v)\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        let at = after(&c, "static Option__i32 lx_f(void) {");
        assert_drop_rooted(&c[at..], "v_a");
    }

    #[test]
    fn early_return_drop_re_registers_target_as_gc_root() {
        let (c, d) = gen_c(&format!(
            "{DROP_GC_SRC}fn f(): i32 {{\n\
                 let a = G {{ tag: \"x\" }}\n\
                 return 0\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        let at = after(&c, "static int32_t lx_f(void) {");
        assert_drop_rooted(&c[at..], "v_a");
    }

    #[test]
    fn statement_temporary_drop_re_registers_as_gc_root() {
        let (c, d) = gen_c(&format!(
            "{DROP_GC_SRC}fn main() {{\n\
                 G {{ tag: \"x\" }}\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        let at = after(&c, "lx_drop_G(&_tmp");
        let head = &c[..at];
        assert!(
            head.rfind("lx_gc_push(&_tmp").is_some(),
            "临时值析构前应重新登记成根：{c}"
        );
    }

    #[test]
    fn cleanup_report_is_fixed_size_and_counts_overflow() {
        let (c, _d) = gen_c(DROP_SRC);
        assert!(c.contains("#define LX_CLEANUP_SLOTS 8"));
        assert!(c.contains("uint32_t overflow;"));
        assert!(c.contains("} else { r->overflow += 1; }"));
        assert!(c.contains("static uint32_t lx_cleanup_total"));
    }

    // ---- §4.5 容器元素析构 与 泛型实例 glue ------------------------------

    const CONT_SRC: &str = "struct L { n: i32 }\n\
        impl L {\n\
            fn drop() { println(self.n) }\n\
        }\n";

    #[test]
    fn vec_elements_are_dropped_in_reverse_insertion_order() {
        let (c, d) = gen_c(&format!(
            "{CONT_SRC}struct Bag {{ items: Vec<L> }}\n\
             fn main() {{\n\
                 let mut v: Vec<L> = Vec::new()\n\
                 v.push(L {{ n: 1 }})\n\
                 let b = Bag {{ items: v }}\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("static void lx_drop_vec_TL(lx_vec_TL v, lx_cleanup_report *r)"),
            "{c}"
        );
        assert!(
            c.contains("for (int64_t _i = v.len - 1; _i >= 0; _i -= 1) {"),
            "元素应按逆插入序释放：{c}"
        );
        // 结构体字段上的容器同样走容器 helper
        assert!(c.contains("lx_drop_vec_TL(p->items, r);"), "{c}");
    }

    #[test]
    fn map_runtime_records_insertion_order() {
        let (c, d) = gen_c(&format!(
            "{CONT_SRC}fn main() {{\n\
                 let mut m: Map<i32, L> = Map::new()\n\
                 m.insert(1, L {{ n: 1 }})\n\
                 m.insert(2, L {{ n: 2 }})\n\
                 m.remove(1)\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("int32_t *keys; L *vals; unsigned char *st; int32_t *ord;"),
            "表结构应带插入序账本：{c}"
        );
        assert!(c.contains("lx_map_i32_TL_ord_push(m, k);"), "{c}");
        assert!(c.contains("lx_map_i32_TL_ord_remove(m, k);"), "{c}");
        // 析构按账本逆序，并跳过已被 remove 的键
        assert!(
            c.contains("static void lx_drop_lx_map_i32_TL(lx_map_i32_TL m, lx_cleanup_report *r)"),
            "{c}"
        );
        assert!(
            c.contains("for (int64_t _i = m.ordlen - 1; _i >= 0; _i -= 1) {"),
            "{c}"
        );
        assert!(c.contains("if (!_f) { continue; }"), "{c}");
    }

    #[test]
    fn generic_instance_glue_is_generated() {
        let (c, d) = gen_c(&format!(
            "{CONT_SRC}struct Holder<T> {{ item: T, tag: i32 }}\n\
             fn main() {{\n\
                 let h: Holder<L> = Holder {{ item: L {{ n: 9 }}, tag: 0 }}\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("static void lx_drop_Holder__TL(Holder__TL *p, lx_cleanup_report *r)"),
            "泛型实例也要有 glue：{c}"
        );
        assert!(c.contains("lx_drop_L(&p->item, r);"), "{c}");
        // 局部量按字段内联释放（无用户 drop 的类型不必多绕一层 glue）
        assert!(c.contains("lx_drop_L(&v_h.item, &_lx_rep);"), "{c}");
    }

    #[test]
    fn try_inside_loop_uses_function_return_type() {
        // 循环体的 `ret` 会被置成 Unit（块不产出值），但 `?` 的出口是所在函数，
        // 必须按 `fn_ret` 判断能否用 `?`（§4.2）
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn g(): Result<i32, str> {{ Result::Err(\"x\") }}\n\
             fn f(): Result<i32, str> {{\n\
                 let a = L {{ n: 1 }}\n\
                 let mut i = 0\n\
                 while i < 1 {{\n\
                     let b = L {{ n: 2 }}\n\
                     let v = g()?\n\
                     i += 1\n\
                 }}\n\
                 Result::Ok(0)\n\
             }}\n\
             fn main() {{ println(1) }}"
        ));
        assert!(
            !d.iter().any(|x| x.code == "LX0250"),
            "循环内的 `?` 不应报错：{d:?}"
        );
        // 循环体内 `?` 的提前返回要释放到函数级局部量 a，而循环体局部量 b 随后仍
        // 由正常出口释放
        let line = c
            .lines()
            .find(|l| l.contains("_try") && l.contains("return"))
            .expect("应生成 `?` 的提前返回分支");
        assert!(line.contains("lx_drop_L(&v_b"), "`?` 分支应释放 b：{line}");
        assert!(line.contains("lx_drop_L(&v_a"), "`?` 分支应释放 a：{line}");
    }

    #[test]
    fn enum_payload_glue_dispatches_on_tag() {
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}enum Holder {{ Empty, One(L), Pair(L, L) }}\n\
             fn main() {{\n\
                 let h = Holder::Pair(L {{ n: 1 }}, L {{ n: 2 }})\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("static void lx_drop_Holder"),
            "枚举也要有 glue：{c}"
        );
        let glue = &c[after(&c, "static void lx_drop_Holder")..];
        assert!(glue.contains("switch (p->tag)"), "应按 tag 分派：{glue}");
        // 载荷按逆声明序释放
        let second = after(glue, "lx_drop_L(&p->u.Pair.f1, r);");
        let first = after(glue, "lx_drop_L(&p->u.Pair.f0, r);");
        assert!(second < first, "载荷应逆序释放：{glue}");
        // 无载荷变体不产生分支
        assert!(!glue.contains("u.Empty"), "Empty 变体不应释放载荷：{glue}");
        assert!(c.contains("lx_drop_Holder(&v_h, &_lx_rep);"), "{c}");
    }

    #[test]
    fn enum_field_in_struct_is_released_via_glue() {
        // 结构体字段里放枚举时，字段释放必须走枚举 glue（不能逐字段展开 inactive 载荷）
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}struct Wrap {{ o: Option<L>, n: i32 }}\n\
             fn main() {{\n\
                 let w = Wrap {{ o: Option::Some(L {{ n: 1 }}), n: 0 }}\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_drop_Option__TL(&p->o, r);"),
            "字段应调用枚举 glue：{c}"
        );
        let glue = &c[after(&c, "static void lx_drop_Option__TL")..];
        assert!(glue.contains("lx_drop_L(&p->u.Some.f0, r);"), "{glue}");
    }

    #[test]
    fn match_on_owned_temporary_drops_payload_in_arm() {
        // §7.2：被匹配值是临时值时，载荷搬进绑定变量后必须有人释放，不能像以前那样
        // 整个 match 结束就丢掉
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn mk(): Option<L> {{ Option::Some(L {{ n: 1 }}) }}\n\
             fn main() {{\n\
                 match mk() {{\n\
                     Option::Some(v) => println(1),\n\
                     Option::None => println(0),\n\
                 }}\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        let arm = &c[after(&c, "case 0: {")..];
        let drop_at = after(arm, "lx_drop_L(&v_v, &_lx_rep);");
        let break_at = after(arm, "break;");
        assert!(drop_at < break_at, "绑定应在分支末尾释放：{arm}");
        // 载荷已搬走：`m_scrut` 这边只带掩码的空释放（仍要走 glue 跑用户析构）
        assert!(
            c.contains("lx_drop_Option__TL_skip(&m_scrut, &_lx_rep, 1ull);"),
            "{c}"
        );
        // Some 分支里 `L` 只释放一次（绑定变量那次），被匹配值不重复
        assert_eq!(
            arm.matches("lx_drop_L(").count(),
            1,
            "载荷应只释放一次：{arm}"
        );
    }

    #[test]
    fn match_binding_takes_over_payload_of_place_scrutinee() {
        // 被匹配值是局部量时，绑定搬走的载荷在那个局部量的析构里用掩码跳过
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn main() {{\n\
                 let o: Option<L> = Option::Some(L {{ n: 1 }})\n\
                 match o {{\n\
                     Option::Some(v) => println(1),\n\
                     Option::None => println(0),\n\
                 }}\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_drop_L(&v_v, &_lx_rep);"), "{c}");
        // 作用域退出：mask 第 0 位（Some 的载荷）已移出
        assert!(
            c.contains("lx_drop_Option__TL_skip(&v_o, &_lx_rep, 1ull);"),
            "{c}"
        );
        assert!(!c.contains("lx_drop_Option__TL(&v_o"), "{c}");
    }

    #[test]
    fn match_struct_binding_skips_fields_via_skip_mask() {
        // 有用户 drop 的类型字段写在 glue 里，同样用掩码让位（§7.2）
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn main() {{\n\
                 let s = S {{ first: L {{ n: 1 }}, second: L {{ n: 2 }} }}\n\
                 match s {{ S {{ first, second }} => println(1) }}\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        let arm = &c[after(&c, "if (1) {")..];
        let second = after(arm, "lx_drop_L(&v_second, &_lx_rep);");
        let first = after(arm, "lx_drop_L(&v_first, &_lx_rep);");
        assert!(second < first, "分支内应逆声明序释放：{arm}");
        // 两个字段都搬走了：作用域退出的 glue 跳过全部字段，但用户 drop 仍要跑
        assert!(c.contains("lx_drop_S_skip(&v_s, &_lx_rep, 3ull);"), "{c}");
        let glue = &c[after(&c, "static void lx_drop_S_skip")..];
        assert!(
            glue.contains("if (!(_skip & (1ull << 1))) {"),
            "glue 应按掩码跳过字段：{glue}"
        );
    }

    #[test]
    fn match_with_guard_keeps_copy_bindings() {
        // 有守卫时守卫可能失败，绑定只是拷贝，登记析构会与后续分支/作用域退出重复
        let (c, d) = gen_c(&format!(
            "{DROP_SRC}fn main() {{\n\
                 let s = S {{ first: L {{ n: 1 }}, second: L {{ n: 2 }} }}\n\
                 match s {{\n\
                     S {{ first, second }} if first.n > 0 => println(1),\n\
                     S {{ first, second }} => println(2),\n\
                 }}\n\
             }}"
        ));
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            !c.contains("lx_drop_L(&v_first, &_lx_rep);"),
            "带守卫的分支不该登记绑定析构：{c}"
        );
        // 载荷仍由被匹配值在作用域退出时释放，且没有掩码
        assert!(c.contains("lx_drop_S(&v_s, &_lx_rep);"), "{c}");
    }

    #[test]
    fn unit_payload_result_uses_placeholder_field() {
        // §6.1 的 `close` 返回 `Result<(), CloseError>`：C 里没有 `void` 字段/变量
        let (c, d) = gen_c(
            "fn f(): Result<(), str> { Result::Ok(()) }\n\
             fn main() {\n\
                 match f() {\n\
                     Result::Ok(_) => println(1),\n\
                     Result::Err(e) => println(e),\n\
                 }\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(!c.contains("void f0;"), "不该生成 void 字段：{c}");
        assert!(c.contains("unsigned char f0;"), "应落成 1 字节占位：{c}");
        // 构造时占位字段写 0，而不是 `(void)0`
        assert!(c.contains(".u.Ok = { .f0 = 0 }"), "{c}");
    }

    #[test]
    fn unit_question_does_not_yield_void_expression() {
        let (c, d) = gen_c(
            "fn f(): Result<(), str> { Result::Ok(()) }\n\
             fn g(): Result<(), str> {\n\
                 f()?\n\
                 Result::Ok(())\n\
             }\n\
             fn main() { match g() { Result::Ok(_) => println(1), Result::Err(e) => println(e) } }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // `?` 的成功值取占位 0，不生成 `void` 表达式
        assert!(!c.contains("void v_"), "{c}");
        assert!(c.contains("} 0; }"), "`?` 的成功值应为 0：{c}");
    }

    #[test]
    fn unit_local_declares_placeholder_type() {
        let (c, d) = gen_c("fn main() { let u = () println(\"ok\") }");
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(!c.contains("void v_u"), "{c}");
        assert!(c.contains("unsigned char v_u = 0;"), "{c}");
    }

    #[test]
    fn panic_builtin_raises_instead_of_exiting() {
        // §5：panic 走传播路径（清理期可被保护边界接管），不再直接 exit
        let (c, d) = gen_c("fn main() { panic(\"boom\") }");
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_panic_raise("), "{c}");
        assert!(
            !c.contains("exit(1), (void)0)"),
            "不该在 panic 处直接退出：{c}"
        );
    }

    #[test]
    fn every_release_is_guarded() {
        // §5.1：同层每个释放各有一层保护边界，前面的失败不牵连后面的
        let (c, d) = gen_c(
            "struct L { n: i32 }\n\
             impl L { fn drop() { println(1) } }\n\
             struct P { a: L, b: L }\n\
             fn main() { let p = P { a: L { n: 1 }, b: L { n: 2 } } println(\"body\") }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 字段被 emit_drop_of 展开成两行，必须逐行 guard（而不是整块一个）
        assert!(
            guard_site(&c, "_lx_rep", "lx_drop_L(&v_p.a, &_lx_rep);").is_some(),
            "{c}"
        );
        assert!(
            guard_site(&c, "_lx_rep", "lx_drop_L(&v_p.b, &_lx_rep);").is_some(),
            "{c}"
        );
        // 清理计划末尾把延迟的 Panic 继续向上抛
        assert!(c.contains("LX_RETHROW_IF_PANICKING();"), "{c}");
    }

    #[test]
    fn drop_glue_guards_user_drop_and_fields() {
        // §8.3：glue 内用户析构与字段释放都各自被保护
        let (c, d) = gen_c(
            "struct L { n: i32 }\n\
             impl L { fn drop() { println(1) } }\n\
             struct P { a: L }\n\
             fn main() { let p = P { a: L { n: 1 } } }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(guard_site(&c, "(*r)", "L_drop(p);").is_some(), "{c}");
        assert!(
            guard_site(&c, "(*r)", "lx_drop_L(&p->a, r);").is_some(),
            "{c}"
        );
        assert!(c.contains("static void lx_drop_P_skip"), "{c}");
    }

    #[test]
    fn by_value_receiver_moves_the_value_out() {
        // §7.2：`o.into_inner()` 把 `o` 整体搬进方法，调用点不能再释放它，
        // 否则方法出口与调用点各释放一次
        let (c, d) = gen_c(
            "struct Inner { v: i32 }\n\
             impl Inner { fn drop() { println(self.v) } }\n\
             struct Outer { inner: Inner, id: i32 }\n\
             impl Outer { fn into_inner(self): Inner { self.inner } }\n\
             fn main() { let o = Outer { inner: Inner { v: 1 }, id: 2 } let i = o.into_inner() println(i.v) }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("Outer_into_inner(v_o)"), "{c}");
        assert!(!c.contains("lx_drop_Outer(&v_o"), "{c}");
    }

    #[test]
    fn drop_glue_skips_only_moved_field_of_chain() {
        // §7.2：moved-out 集合是路径。`self.cfg.backend` 只让位 backend，
        // 同级的 cache 必须照常释放——按首段跳过会把 cache 一起漏掉。
        let (c, d) = gen_c(
            "struct B { n: i32 }\n\
             impl B { fn drop() { println(1) } }\n\
             struct C { n: i32 }\n\
             impl C { fn drop() { println(2) } }\n\
             struct Cfg { backend: B, cache: C }\n\
             struct S { cfg: Cfg }\n\
             impl S { fn drop() { let b = self.cfg.backend println(b.n) } }\n\
             fn main() { let s = S { cfg: Cfg { backend: B { n: 1 }, cache: C { n: 2 } } } }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 用户析构照跑，随后逐字段展开：cache 保留，backend 让位
        assert!(c.contains("S_drop(p);"), "{c}");
        assert!(c.contains("lx_drop_C(&p->cfg.cache, r);"), "{c}");
        assert!(!c.contains("lx_drop_B(&p->cfg.backend, r);"), "{c}");
    }

    #[test]
    fn cleanup_site_table_is_emitted_with_type_and_path() {
        // §9.3：站点表落在 C 前缀里；记录只存编号，表还原 类型/字段路径
        let (c, d) = gen_c(
            "struct L { n: i32 }\n\
             impl L { fn drop() { println(1) } }\n\
             fn main() { let p = L { n: 1 } }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("static const lx_site lx_sites[] = {"), "{c}");
        // 0 号固定是「未知站点」，其余按发射顺序登记
        assert!(
            c.contains("{ \"<?>\", 0, \"-\", \"\", \"unknown\" }"),
            "{c}"
        );
        // 局部量 `p` 的释放站点带类型与字段路径
        assert!(c.contains("\"L\", \"\", \"release\""), "{c}");
    }

    #[test]
    fn cleanup_site_table_resolves_locations() {
        // §9.3：站点表由调用方注入的定位器还原 文件:行
        let mut diags = Vec::new();
        let toks = lex(
            "struct L { n: i32 }\n\
             impl L { fn drop() { println(1) } }\n\
             fn main() { let p = L { n: 1 } }",
            &mut diags,
        );
        let prog = parse_program(&toks, &mut diags);
        let (c, d) = generate_located(&prog, &|_| ("src/app.lx".to_string(), 42));
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("{ \"src/app.lx\", 42, \"L\", \"\", \"release\" }"),
            "{c}"
        );
    }

    #[test]
    fn cleanup_read_api_builtins() {
        // §9.3：读取接口读当前函数的 `_lx_rep`
        let (c, d) = gen_c(
            "fn main() {\n\
                 println(cleanup_total())\n\
                 println(cleanup_failures())\n\
                 println(cleanup_overflow())\n\
                 println(cleanup_detail(0))\n\
                 println(cleanup_panic())\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("lx_cleanup_total(&_lx_rep)"), "{c}");
        assert!(c.contains("lx_cleanup_failures(&_lx_rep)"), "{c}");
        assert!(c.contains("lx_cleanup_overflow(&_lx_rep)"), "{c}");
        assert!(c.contains("lx_cleanup_detail(&_lx_rep, "), "{c}");
        assert!(c.contains("lx_cleanup_panic_msg(&_lx_rep)"), "{c}");
    }

    #[test]
    fn cleanup_spill_builtin_is_unit_statement() {
        // §9.4：spill 是写入侧——并入堆收集并清空当前报告；以语句形式调用
        // 不能产生 unused-value 告警，所以发射裸调用而不是带转换的表达式
        let (c, d) = gen_c(
            "fn main() {\n\
                 cleanup_spill()\n\
                 println(cleanup_spilled())\n\
                 println(cleanup_spilled_detail(0))\n\
             }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("    lx_cleanup_spill(&_lx_rep);\n"), "{c}");
        assert!(c.contains("lx_cleanup_spilled_total()"), "{c}");
        assert!(c.contains("lx_cleanup_spilled_detail("), "{c}");
    }

    #[test]
    fn cleanup_exit_hook_wired_into_main() {
        // §9.4/§9.5：main 的报告在全部清理完成后并入堆收集；外层 C main 在
        // lx_main 返回后挂退出钩子渲染堆收集，再释放收集自身的缓冲
        let (c, d) = gen_c("fn main() { }");
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("    lx_cleanup_spill(&_lx_rep);\n"), "{c}");
        assert!(
            c.contains(
                "int main(int argc, char **argv) {\n    lx_args_capture(argc, argv);\n    lx_main();\n    lx_cleanup_exit_hook();\n    lx_cleanup_spill_free();\n"
            ),
            "{c}"
        );
    }

    #[test]
    fn defer_close_records_failure_with_int_payload() {
        // §6.5：`defer x.close()` 脱糖成「失败写进清理报告」，
        // 而不是把返回值直接丢掉
        let (c, d) = gen_c(
            "struct Conn { fd: i32 }\n\
             impl Conn { fn close(): Result<(), i32> {\n\
                 if self.fd < 0 { return Result::Err(-7) }\n\
                 Result::Ok(())\n\
             } }\n\
             fn main() { let mut c = Conn { fd: 1 } defer c.close() }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // §9 阶段 1：`c` 是清理路径触达的聚合量，落在帧值槽里（arena 上的
        // 静态存储期），展开后调用拿到的是值槽地址，不是自动存储期局部量
        assert!(c.contains("Conn_close(&") && c.contains("->v_c)"), "{c}");
        // Err 变体序号 + 整数载荷直接当 code；close 记录带自己的站点（§9.3）
        assert!(c.contains("if (_lx_cl.tag == 1)"), "{c}");
        assert!(c.contains("LX_CK_CLOSE, (int32_t)(_lx_cl.u.Err.f0)"), "{c}");
        // 整段仍在保护边界内：close 自身 panic 时照样被捕获
        assert!(
            guard_site(&c, "_lx_rep", "lx_cleanup_push(&_lx_rep").is_some(),
            "{c}"
        );
        // 没有任何释放退回「未知站点」0
        assert!(!c.contains("LX_GUARD(_lx_rep, 0,"), "{c}");
    }

    #[test]
    fn defer_close_takes_code_field_from_struct_payload() {
        // §9.2 的 `code: i32`：`CloseError { code, retryable }` 取 `code`
        let (c, d) = gen_c(
            "struct CloseError { code: i32, retryable: bool }\n\
             struct Conn { fd: i32 }\n\
             impl Conn { fn close(): Result<(), CloseError> {\n\
                 Result::Err(CloseError { code: -2, retryable: true })\n\
             } }\n\
             fn main() { let mut c = Conn { fd: 1 } defer c.close() }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("LX_CK_CLOSE, (int32_t)(_lx_cl.u.Err.f0.code)"),
            "{c}"
        );
    }

    #[test]
    fn defer_non_close_keeps_plain_call() {
        // 只有 `close()` 脱糖；其它 `defer` 调用保持原样
        let (c, d) = gen_c(
            "fn note() { println(1) }\n\
             fn main() { defer note() }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(guard_site(&c, "_lx_rep", "lx_note();").is_some(), "{c}");
        // 非 close 的 defer 不写清理报告（运行时前缀里本来就有 LX_CK_* 常量）
        assert!(!c.contains("lx_cleanup_push(&_lx_rep"), "{c}");
    }

    #[test]
    fn drop_body_local_survives_panic() {
        // §7.3：drop 体内 move 出的局部量在 Panic 展开时仍要释放
        let (c, d) = gen_c(
            "struct D { n: i32 }\n\
             impl D { fn drop() { println(1) } }\n\
             struct S { d: D }\n\
             impl S { fn drop() { let x = self.d panic(\"boom\") } }\n\
             fn main() { }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        // 局部量 hoist 到函数顶部，配一个「已初始化」标志
        assert!(c.contains("D v_x;"), "{c}");
        assert!(c.contains("unsigned char _lx_h0 = 0;"), "{c}");
        assert!(c.contains("_lx_h0 = 1;"), "{c}");
        // 每条语句各自一层保护边界，Panic 后跳到统一出口
        assert!(
            c.contains("if (lx_panicking) goto _lx_drop_cleanup;"),
            "{c}"
        );
        assert!(c.contains("_lx_drop_cleanup: ;"), "{c}");
        // 出口按标志释放，再重抛
        assert!(c.contains("if (_lx_h0) {"), "{c}");
        assert!(c.contains("lx_drop_D(&v_x, &_lx_rep)"), "{c}");
    }

    #[test]
    fn drop_body_without_release_keeps_plain_block() {
        // 没有需要释放的局部量时不引入额外结构
        let (c, d) = gen_c(
            "struct S { n: i32 }\n\
             impl S { fn drop() { println(1) } }\n\
             fn main() { }",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(!c.contains("_lx_h0"), "{c}");
        assert!(!c.contains("goto _lx_drop_cleanup"), "{c}");
    }

    // ---- `()` 落槽（§17.15 / 槽位 1 字节占位）-----------------------------

    #[test]
    fn unit_value_does_not_land_in_a_c_slot() {
        // `()` 值的 C 表达式是 void（`lx_nothing()` / `((void)lx_task_wait(..))`），
        // 不能当初始化器：必须拆成「值当语句求值（副作用保住）+ 槽位置 0」。
        let (c, d) = gen_c(
            "fn nothing() {\n    println(7)\n}\n\
             fn main() {\n    let r = nothing()\n    println(1)\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(
            c.contains("lx_nothing();\n    unsigned char v_r = 0;"),
            "没有拆成「语句 + 占位」：{c}"
        );
        assert!(!c.contains("unsigned char v_r = lx_nothing()"), "{c}");
    }

    #[test]
    fn unit_task_await_does_not_land_in_a_c_slot() {
        let (c, d) = gen_c(
            "fn nothing() {\n    println(7)\n}\n\
             fn main() {\n    task_group {\n        let h = spawn nothing()\n\
                 let r = h.await\n        println(1)\n    }\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(c.contains("((void)lx_task_wait(v_h));"), "{c}");
        assert!(c.contains("unsigned char v_r = 0;"), "{c}");
        assert!(!c.contains("unsigned char v_r = ((void)"), "{c}");
    }

    #[test]
    fn unit_state_machine_local_uses_placeholder_field() {
        // 状态机体把 unit 局部量提升进 env：字段类型必须是 1 字节占位，
        // `void v_v;` 是 incomplete type（C11 6.7.2.1）。
        let (c, d) = gen_c(
            "async fn work() {\n    println(7)\n}\n\
             async fn runner() {\n    yield_now().await\n    let v = work().await\n\
             println(8)\n}\n\
             fn main() {\n    task_group {\n        let h = spawn () => {\n\
             runner().await\n        }\n        h.await\n        println(9)\n    }\n}",
        );
        assert!(d.is_empty(), "实际：{d:?}");
        assert!(!c.contains("void v_"), "env 字段成了 void：{c}");
        assert!(c.contains("unsigned char v_v;"), "{c}");
        assert!(c.contains("(e->v_v) = 0;"), "{c}");
    }
}
