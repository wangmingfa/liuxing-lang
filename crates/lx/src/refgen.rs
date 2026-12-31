//! `lx reference`：生成完整参考手册 `docs/tutorial/22.reference.md`。
//!
//! 设计目标：**抗漂移**。语法/诊断/CLI/属性/环境变量这些「文档正文」放在
//! `refgen_template.md` 模板里（人维护、随语言特性同步）；而最容易漂移的
//! **内置 API 清单**从源码自动抽取：
//!
//! - `core/*.lx` 的标准库方法：用与 `docgen` 相同的 `lexer`/`parser` 解析成
//!   AST，逐个 `impl` 块渲染方法签名，并抓取方法上方紧邻的 `//` / `///` 说明；
//   改了 core 方法，重跑命令就会更新表格，不会像手写清单那样漏掉。
//! - 编译器内建方法：从 `sema.rs` 的 `match name` 分支里抽方法名，和一份
//   结构化描述表（`BUILTIN_*`）比对，发现「源码里有、清单里没有」就报警，
//   提醒维护者补条目——让清单漂移当场可见。
//!
//! 用法：
//!   lx reference [-o <输出.md>] [--check]
//!   默认读仓库根的 `core/*.lx` 与 `crates/lx/src/sema.rs`（相对当前工作目录）。
//!   --check 时只比对、不写文件；内容不一致退出码 1（可当门禁用）。

use std::path::Path;

use crate::ast::{FnDecl, ImplBlock, Item, Param, SelfKind};
use crate::diagnostics::{self, line_col};
use crate::lexer;
use crate::parser;

const TEMPLATE_RAW: &str = include_str!("refgen_template.md");

/// 模板同样要归一成 LF：`include_str!` 是把字节原样嵌进来的，Windows 的
/// `core.autocrlf=true` checkout 会让模板带 CRLF，生成结果就跟着带 CRLF，
/// 与仓库里的 LF 文件对不上（`reference --check` 在 Windows 上因此恒红）。
fn template() -> &'static str {
    static LF: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LF.get_or_init(|| TEMPLATE_RAW.replace("\r\n", "\n"))
}

/// 一个从源码抽出的方法条目。
#[derive(Clone)]
struct MethodEntry {
    sig: String,
    doc: String,
}

/// 内建方法描述表（编译器原语，core 里没有 lx 声明）。
/// `name` 必须能在 sema.rs 的 match 分支里找到，否则 --check 会报「源码里没有」。
struct BuiltinRow {
    name: &'static str,
    sig: &'static str,
    doc: &'static str,
}

/// 全局函数（print/panic/env/GC 报告…）与运算符、内建类型方法。
/// 说明与签名以 SPEC-CORE / 教程 18、19 / README 为准。
static BUILTIN_GLOBALS: &[BuiltinRow] = &[
    BuiltinRow {
        name: "print",
        sig: "print(v: T)",
        doc: "打印且不换行；`str` 按字节输出，标量用 `%d`/`%lld`/`%g`/`%c`。",
    },
    BuiltinRow {
        name: "println",
        sig: "println(v: T)",
        doc: "打印并换行；`T` 需满足 Display，结构体/enum 靠 `impl Display for T`。",
    },
    BuiltinRow {
        name: "panic",
        sig: "panic(msg: str)",
        doc: "立即终止并展开栈，运行 `defer`/`drop` 清理。",
    },
    BuiltinRow {
        name: "assert",
        sig: "assert(cond: bool)",
        doc: "条件为假则 panic。`test_asserts` 另有 `assert_eq`/`assert_ne`。",
    },
    BuiltinRow {
        name: "to_string",
        sig: "to_string(v: T): str",
        doc: "走 Display 把值转字符串。",
    },
    BuiltinRow {
        name: "black_box",
        sig: "black_box<T>(v: T): T",
        doc: "优化屏障：返回值与 `v` 逐位相同，但逼编译器把值真正算出/落下，防止被常量折叠、外提或删除（benchmark 用）。",
    },
    BuiltinRow {
        name: "read_file",
        sig: "read_file(path: str): str",
        doc: "读整个文件；失败 panic（P1 文件 I/O 最小集）。",
    },
    BuiltinRow {
        name: "read_file_or_panic",
        sig: "read_file_or_panic(path: str): str",
        doc: "读文件，失败带原因 panic。",
    },
    BuiltinRow {
        name: "write_file",
        sig: "write_file(path: str, data: str)",
        doc: "整文件写入（覆盖）。",
    },
    BuiltinRow {
        name: "append_file",
        sig: "append_file(path: str, data: str)",
        doc: "追加写入。",
    },
    BuiltinRow {
        name: "read_line",
        sig: "read_line(): str?",
        doc: "从 stdin 读一行；EOF 得 None。",
    },
    BuiltinRow {
        name: "env",
        sig: "env(key: str): str?",
        doc: "读环境变量。",
    },
    BuiltinRow {
        name: "set_env",
        sig: "set_env(key: str, val: str)",
        doc: "设置环境变量。",
    },
    BuiltinRow {
        name: "args",
        sig: "args(): Vec<str>",
        doc: "进程命令行参数（含程序名）。",
    },
    BuiltinRow {
        name: "random",
        sig: "random(): f64",
        doc: "[0,1) 随机浮点。",
    },
    BuiltinRow {
        name: "rand_range",
        sig: "rand_range(lo: i64, hi: i64): i64",
        doc: "[lo,hi) 随机整数。",
    },
    BuiltinRow {
        name: "seed",
        sig: "seed(n: u64)",
        doc: "重置随机数种子。",
    },
    BuiltinRow {
        name: "unix_sec",
        sig: "unix_sec(): i64",
        doc: "Unix 时间戳（秒）。",
    },
    BuiltinRow {
        name: "unix_ms",
        sig: "unix_ms(): i64",
        doc: "Unix 时间戳（毫秒）。",
    },
    BuiltinRow {
        name: "monotonic_ms",
        sig: "monotonic_ms(): i64",
        doc: "单调时钟（毫秒），适合计时。",
    },
    BuiltinRow {
        name: "monotonic_ns",
        sig: "monotonic_ns(): i64",
        doc: "单调时钟（纳秒），benchmark 计时地基。",
    },
    BuiltinRow {
        name: "last_error",
        sig: "last_error(): i32",
        doc: "读取本线程最近一次 C 调用的 errno（FFI 稿 P11，不做隐式捕获）。",
    },
    BuiltinRow {
        name: "utc_iso",
        sig: "utc_iso(): str",
        doc: "UTC 时间 ISO-8601 字符串。",
    },
    BuiltinRow {
        name: "cleanup_total",
        sig: "cleanup_total(): usize",
        doc: "当前函数清理报告的条目数（§9）。",
    },
    BuiltinRow {
        name: "cleanup_failures",
        sig: "cleanup_failures(): usize",
        doc: "清理失败数。",
    },
    BuiltinRow {
        name: "cleanup_overflow",
        sig: "cleanup_overflow(): usize",
        doc: "明细溢出计数（明细上限 8 条）。",
    },
    BuiltinRow {
        name: "cleanup_detail",
        sig: "cleanup_detail(i: usize): str",
        doc: "第 i 条清理明细（文件:行/类型/字段路径）。",
    },
    BuiltinRow {
        name: "cleanup_panic",
        sig: "cleanup_panic(): bool",
        doc: "清理段是否发生过 panic。",
    },
    BuiltinRow {
        name: "cleanup_spill",
        sig: "cleanup_spill()",
        doc: "把当前报告并入进程级堆收集并清空（须在清理外调用）。",
    },
    BuiltinRow {
        name: "cleanup_spilled",
        sig: "cleanup_spilled(): usize",
        doc: "堆收集的条目数。",
    },
    BuiltinRow {
        name: "cleanup_spilled_detail",
        sig: "cleanup_spilled_detail(i: usize): str",
        doc: "堆收集第 i 条明细。",
    },
    BuiltinRow {
        name: "cleanup_task_total",
        sig: "cleanup_task_total(&h): usize",
        doc: "任务/线程句柄上的清理总数。",
    },
    BuiltinRow {
        name: "cleanup_task_panic",
        sig: "cleanup_task_panic(&h): bool",
        doc: "任务句柄清理是否 panic。",
    },
    BuiltinRow {
        name: "cleanup_task_cancelled",
        sig: "cleanup_task_cancelled(&h): bool",
        doc: "任务是否被取消（取消不计入 total）。",
    },
    BuiltinRow {
        name: "check_cancelled",
        sig: "check_cancelled()",
        doc: "在当前任务里检查取消状态。",
    },
    BuiltinRow {
        name: "alloc_count",
        sig: "alloc_count(): i64",
        doc: "累计分配次数（需 `LX_ALLOC_STATS=1` 开启计数；未开启返回 -1；稳定帧零分配验收用）。",
    },
    BuiltinRow {
        name: "inspect_enable",
        sig: "inspect_enable(): bool",
        doc: "开启当前进程的内存诊断模式：分配路径累计次数/字节并在进程退出时向 stderr 输出诊断摘要；默认关闭。",
    },
    BuiltinRow {
        name: "inspect_active",
        sig: "inspect_active(): bool",
        doc: "当前进程是否已开启内存诊断模式。",
    },
    BuiltinRow {
        name: "pending_timers",
        sig: "pending_timers(): usize",
        doc: "运行时尚未触发的定时器数（调试用）。",
    },
    BuiltinRow {
        name: "on_blocking_pool",
        sig: "on_blocking_pool(): bool",
        doc: "当前是否在 blocking 线程池运行。",
    },
    BuiltinRow {
        name: "spawn",
        sig: "spawn(f: fn mut())",
        doc: "在 task_group 内派生任务；返回的句柄绑定后 await。",
    },
    BuiltinRow {
        name: "sleep",
        sig: "sleep(ms: i64)",
        doc: "阻塞睡眠（毫秒）；async 里用 `sleep` 的 future 形式真挂起。",
    },
    BuiltinRow {
        name: "sleep_ms",
        sig: "sleep_ms(ms: i64)",
        doc: "同 sleep 的毫秒别名。",
    },
    BuiltinRow {
        name: "with_timeout",
        sig: "with_timeout(deadline: i64, f): Future<T>",
        doc: "给 future 加超时；纯内层 `.await` 抛 `Timeout`（`Expired`），内层可抛 `E` 时抛 `TimeoutError<E>`（`Expired | Inner(E)`）。",
    },
    BuiltinRow {
        name: "race",
        sig: "race(a, b): Future<T>",
        doc: "两个 future 竞速，先完成者胜出；任一分支可抛时 `.await` 抛其错误（两分支错误类型需兼容，否则 LX0352）。",
    },
];

