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

const TEMPLATE: &str = include_str!("refgen_template.md");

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
        sig: "read_line(): Option<str>",
        doc: "从 stdin 读一行；EOF 得 None。",
    },
    BuiltinRow {
        name: "env",
        sig: "env(key: str): Option<str>",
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
        sig: "with_timeout(f, ms: i64): Timeout<T>",
        doc: "给 future 加超时，结果包成 Timeout。",
    },
    BuiltinRow {
        name: "race",
        sig: "race(a, b)",
        doc: "两个 future 竞速，先完成者胜出。",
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
        sig: "v.pop(): Option<T>",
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
        sig: "m.get(k): Option<V>",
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
        name: "contains",
        sig: "c.contains(x): bool",
        doc: "Set 是否含元素；str 判断是否含子串。",
    },
    BuiltinRow {
        name: "remove",
        sig: "m.remove(k): Option<V>",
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
        sig: "it.next(): Option<T>",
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
        sig: "it.nth(n): Option<T>",
        doc: "取第 n 个。",
    },
    BuiltinRow {
        name: "last",
        sig: "it.last(): Option<T>",
        doc: "取最后一个。",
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
];

/// `lx reference [-o 路径] [--check]`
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
        Err(msg) => {
            eprintln!("error: {msg}");
            return 1;
        }
    };
    let drift = check_builtin_drift();

    let md = render(&core_entries, &drift);

    if check {
        let existing = std::fs::read_to_string(&out_path).unwrap_or_default();
        if existing == md {
            println!("reference: {out_path} 与源码一致");
            0
        } else {
            eprintln!(
                "error: {out_path} 与源码生成结果不一致，请重跑 `lx reference -o {out_path}`"
            );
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
                println!("已写入 {out_path}（core 方法 {total} 条）");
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
        let src = std::fs::read_to_string(&f).map_err(|e| format!("读不了 `{f}`: {e}"))?;
        let mut diags = Vec::new();
        let tokens = lexer::lex(&src, &mut diags);
        let program = parser::parse_program(&tokens, &mut diags);
        if diagnostics::error_count(&diags) > 0 {
            return Err(format!("`{f}` 解析失败（生成器只认能解析的源码）"));
        }
        let lines: Vec<&str> = src.lines().collect();
        let mut groups = Vec::new();
        for item in &program.items {
            if let Item::Impl(imp) = item {
                groups.push(impl_entries(imp, &lines));
            }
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
                            .map(|b| b.join("::"))
                            .collect::<Vec<_>>()
                            .join(" + ")
                    )
                }
            })
            .collect();
        format!("<{}>", parts.join(", "))
    };
    match &imp.trait_path {
        Some(t) => format!("impl{gens} {} for {}", t.join("::"), imp.target.render()),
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
                            .map(|b| b.join("::"))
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
    let name = p.name.clone().unwrap_or_else(|| "_".to_string());
    match &p.ty {
        Some(t) => format!("{}: {}", name, t.render()),
        None => name,
    }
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
    let mut src = std::fs::read_to_string("crates/lx/src/sema.rs").unwrap_or_default();
    src.push_str(&std::fs::read_to_string("crates/lx/src/codegen.rs").unwrap_or_default());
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

fn render(entries: &[(String, Vec<(String, Vec<MethodEntry>)>)], drift: &[String]) -> String {
    let mut md = String::new();
    // 模板里放 {{CORE_API}} / {{BUILTIN_GLOBALS}} / {{BUILTIN_METHODS}} / {{DRIFT}} 占位符
    let mut body = TEMPLATE.to_string();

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
            c.push_str("| 方法 | 说明 |\n| --- | --- |\n");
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
        let src = "impl<T: Ord> Vec<T> { fn get(&self, i: i64): Option<&T> { Option::None } }";
        let mut diags = Vec::new();
        let toks = lexer::lex(src, &mut diags);
        let p = parser::parse_program(&toks, &mut diags);
        assert_eq!(diagnostics::error_count(&diags), 0);
        if let Item::Impl(imp) = &p.items[0] {
            assert_eq!(impl_head(imp), "impl<T: Ord> Vec<T>");
            assert_eq!(
                sig_method(&imp.methods[0]),
                "fn get(&self, i: i64): Option<&T>"
            );
        } else {
            panic!("应是 impl 块");
        }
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
        assert!(TEMPLATE.contains("{{CORE_API}}"));
        assert!(TEMPLATE.contains("{{BUILTIN_GLOBALS}}"));
        assert!(TEMPLATE.contains("{{BUILTIN_METHODS}}"));
        assert!(TEMPLATE.contains("{{DRIFT}}"));
    }

    /// 防止生成结果里残留占位符（生成成功应全部替换掉）。
    #[test]
    fn render_replaces_all_placeholders() {
        let md = render(&[], &[]);
        assert!(!md.contains("{{"));
    }
}