/// 内建类型方法（str/Vec/Map/Set/标量/迭代器等原语）。说明以教程 05/08/18/19 为准。
static BUILTIN_METHODS: &[BuiltinRow] = &[
    BuiltinRow {
        name: "len",
        sig: "s.len(): usize",
        doc: "字节/元素个数；容器与 str 通用。不支持 `len(x)` 自由函数（LX0260）。",
    },
    BuiltinRow {
        name: "is_empty",
        sig: "s.is_empty(): bool",
        doc: "是否为空。",
    },
    BuiltinRow {
        name: "push",
        sig: "v.push(x: T)",
        doc: "向量尾插。",
    },
    BuiltinRow {
        name: "pop",
        sig: "v.pop(): T?",
        doc: "弹出尾部；空得 None。",
    },
    BuiltinRow {
        name: "clear",
        sig: "v.clear()",
        doc: "清空容器。",
    },
    BuiltinRow {
        name: "insert",
        sig: "m.insert(k, v)",
        doc: "Map/Set 插入；Map 返回旧值 Option。",
    },
    BuiltinRow {
        name: "get",
        sig: "m.get(k): V?",
        doc: "Map 按键取值（需 V: Copy 的口径见教程）。",
    },
    BuiltinRow {
        name: "get_or",
        sig: "m.get_or(k, default): V",
        doc: "取值，缺键给默认值。",
    },
    BuiltinRow {
        name: "contains_key",
        sig: "m.contains_key(k): bool",
        doc: "Map 是否含该键。",
    },
    BuiltinRow {
        name: "get_key_value",
        sig: "m.get_key_value(k): (&K, &V)?",
        doc: "Map 按键取键值引用；命中给 `Some((&K, &V))`，两个引用都指向表内槽位。",
    },
    BuiltinRow {
        name: "entry",
        sig: "m.entry(k): MapEntry<K, V>",
        doc: "Map 条目句柄：持有表的可变借用，配合 `or_insert` / `or_insert_with` / `and_modify` 链式操作。",
    },
    BuiltinRow {
        name: "or_insert",
        sig: "e.or_insert(v): &mut V",
        doc: "Entry 未命中则插入 `v`，返回槽位可变引用。",
    },
    BuiltinRow {
        name: "or_insert_with",
        sig: "e.or_insert_with(f): &mut V",
        doc: "Entry 未命中才调用 `fn(): V` 算默认值并插入，返回槽位可变引用。",
    },
    BuiltinRow {
        name: "and_modify",
        sig: "e.and_modify(f): MapEntry<K, V>",
        doc: "Entry 命中才调用 `fn(&mut V)` 就地改，返回句柄可继续链式 `or_insert`；Map 上的两参形式 `m.and_modify(k, f)` 返回是否命中。",
    },
    BuiltinRow {
        name: "contains",
        sig: "c.contains(x): bool",
        doc: "Set 是否含元素；str 判断是否含子串。",
    },
    BuiltinRow {
        name: "remove",
        sig: "m.remove(k): V?",
        doc: "按键删并返回旧值；Set 同理。",
    },
    BuiltinRow {
        name: "keys",
        sig: "m.keys(): Iter<K>",
        doc: "惰性键迭代器；活着时改表报 LX0217。",
    },
    BuiltinRow {
        name: "values",
        sig: "m.values(): Iter<V>",
        doc: "惰性值迭代器。",
    },
    BuiltinRow {
        name: "pairs",
        sig: "m.pairs(): Iter<(K, V)>",
        doc: "惰性键值对迭代器。",
    },
    BuiltinRow {
        name: "iter",
        sig: "c.iter(): Iter<T>",
        doc: "容器惰性迭代器。",
    },
    BuiltinRow {
        name: "iter_mut",
        sig: "c.iter_mut(): Iter<&mut T>",
        doc: "可变迭代器。",
    },
    BuiltinRow {
        name: "next",
        sig: "it.next(): T?",
        doc: "迭代器取下一个。",
    },
    BuiltinRow {
        name: "collect",
        sig: "it.collect(): Vec<T>",
        doc: "把迭代器收成 Vec。",
    },
    BuiltinRow {
        name: "count",
        sig: "it.count(): usize",
        doc: "迭代计数；str.count(pat) 是子串出现次数。",
    },
    BuiltinRow {
        name: "map",
        sig: "it.map(f): Iter",
        doc: "惰性映射。",
    },
    BuiltinRow {
        name: "filter",
        sig: "it.filter(f): Iter",
        doc: "惰性过滤。",
    },
    BuiltinRow {
        name: "take",
        sig: "it.take(n): Iter",
        doc: "取前 n 个。",
    },
    BuiltinRow {
        name: "skip",
        sig: "it.skip(n): Iter",
        doc: "跳前 n 个。",
    },
    BuiltinRow {
        name: "enumerate",
        sig: "it.enumerate(): Iter",
        doc: "带下标。",
    },
    BuiltinRow {
        name: "zip",
        sig: "it.zip(other): Iter",
        doc: "逐一配对。",
    },
    BuiltinRow {
        name: "fold",
        sig: "it.fold(init, f): T",
        doc: "折叠。",
    },
    BuiltinRow {
        name: "nth",
        sig: "it.nth(n): T?",
        doc: "取第 n 个。",
    },
    BuiltinRow {
        name: "last",
        sig: "it.last(): T?",
        doc: "取最后一个。",
    },
    BuiltinRow {
        name: "find",
        sig: "it.find(f): T?",
        doc: "找第一个满足谓词的元素。",
    },
    BuiltinRow {
        name: "find_map",
        sig: "it.find_map(f): U?",
        doc: "找第一个返回 `Some` 的映射结果。",
    },
    BuiltinRow {
        name: "position",
        sig: "it.position(f): usize?",
        doc: "找第一个满足谓词的元素下标。",
    },
    BuiltinRow {
        name: "partition",
        sig: "it.partition(f): (Vec<T>, Vec<T>)",
        doc: "按谓词分成两组，满足的在前。",
    },
    BuiltinRow {
        name: "reduce",
        sig: "it.reduce(f): T?",
        doc: "以首元素为初值折叠；空流得 None。",
    },
    BuiltinRow {
        name: "sum",
        sig: "it.sum(): T",
        doc: "数值元素求和；空流得 0。",
    },
    BuiltinRow {
        name: "product",
        sig: "it.product(): T",
        doc: "数值元素求积；空流得 1。",
    },
    BuiltinRow {
        name: "min",
        sig: "it.min(): T?",
        doc: "最小元素（需 `Ord`）；空流得 None。",
    },
    BuiltinRow {
        name: "max",
        sig: "it.max(): T?",
        doc: "最大元素（需 `Ord`）；空流得 None。",
    },
    BuiltinRow {
        name: "take_while",
        sig: "it.take_while(f): Iter",
        doc: "惰性截断至谓词首次为假。",
    },
    BuiltinRow {
        name: "skip_while",
        sig: "it.skip_while(f): Iter",
        doc: "惰性跳过前导满足谓词的一段。",
    },
    BuiltinRow {
        name: "peekable",
        sig: "it.peekable(): Iter",
        doc: "标记可预取（恒等适配器）。",
    },
    BuiltinRow {
        name: "peek",
        sig: "it.peek(): T?",
        doc: "预取下一个元素而不消耗游标。",
    },
    BuiltinRow {
        name: "flatten",
        sig: "it.flatten(): Iter",
        doc: "把 `Iter<Iter<U>>` 摊平为 `Iter<U>`。",
    },
    BuiltinRow {
        name: "fill",
        sig: "s.fill(x)",
        doc: "仅 `&mut [T]`：填充。",
    },
    BuiltinRow {
        name: "swap",
        sig: "s.swap(i, j)",
        doc: "仅 `&mut [T]`：交换两元素。",
    },
    BuiltinRow {
        name: "trim",
        sig: "s.trim(): str",
        doc: "去首尾空白（ASCII 口径）。",
    },
    BuiltinRow {
        name: "to_upper",
        sig: "s.to_upper(): str",
        doc: "转大写（ASCII）。",
    },
    BuiltinRow {
        name: "to_lower",
        sig: "s.to_lower(): str",
        doc: "转小写（ASCII）。",
    },
    BuiltinRow {
        name: "starts_with",
        sig: "s.starts_with(p): bool",
        doc: "前缀判断。",
    },
    BuiltinRow {
        name: "ends_with",
        sig: "s.ends_with(p): bool",
        doc: "后缀判断。",
    },
    BuiltinRow {
        name: "index_of",
        sig: "s.index_of(p): i64",
        doc: "子串位置；未命中 -1。",
    },
    BuiltinRow {
        name: "replace",
        sig: "s.replace(a, b): str",
        doc: "替换子串。",
    },
    BuiltinRow {
        name: "repeat",
        sig: "s.repeat(n): str",
        doc: "重复 n 次。",
    },
    BuiltinRow {
        name: "to_i32",
        sig: "s.to_i32(): i32",
        doc: "字符串转整数。",
    },
    BuiltinRow {
        name: "to_i64",
        sig: "s.to_i64(): i64",
        doc: "字符串转整数。",
    },
    BuiltinRow {
        name: "to_f64",
        sig: "s.to_f64(): f64",
        doc: "字符串转浮点。",
    },
    BuiltinRow {
        name: "to_u8",
        sig: "s.to_u8(): u8",
        doc: "字符串转无符号 8 位整数。",
    },
    BuiltinRow {
        name: "to_u16",
        sig: "s.to_u16(): u16",
        doc: "字符串转无符号 16 位整数。",
    },
    BuiltinRow {
        name: "to_u32",
        sig: "s.to_u32(): u32",
        doc: "字符串转无符号 32 位整数。",
    },
    BuiltinRow {
        name: "to_u64",
        sig: "s.to_u64(): u64",
        doc: "字符串转无符号 64 位整数。",
    },
    BuiltinRow {
        name: "to_f32",
        sig: "s.to_f32(): f32",
        doc: "字符串转 32 位浮点。",
    },
    BuiltinRow {
        name: "to_bool",
        sig: "s.to_bool(): bool",
        doc: "字符串转布尔（只认 \"true\"/\"false\"）。",
    },
    BuiltinRow {
        name: "to_hex",
        sig: "s.to_hex(): i64",
        doc: "十六进制字符串转整数（允许 0x 前缀）。",
    },
    BuiltinRow {
        name: "abs",
        sig: "x.abs(): T",
        doc: "绝对值（整数/浮点）。",
    },
    BuiltinRow {
        name: "min",
        sig: "x.min(y): T",
        doc: "较小者。",
    },
    BuiltinRow {
        name: "max",
        sig: "x.max(y): T",
        doc: "较大者。",
    },
    BuiltinRow {
        name: "clamp",
        sig: "x.clamp(lo, hi): T",
        doc: "夹到区间。",
    },
    BuiltinRow {
        name: "pow",
        sig: "x.pow(n): T",
        doc: "整数幂。",
    },
    BuiltinRow {
        name: "sqrt",
        sig: "x.sqrt(): f64",
        doc: "平方根。",
    },
    BuiltinRow {
        name: "floor",
        sig: "x.floor(): f64",
        doc: "向下取整。",
    },
    BuiltinRow {
        name: "ceil",
        sig: "x.ceil(): f64",
        doc: "向上取整。",
    },
    BuiltinRow {
        name: "powf",
        sig: "x.powf(y): f64",
        doc: "浮点幂。",
    },
    BuiltinRow {
        name: "round",
        sig: "x.round(): T",
        doc: "浮点就近取整，半值远离零（`f32` 走 `roundf`）。",
    },
    BuiltinRow {
        name: "trunc",
        sig: "x.trunc(): T",
        doc: "浮点向零取整（`f32` 走 `truncf`）。",
    },
    BuiltinRow {
        name: "is_nan",
        sig: "x.is_nan(): bool",
        doc: "浮点是否为 NaN（仅 `f32`/`f64`）。",
    },
    BuiltinRow {
        name: "sin",
        sig: "x.sin(): T",
        doc: "正弦（弧度，libm）。",
    },
    BuiltinRow {
        name: "cos",
        sig: "x.cos(): T",
        doc: "余弦（弧度，libm）。",
    },
    BuiltinRow {
        name: "log",
        sig: "x.log(): T",
        doc: "自然对数（libm，负数得 NaN、0 得 -inf）。",
    },
    BuiltinRow {
        name: "exp",
        sig: "x.exp(): T",
        doc: "e 的 x 次幂（libm）。",
    },
    BuiltinRow {
        name: "checked_add",
        sig: "x.checked_add(y): T?",
        doc: "溢出检查加法；越界得 None。",
    },
    BuiltinRow {
        name: "checked_sub",
        sig: "x.checked_sub(y): T?",
        doc: "溢出检查减法；越界得 None。",
    },
    BuiltinRow {
        name: "checked_mul",
        sig: "x.checked_mul(y): T?",
        doc: "溢出检查乘法；越界得 None。",
    },
    BuiltinRow {
        name: "checked_div",
        sig: "x.checked_div(y): T?",
        doc: "溢出检查除法；零除数或 `MIN / -1` 得 None。",
    },
    BuiltinRow {
        name: "checked_rem",
        sig: "x.checked_rem(y): T?",
        doc: "溢出检查取余；零除数或 `MIN % -1` 得 None。",
    },
    BuiltinRow {
        name: "checked_neg",
        sig: "x.checked_neg(): T?",
        doc: "溢出检查取负（仅有符号整数）；`MIN` 得 None。",
    },
    BuiltinRow {
        name: "checked_shl",
        sig: "x.checked_shl(n: u32): T?",
        doc: "溢出检查左移；`n >= 位宽` 得 None。",
    },
    BuiltinRow {
        name: "checked_shr",
        sig: "x.checked_shr(n: u32): T?",
        doc: "溢出检查右移；`n >= 位宽` 得 None。",
    },
    BuiltinRow {
        name: "wrapping_add",
        sig: "x.wrapping_add(y): T",
        doc: "回绕加法（按位宽取模）。",
    },
    BuiltinRow {
        name: "wrapping_sub",
        sig: "x.wrapping_sub(y): T",
        doc: "回绕减法（按位宽取模）。",
    },
    BuiltinRow {
        name: "wrapping_mul",
        sig: "x.wrapping_mul(y): T",
        doc: "回绕乘法（按位宽取模）。",
    },
    BuiltinRow {
        name: "wrapping_neg",
        sig: "x.wrapping_neg(): T",
        doc: "回绕取负（仅有符号整数；`MIN` 得 `MIN`）。",
    },
    BuiltinRow {
        name: "wrapping_shl",
        sig: "x.wrapping_shl(n: u32): T",
        doc: "回绕左移；移位量按位宽减一取掩码。",
    },
    BuiltinRow {
        name: "wrapping_shr",
        sig: "x.wrapping_shr(n: u32): T",
        doc: "回绕右移；移位量按位宽减一取掩码。",
    },
    BuiltinRow {
        name: "div_ceil",
        sig: "x.div_ceil(y): T",
        doc: "向上取整除法；零除数或结果溢出 panic。",
    },
    BuiltinRow {
        name: "count_ones",
        sig: "x.count_ones(): u32",
        doc: "二进制补码中 1 的个数。",
    },
    BuiltinRow {
        name: "leading_zeros",
        sig: "x.leading_zeros(): u32",
        doc: "从最高位起的连续 0 个数；0 得位宽。",
    },
];

/// `lx reference [-o 路径] [--check]`
/// 读文本并统一成 LF。仓库在 Windows 上是 CRLF checkout，而词法分析给出的偏移
/// 是按原始字节算的、`str::lines()` 又会把行尾的 `\r` 丢掉——不归一就会出现
/// 「行号往前漂、文档注释抓到上一行」的怪现象（2026-12-15 windows CI 上
/// `reference --check` 就这么红的：`core/char.lx` 的方法说明全变成 `—`）。
fn read_text(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map(|s| s.replace("\r\n", "\n"))
        .map_err(|e| format!("读不了 `{path}`: {e}"))
}

/// 报错并返回退出码。CI 上额外发一条 `::error` 工作流注解——私有仓库的 job
/// 日志要 admin 才能拉，注解（check-run annotations）是唯一能拿到的诊断通道。
fn emit_fail(msg: &str) -> u8 {
    eprintln!("error: {msg}");
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        println!("::error::{msg}");
    }
    1
}

/// 找出两份文本的第一处差异：返回 (行号, 生成侧该行, 仓库里该行)。
/// 只为报错定位用，行号从 1 起，内容截断到 120 字符避免刷屏。
fn first_diff(existing: &str, want: &str) -> Option<(usize, String, String)> {
    let a: Vec<&str> = want.lines().collect();
    let b: Vec<&str> = existing.lines().collect();
    let clip = |s: &str| -> String {
        if s.chars().count() > 120 {
            format!("{}…", s.chars().take(120).collect::<String>())
        } else {
            s.to_string()
        }
    };
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or("<缺行>");
        let y = b.get(i).copied().unwrap_or("<缺行>");
        if x != y {
            return Some((i + 1, clip(x), clip(y)));
        }
    }
    None
}

pub fn run(args: &[String]) -> u8 {
    let mut out_path = "docs/tutorial/22.reference.md".to_string();
    let mut check = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" => {
                i += 1;
                match args.get(i) {
                    Some(p) => out_path = p.clone(),
                    None => {
                        eprintln!("error: `-o` 需要一个输出文件路径");
                        return 2;
                    }
                }
            }
            "--check" => check = true,
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            _ => {
                eprintln!("error: reference 不接受位置参数（用 -o 指定输出）");
                return 2;
            }
        }
        i += 1;
    }

    let core_entries = match collect_core_methods("core") {
        Ok(e) => e,
        Err(msg) => return emit_fail(&msg),
    };
    let drift = check_builtin_drift();
    let diag = match collect_diagnostics() {
        Ok(d) => d,
        Err(msg) => return emit_fail(&msg),
    };
    let usage = match collect_usage_sections() {
        Ok(u) => u,
        Err(msg) => return emit_fail(&msg),
    };

    let md = render(&core_entries, &drift, &diag, &usage);

    if check {
        let existing = std::fs::read_to_string(&out_path).unwrap_or_default();
        // 工作区的 .md 在 Windows 上是 CRLF（`core.autocrlf=true`），生成器写 LF。
        // 比之前先把行尾归一，两侧口径一致（同 `read_text` 对输入的处理）。
        let existing = existing.replace("\r\n", "\n");
        if existing == md {
            println!("reference: {out_path} 与源码一致");
            0
        } else {
            eprintln!(
                "error: {out_path} 与源码生成结果不一致，请重跑 `lx reference -o {out_path}`"
            );
            // 光说「不一致」没法定位：把第一处差异打出来（CI 上顺手发成 GitHub
            // 注解，日志拿不到权限时也能从 annotations 里读到）。
            if let Some((line, want, got)) = first_diff(&existing, &md) {
                eprintln!("  第 {line} 行：仓库里是 {got:?}");
                eprintln!("  第 {line} 行：生成结果是 {want:?}");
                if std::env::var_os("GITHUB_ACTIONS").is_some() {
                    println!(
                        "::error file={out_path},line={line}::第 {line} 行不一致｜仓库 {got}｜生成 {want}"
                    );
                }
            }
            1
        }
    } else {
        if let Some(parent) = Path::new(&out_path).parent()
            && !parent.as_os_str().is_empty()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            eprintln!("error: 创建目录失败: {e}");
            return 2;
        }
        match std::fs::write(&out_path, &md) {
            Ok(_) => {
                let total: usize = core_entries
                    .iter()
                    .map(|(_, groups)| groups.iter().map(|(_, ms)| ms.len()).sum::<usize>())
                    .sum();
                let diags: usize = diag.iter().map(|g| g.rows.len()).sum();
                println!("已写入 {out_path}（core 方法 {total} 条，诊断码 {diags} 条）");
                for d in &drift {
                    eprintln!("warn: {d}");
                }
                0
            }
            Err(e) => {
                eprintln!("error: 无法写入 {out_path}: {e}");
                2
            }
        }
    }
}

/// 解析 core 目录下所有 .lx，抽出每个 impl 块的方法签名 + 紧邻说明注释。
fn collect_core_methods(
    dir: &str,
) -> Result<Vec<(String, Vec<(String, Vec<MethodEntry>)>)>, String> {
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .map_err(|e| format!("读不了 core 目录 `{dir}`: {e}"))?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "lx").unwrap_or(false))
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("`{dir}` 里没有 .lx 文件"));
    }

    let mut result = Vec::new();
    for f in files {
        let src = read_text(&f)?;
        let mut diags = Vec::new();
        let tokens = lexer::lex(&src, &mut diags);
        let program = parser::parse_program(&tokens, &mut diags);
        if diagnostics::error_count(&diags) > 0 {
            return Err(format!("`{f}` 解析失败（生成器只认能解析的源码）"));
        }
        let lines: Vec<&str> = src.lines().collect();
        let private_types: Vec<String> = program
            .items
            .iter()
            .filter_map(|it| match it {
                Item::Struct(s) if !s.is_pub => Some(s.name.clone()),
                Item::Enum(e) if !e.is_pub => Some(e.name.clone()),
                _ => None,
            })
            .collect();
        let mut groups = Vec::new();
        let mut free_fns: Vec<MethodEntry> = Vec::new();
        for item in &program.items {
            if let Item::Impl(imp) = item {
                if private_types.iter().any(|n| imp.target.render() == *n) {
                    continue;
                }
                groups.push(impl_entries(imp, &lines));
            } else if let Item::Fn(f) = item {
                if f.is_pub {
                    free_fns.push(MethodEntry {
                        sig: sig_method(f),
                        doc: method_doc(&lines, f.span.start),
                    });
                }
            }
        }
        if !free_fns.is_empty() {
            groups.push(("顶层函数".to_string(), free_fns));
        }
        let name = Path::new(&f)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| f.clone());
        result.push((name, groups));
    }
    Ok(result)
}

fn impl_entries(imp: &ImplBlock, lines: &[&str]) -> (String, Vec<MethodEntry>) {
    let target = impl_head(imp);
    let methods = imp
        .methods
        .iter()
        .map(|m| MethodEntry {
            sig: sig_method(m),
            doc: method_doc(lines, m.span.start),
        })
        .collect();
    (target, methods)
}

fn impl_head(imp: &ImplBlock) -> String {
    let gens = if imp.generics.is_empty() {
        String::new()
    } else {
        let parts: Vec<String> = imp
            .generics
            .iter()
            .map(|g| {
                if g.bounds.is_empty() {
                    g.name.clone()
                } else {
                    format!(
                        "{}: {}",
                        g.name,
                        g.bounds
                            .iter()
                            .map(|b| b.render())
                            .collect::<Vec<_>>()
                            .join(" + ")
                    )
                }
            })
            .collect();
        format!("<{}>", parts.join(", "))
    };
    match &imp.trait_path {
        Some(t) => format!("impl{gens} {} for {}", t.render(), imp.target.render()),
        None => format!("impl{gens} {}", imp.target.render()),
    }
}

fn sig_method(m: &FnDecl) -> String {
    let generics = if m.generics.is_empty() {
        String::new()
    } else {
        let parts: Vec<String> = m
            .generics
            .iter()
            .map(|g| {
                if g.bounds.is_empty() {
                    g.name.clone()
                } else {
                    format!(
                        "{}: {}",
                        g.name,
                        g.bounds
                            .iter()
                            .map(|b| b.render())
                            .collect::<Vec<_>>()
                            .join(" + ")
                    )
                }
            })
            .collect();
        format!("<{}>", parts.join(", "))
    };
    let params = m
        .params
        .iter()
        .map(param_text)
        .collect::<Vec<_>>()
        .join(", ");
    let ret = match &m.ret {
        Some(t) => format!(": {}", t.render()),
        None => String::new(),
    };
    format!("fn {name}{generics}({params}){ret}", name = m.name)
}

fn param_text(p: &Param) -> String {
    if let Some(kind) = p.self_kind {
        return match kind {
            SelfKind::Value => if p.is_mut { "mut self" } else { "self" }.to_string(),
            SelfKind::Ref => "&self".to_string(),
            SelfKind::RefMut => "&mut self".to_string(),
            SelfKind::Static => "Self".to_string(),
        };
    }
    // 命名参数：`name~: T`；可选命名参数 `name?: T`（类型存的是 `Option<T>`，展示用内层 `T`）
    let mut name = p.name.clone().unwrap_or_else(|| "_".to_string());
    if p.optional {
        name.push('?');
    } else if p.label {
        name.push('~');
    }
    let mut s = match &p.ty {
        Some(t) if p.optional => {
            let shown = match t {
                crate::ast::Type::Path { path, args }
                    if path.len() == 1 && path[0] == "Option" && args.len() == 1 =>
                {
                    args[0].render()
                }
                _ => t.render(),
            };
            format!("{}: {}", name, shown)
        }
        Some(t) => format!("{}: {}", name, t.render()),
        None => name,
    };
    if let Some(d) = &p.default {
        s.push_str(&format!(" = {}", crate::ast::expr_text(d)));
    }
    s
}

/// 方法上方紧邻的说明块：`///` 或 `//` 都认（core 里两种注释都在用）。
/// `////` 分隔线、`//!` 文件注释、空行都会断开；属性行 `#[…]` 跳过。
fn method_doc(lines: &[&str], offset: usize) -> String {
    let src = lines.join("\n");
    let (line, _) = line_col(&src, offset);
    let mut idx = line.saturating_sub(1);
    while idx > 0 && lines[idx - 1].trim_start().starts_with("#[") {
        idx -= 1;
    }
    let mut picked: Vec<String> = Vec::new();
    while idx > 0 {
        let t = lines[idx - 1].trim_start();
        if t.starts_with("////") || t.starts_with("//!") || t.is_empty() {
            break;
        }
        let rest = if let Some(r) = t.strip_prefix("///") {
            r
        } else if let Some(r) = t.strip_prefix("//") {
            r
        } else {
            break;
        };
        picked.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
        idx -= 1;
    }
    picked.reverse();
    // 去掉纯分隔性质的长横线注释
    picked
        .into_iter()
        .filter(|s| {
            let t = s.trim();
            !(t.starts_with('-') && t.chars().filter(|&c| c == '-').count() > 4)
        })
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

/// 核对内建描述表里的名字是否还在 sema.rs 里，逆向也查一遍（发现新原语）。
fn check_builtin_drift() -> Vec<String> {
    // 内建名在 sema.rs / codegen.rs 里有三种写法：match 的 `"n" =>`、
    // 白名单的 `matches!(name, "n" | ...)`、嵌套 match 的 `"n" => Ty::…`。
    // 这里只做宽松核对：名字作为带引号的字符串在任一文件出现就算存在，
    // 目的仅是发现「整名被删/改名」这种大漂移，不追求精确到分支。
    let mut src = read_text("crates/lx/src/sema.rs").unwrap_or_default();
    src.push_str(&read_text("crates/lx/src/codegen.rs").unwrap_or_default());
    let mut warns = Vec::new();
    for row in BUILTIN_GLOBALS.iter().chain(BUILTIN_METHODS.iter()) {
        let needle = format!("\"{}\"", row.name);
        if !src.contains(&needle) {
            warns.push(format!(
                "内建条目 `{}` 在 sema.rs 里找不到对应分支，可能已改名/移除",
                row.name
            ));
        }
    }
    warns
}

/// 一组诊断码行：`(码, 说明)`，说明已是可直接放进 Markdown 的文本。
struct DiagGroup {
    title: &'static str,
    rows: Vec<(String, String)>,
}

/// 从权威源自动抽取诊断码表：
/// - LX 语义码（LX0xxx）：`docs/design/SPEC-CORE.md` §17 的 markdown 表格
///   `| LX0201 | 含义 | 章节 |`，保留章节列；
/// - LX 模块码（LX0274+）、E 系列、W 系列：`docs/tutorial/21.appendix.md` §21.9
///   的 ```text 块，形如 `LX0274  说明`。
///
/// 两处 LX 码会重叠（SPEC 到 LX0273，appendix 从 LX0201 起），按码去重：
/// SPEC 里有的用 SPEC 版本（带章节、措辞权威），只在 appendix 出现的补进来。
fn collect_diagnostics() -> Result<Vec<DiagGroup>, String> {
    let spec = read_text("docs/design/SPEC-CORE.md")?;
    let appendix = read_text("docs/tutorial/21.appendix.md")?;
    parse_diagnostics(&spec, &appendix)
}

/// 纯函数版：喂两份文档内容，按 §17 / §21.9 的格式抽码。单测直接喂字符串，不依赖 CWD。
fn parse_diagnostics(spec: &str, appendix: &str) -> Result<Vec<DiagGroup>, String> {
    // 1) SPEC §17 的 markdown 表格：抓 `| LXxxxx | ... | ... |`
    let mut lx: Vec<(String, String)> = Vec::new();
    let mut in_sec17 = false;
    for line in spec.lines() {
        let t = line.trim();
        if t.starts_with("# 17.") || t.starts_with("## 17.") {
            in_sec17 = true;
            continue;
        }
        if in_sec17 && (t.starts_with("# ") || t.starts_with("## ")) {
            break; // 进入下一章
        }
        if !in_sec17 || !t.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = t.trim_matches('|').split('|').map(str::trim).collect();
        if cells.len() < 2 || !is_diag_code(cells[0], "LX") {
            continue;
        }
        let code = cells[0].to_string();
        let chapter = cells.get(2).copied().unwrap_or("");
        let mut desc = cells[1].to_string();
        if !chapter.is_empty() && chapter != "—" && chapter != "-" {
            desc.push_str(&format!("（{chapter}）"));
        }
        lx.push((code, desc));
    }
    if lx.is_empty() {
        return Err("没能从 SPEC-CORE.md §17 抽到任何 LX 码，表格格式可能变了".into());
    }

    // 2) appendix §21.9 的 text 块：抓 `CODE  说明`，按前缀分流
    let mut appendix_lx: Vec<(String, String)> = Vec::new();
    let mut e_series: Vec<(String, String)> = Vec::new();
    let mut w_series: Vec<(String, String)> = Vec::new();
    let mut in_sec219 = false;
    for line in appendix.lines() {
        let t = line.trim();
        if t.starts_with("## 21.9") {
            in_sec219 = true;
            continue;
        }
        if in_sec219 && t.starts_with("## ") {
            break;
        }
        if !in_sec219 {
            continue;
        }
        let Some((code, desc)) = split_diag_line(t) else {
            continue;
        };
        if code.starts_with("LX") {
            appendix_lx.push((code, desc));
        } else if code.starts_with('E') {
            e_series.push((code, desc));
        } else if code.starts_with('W') {
            w_series.push((code, desc));
        }
    }

    // 3) 合并：SPEC 里没有的 LX 码（主要是 0274+ 模块码）补进 lx，按码排序
    let spec_codes: std::collections::HashSet<String> = lx.iter().map(|(c, _)| c.clone()).collect();
    for (code, desc) in appendix_lx {
        if !spec_codes.contains(&code) {
            lx.push((code, desc));
        }
    }
    lx.sort_by(|a, b| a.0.cmp(&b.0));
    e_series.sort_by(|a, b| a.0.cmp(&b.0));
    w_series.sort_by(|a, b| a.0.cmp(&b.0));

    // E/W 可能为空（例如文档还没写告警码），不强制；但 LX 必须抽到，
    // 否则说明 SPEC 表格格式变了，静默产出空表比报错更危险。
    Ok(vec![
        DiagGroup {
            title: "LX 系列（词法/语法/语义，源自 SPEC-CORE.md §17）",
            rows: lx,
        },
        DiagGroup {
            title: "E 系列（资源 / 借用 / async 与并发诊断）",
            rows: e_series,
        },
        DiagGroup {
            title: "W 系列（告警，不阻断编译）",
            rows: w_series,
        },
    ])
}

fn is_diag_code(s: &str, prefix: &str) -> bool {
    s.starts_with(prefix)
        && s.len() > prefix.len()
        && s[prefix.len()..].chars().all(|c| c.is_ascii_digit())
}

/// 拆 `LX0274  说明` 这种行：码与说明之间至少一个空白。
fn split_diag_line(line: &str) -> Option<(String, String)> {
    let pos = line.find(char::is_whitespace)?;
    let code = &line[..pos];
    if !(is_diag_code(code, "LX") || is_diag_code(code, "E") || is_diag_code(code, "W")) {
        return None;
    }
    let desc = line[pos..].trim();
    if desc.is_empty() {
        return None;
    }
    Some((code.to_string(), desc.to_string()))
}

/// `main.rs` 的 `USAGE` 里三段结构化文本：CLI 子命令、环境变量、退出码。
/// 它们在 22 章里原本是手抄的，会跟帮助文案漂移（参数增减、退出码段整段缺失）；
/// 这里直接从权威源 `USAGE` 抽取，改帮助文案重跑生成器即同步。
struct UsageSections {
    cli: String,
    env: String,
    exit: String,
}

/// 读 `crates/lx/src/main.rs` 并抽出 `const USAGE` 里的三段。
fn collect_usage_sections() -> Result<UsageSections, String> {
    let src = read_text("crates/lx/src/main.rs")?;
    parse_usage_sections(&src)
}

/// 纯函数版：从 main.rs 源码文本里定位 `const USAGE` 字符串，按锚点切三段。
/// 单测直接喂字符串，不依赖 CWD / 文件。锚点用整行 trim 后精确匹配，
/// 段内行原样保留（USAGE 这三段是纯文本、无转义续行）。
fn parse_usage_sections(src: &str) -> Result<UsageSections, String> {
    let marker = "const USAGE: &str = \"";
    let start = src
        .find(marker)
        .ok_or("main.rs 里找不到 `const USAGE: &str`")?
        + marker.len();
    let rest = &src[start..];
    let end = rest.find("\n\";").ok_or("USAGE 字符串没找到结尾 `\";`")?;
    let usage = &rest[..end];

    fn between(usage: &str, from: &str, to: &str) -> Result<String, String> {
        let lines: Vec<&str> = usage.lines().collect();
        let a = lines
            .iter()
            .position(|l| l.trim() == from)
            .ok_or_else(|| format!("USAGE 里找不到锚点 `{from}`"))?;
        let b = lines
            .iter()
            .skip(a + 1)
            .position(|l| l.trim() == to)
            .map(|p| p + a + 1)
            .ok_or_else(|| format!("USAGE 里找不到锚点 `{to}`"))?;
        // 去掉首尾空行，再剥掉所有非空行的最小公共前导空格（dedent）。
        // 直接用 trim 整块会吃掉首行缩进、导致首行顶格而后续行带缩进，排版不齐。
        let body = &lines[a + 1..b];
        let first = body
            .iter()
            .position(|l| !l.trim().is_empty())
            .unwrap_or(body.len());
        let last = body
            .iter()
            .rposition(|l| !l.trim().is_empty())
            .map(|p| p + 1)
            .unwrap_or(first);
        let kept = &body[first..last];
        let indent = kept
            .iter()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.len() - l.trim_start().len())
            .min()
            .unwrap_or(0);
        Ok(kept
            .iter()
            .map(|l| {
                if l.trim().is_empty() {
                    ""
                } else {
                    &l[indent..]
                }
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }

    let cli = between(usage, "子命令：", "环境变量：")?;
    let env = between(usage, "环境变量：", "退出码：")?;
    let exit = between(usage, "退出码：", "示例：")?;
    if cli.is_empty() || env.is_empty() || exit.is_empty() {
        return Err("USAGE 的 CLI/环境变量/退出码某段为空，格式可能变了".into());
    }
    Ok(UsageSections { cli, env, exit })
}

fn render(
    entries: &[(String, Vec<(String, Vec<MethodEntry>)>)],
    drift: &[String],
    diag: &[DiagGroup],
    usage: &UsageSections,
) -> String {
    let mut md = String::new();
    // 模板占位符：{{CORE_API}} / {{BUILTIN_GLOBALS}} / {{BUILTIN_METHODS}} /
    // {{DIAGNOSTICS}} / {{CLI}} / {{ENV_VARS}} / {{EXIT_CODES}} / {{DRIFT}}
    let mut body = template().to_string();

    // 内建全局函数表
    let mut g = String::from("| 函数 | 说明 |\n| --- | --- |\n");
    for r in BUILTIN_GLOBALS {
        g.push_str(&format!("| `{}` | {} |\n", r.sig, r.doc));
    }
    body = body.replace("{{BUILTIN_GLOBALS}}", g.trim_end());

    let mut m = String::from("| 方法 | 说明 |\n| --- | --- |\n");
    for r in BUILTIN_METHODS {
        m.push_str(&format!("| `{}` | {} |\n", r.sig, r.doc));
    }
    body = body.replace("{{BUILTIN_METHODS}}", m.trim_end());

    // core 标准库：按文件分节，每个 impl 块一张表
    let mut c = String::new();
    for (file, groups) in entries {
        c.push_str(&format!("#### `core/{file}.lx`\n\n"));
        for (target, methods) in groups {
            c.push_str(&format!("`{target}`\n\n"));
            if target == "顶层函数" {
                c.push_str("| 函数 | 说明 |\n| --- | --- |\n");
            } else {
                c.push_str("| 方法 | 说明 |\n| --- | --- |\n");
            }
            for e in methods {
                let doc = e.doc.replace('|', "\\|").replace('\n', " ");
                if doc.is_empty() {
                    c.push_str(&format!("| `{}` | — |\n", e.sig));
                } else {
                    c.push_str(&format!("| `{}` | {} |\n", e.sig, doc));
                }
            }
            c.push('\n');
        }
    }
    body = body.replace("{{CORE_API}}", c.trim_end());

    // 诊断码表：从 SPEC §17 + 21.appendix §21.9 自动抽取，按组输出 text 块
    let mut dg = String::new();
    for (i, group) in diag.iter().enumerate() {
        if i > 0 {
            dg.push('\n');
        }
        dg.push_str(&format!("### {}\n\n```text\n", group.title));
        for (code, desc) in &group.rows {
            dg.push_str(&format!("{code}  {desc}\n"));
        }
        dg.push_str("```\n");
    }
    body = body.replace("{{DIAGNOSTICS}}", dg.trim_end());

    // CLI / 环境变量 / 退出码三段：整段原样搬 USAGE 的对应块
    body = body.replace("{{CLI}}", &format!("```text\n{}\n```", usage.cli));
    body = body.replace("{{ENV_VARS}}", &format!("```text\n{}\n```", usage.env));
    body = body.replace("{{EXIT_CODES}}", &format!("```text\n{}\n```", usage.exit));

    let d = if drift.is_empty() {
        "（无）".to_string()
    } else {
        drift
            .iter()
            .map(|x| format!("- {x}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    body = body.replace("{{DRIFT}}", &d);

    md.push_str(&body);
    md
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sig_method_renders_self_and_generics() {
        let src = "impl<T: Ord> Vec<T> { fn get(&self, i: i64): (&T)? { None } }";
        let mut diags = Vec::new();
        let toks = lexer::lex(src, &mut diags);
        let p = parser::parse_program(&toks, &mut diags);
        assert_eq!(diagnostics::error_count(&diags), 0);
        if let Item::Impl(imp) = &p.items[0] {
            assert_eq!(impl_head(imp), "impl<T: Ord> Vec<T>");
            assert_eq!(sig_method(&imp.methods[0]), "fn get(&self, i: i64): (&T)?");
        } else {
            panic!("应是 impl 块");
        }
    }

    #[test]
    fn first_diff_reports_line_and_both_sides() {
        assert_eq!(first_diff("a\nb\n", "a\nb\n"), None);
        let (line, want, got) = first_diff("a\nb\n", "a\nc\n").expect("应当有差异");
        assert_eq!(line, 2);
        assert_eq!((want.as_str(), got.as_str()), ("c", "b"));
        // 行数不等时，缺的一侧报占位
        let (line, want, got) = first_diff("a\n", "a\nb\n").expect("应当有差异");
        assert_eq!(line, 2);
        assert_eq!((want.as_str(), got.as_str()), ("b", "<缺行>"));
    }

    /// Windows 的 CRLF checkout：行尾必须归一，否则词法偏移与 `lines()` 错位，
    /// 文档注释会抓到上一行（`core/char.lx` 的说明全变 `—`）。
    #[test]
    fn read_text_normalizes_crlf() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("lx_refgen_crlf_{}.txt", std::process::id()));
        std::fs::write(&path, "a\r\nb\r\n").expect("写临时文件失败");
        let got = read_text(&path.to_string_lossy()).expect("读临时文件失败");
        let _ = std::fs::remove_file(&path);
        assert_eq!(got, "a\nb\n");
        assert!(!got.contains('\r'));
    }

    #[test]
    fn method_doc_accepts_plain_and_doc_comments() {
        let lines = vec![
            "impl str {",
            "    // 普通注释也算说明",
            "    fn a(&self) {}",
            "    /// 文档注释",
            "    fn b(&self) {}",
            "}",
        ];
        assert_eq!(method_doc(&lines, 0), ""); // impl 行本身无关
        // a 的 span 用第 3 行偏移近似：直接按行测注释抓取逻辑
        let src = lines.join("\n");
        let pos_a = src.find("fn a").unwrap();
        let pos_b = src.find("fn b").unwrap();
        assert_eq!(method_doc(&lines, pos_a), "普通注释也算说明");
        assert_eq!(method_doc(&lines, pos_b), "文档注释");
    }

    #[test]
    fn template_has_all_placeholders() {
        assert!(template().contains("{{CORE_API}}"));
        assert!(template().contains("{{BUILTIN_GLOBALS}}"));
        assert!(template().contains("{{BUILTIN_METHODS}}"));
        assert!(template().contains("{{DIAGNOSTICS}}"));
        assert!(template().contains("{{CLI}}"));
        assert!(template().contains("{{ENV_VARS}}"));
        assert!(template().contains("{{EXIT_CODES}}"));
        assert!(template().contains("{{DRIFT}}"));
    }

    /// 从 USAGE 源码文本按锚点切 CLI / 环境变量 / 退出码三段。
    #[test]
    fn parse_usage_sections_splits_three_blocks() {
        let src = "const USAGE: &str = \"\\\n\
前缀说明\n\n子命令：\n  check xxx\n  run yyy\n\n  --help  帮助\n\n环境变量：\n  CC  编译器\n  LX_GC_ON  GC\n\n退出码：\n  0  成功\n  1  失败\n\n示例：\n  lx run a\n\";\n";
        let u = parse_usage_sections(src).expect("应能抽三段");
        assert!(u.cli.contains("check xxx"));
        assert!(u.cli.contains("--help"), "--help 归 CLI 段");
        assert!(!u.cli.contains("CC"), "环境变量不混进 CLI 段");
        assert!(u.env.contains("LX_GC_ON"));
        assert!(!u.env.contains("成功"), "退出码不混进环境变量段");
        assert!(u.exit.contains("0  成功"));
        assert!(!u.exit.contains("lx run a"), "示例段不混进来");
    }

    #[test]
    fn parse_usage_sections_errors_on_missing_anchor() {
        let src = "const USAGE: &str = \"子命令：\n  check\n\";\n";
        assert!(
            parse_usage_sections(src).is_err(),
            "缺锚点应报错而非静默出空段"
        );
    }

    #[test]
    fn split_diag_line_parses_code_and_desc() {
        assert_eq!(
            split_diag_line("LX0274  `mod NAME;` 已删除"),
            Some(("LX0274".into(), "`mod NAME;` 已删除".into()))
        );
        assert_eq!(
            split_diag_line("E0210  drop 内不得 spawn"),
            Some(("E0210".into(), "drop 内不得 spawn".into()))
        );
        assert_eq!(split_diag_line("不是码"), None);
        assert_eq!(split_diag_line("W0101"), None); // 没说明
    }

    /// 从 SPEC §17 表格 + appendix §21.9 文本块抽码：SPEC 的 LX 带章节、
    /// 只在 appendix 的模块码（LX0274）与 E/W 系列都要抽到，且按码排序。
    #[test]
    fn parse_diagnostics_merges_sources() {
        let spec = "# 17. 附录 B：诊断码表\n
x \n| 码 | 含义 | 章节 |\n|---|---|---|\n\
| LX0201 | 使用已移动的值 | §5.1 第 4 条 |\n\
| LX0270 | 找不到模块文件 | §10 |\n";
        let appendix = "## 21.9 常用错误码\n\n```text\n\
LX0201  使用已移动的值\n\
LX0270  模块文件不存在\n\
LX0274  `mod NAME;` 已删除\n";
        let groups = parse_diagnostics(spec, appendix).expect("应能抽取");
        assert_eq!(groups.len(), 3);
        let lx = &groups[0].rows;
        assert_eq!(lx.len(), 3, "SPEC 两条 + appendix 独有的一条，去重后共三条");
        assert!(
            lx.iter().any(|(c, d)| c == "LX0201" && d.contains("§5.1")),
            "SPEC 码要带章节列"
        );
        assert!(
            lx.iter()
                .any(|(c, d)| c == "LX0274" && d.contains("已删除")),
            "只在 appendix 的模块码要补进来，用 appendix 的措辞"
        );
        let codes: Vec<&str> = lx.iter().map(|(c, _)| c.as_str()).collect();
        let mut sorted = codes.clone();
        sorted.sort();
        assert_eq!(codes, sorted, "按码排序");
    }

    /// E/W 系列从 appendix 的 text 块抽取。
    #[test]
    fn parse_diagnostics_reads_e_and_w() {
        let spec = "# 17. 附录 B：诊断码表\n\n| 码 | 含义 | 章节 |\n|---|---|---|\n\
| LX0201 | 已移动的值 | §5.1 |\n";
        let appendix = "## 21.9 常用错误码\n\n```text\n\
LX0201  已移动的值\n\
E0210  drop 内不得 spawn\n\
E0520  async 里别调 blocking fn\n\
W0101  MustClose 没 close\n\
```\n\n## 21.10 不要写\n";
        let groups = parse_diagnostics(spec, appendix).expect("应能抽取");
        assert!(groups[1].rows.iter().any(|(c, _)| c == "E0520"));
        assert!(groups[2].rows.iter().any(|(c, _)| c == "W0101"));
        // §21.10 之后的内容不该混进来
        assert_eq!(groups[1].rows.len(), 2);
        assert_eq!(groups[2].rows.len(), 1);
    }

    /// 防止生成结果里残留占位符（生成成功应全部替换掉）。
    #[test]
    fn render_replaces_all_placeholders() {
        let usage = UsageSections {
            cli: "check".into(),
            env: "CC".into(),
            exit: "0 成功".into(),
        };
        let md = render(&[], &[], &[], &usage);
        assert!(!md.contains("{{"), "生成结果残留占位符：{md}");
    }
}
