//! B 项 Phase 1：非 split 生成 C 的程序段可达性死代码裁剪。
//!
//! 生成器在 `/*@runtime-end*/` 之前输出跨程序稳定的运行库段，之后是程序段
//! （标准库/core 模块、用户函数、helper、类型与静态表）。程序段里绝大多数函数
//! 在单次构建时不可达，这里按标识符引用从入口求可达闭包，只删除不可达的
//! `static` 函数定义及对应顶层原型；运行库段、类型声明、静态数据表与可达函数
//! 原文逐字节保留。
//!
//! 保守与回退：函数名表重名、没有 `main`、花括号/注释/字面量扫描失败时返回
//! `None`（调用方保持原文，fail-open）；非 `static` 函数、带 `__attribute__` 的
//! 函数、运行库段与所有顶层非函数声明引用的函数都作为根；标识符扫描不剔除
//! 字符串与注释，只会多保留不会误删。开关 `LX_NO_DEADCODE_TRIM=1` 关闭。

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};

const RUNTIME_END: &str = "/*@runtime-end*/";

/// 有 `.lxpkg` 依赖时临时关闭整单元淘汰：预编译对象可能引用消费方没有直接
/// 用到的 core 符号，需要保留全部生成单元让链接器解析。
static FORCE_DISABLED: AtomicUsize = AtomicUsize::new(0);

/// RAII 守卫：作用域内强制关闭 DCE 裁剪（可嵌套计数）。
pub struct DisableTrimGuard;

impl DisableTrimGuard {
    pub fn new() -> Self {
        FORCE_DISABLED.fetch_add(1, Ordering::Relaxed);
        DisableTrimGuard
    }
}

impl Drop for DisableTrimGuard {
    fn drop(&mut self) {
        FORCE_DISABLED.fetch_sub(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
thread_local! {
    /// 单元测试里 `generate()` 的形态断言针对裁剪前的完整 C（裁剪本身由本模块
    /// 单测与 `tests/deadcode_trim.rs` 集成测试覆盖）。测试线程默认不裁剪，避免
    /// 并行单测共享进程环境变量来关开关。
    static TEST_TRIM_DISABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// 裁剪是否启用：`LX_NO_DEADCODE_TRIM` 设真值（非空且不是 0/false/no）时关闭。
pub fn trim_enabled() -> bool {
    if FORCE_DISABLED.load(Ordering::Relaxed) > 0 {
        return false;
    }
    #[cfg(test)]
    if TEST_TRIM_DISABLED.with(|off| off.get()) {
        return false;
    }
    match std::env::var("LX_NO_DEADCODE_TRIM") {
        Ok(v) => matches!(v.trim(), "" | "0" | "false" | "FALSE" | "no"),
        Err(_) => true,
    }
}

/// 对整份生成 C 裁剪程序段的不可达 `static` 函数与原型。
///
/// 返回 `Some(裁剪后文本)`；找不到 `/*@runtime-end*/`、没有 `main`、函数名重名
/// 或扫描异常（不配平/未闭合注释或字面量）时返回 `None`，调用方保持原文。
pub fn trim_program(text: &str) -> Option<String> {
    let marker = text.find(RUNTIME_END)?;
    let prog_start = marker + RUNTIME_END.len();
    let segments = parse_segments(text, prog_start)?;
    let mut func_by_name: HashMap<&str, usize> = HashMap::new();
    for (idx, seg) in segments.iter().enumerate() {
        if let SegKind::Func { name } = &seg.kind {
            if func_by_name.insert(name.as_str(), idx).is_some() {
                // 同名定义（如 static 与 extern 同名）：不确定删哪个，原样返回
                return None;
            }
        }
    }
    let main_name = "main";
    let main_idx = *func_by_name.get(main_name)?;

    let mut reachable: HashSet<usize> = HashSet::new();
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mark = |idx: usize, reachable: &mut HashSet<usize>, queue: &mut VecDeque<usize>| {
        if reachable.insert(idx) {
            queue.push_back(idx);
        }
    };
    mark(main_idx, &mut reachable, &mut queue);

    // 运行库段可能引用程序段函数（跨程序稳定，因此实际很少）；保守当根。
    let mut roots: Vec<&str> = Vec::new();
    collect_idents(&text[..prog_start], &mut roots);
    for name in roots {
        if let Some(&idx) = func_by_name.get(name) {
            mark(idx, &mut reachable, &mut queue);
        }
    }

    // 非 static 函数（ABI/导出保护）、带 __attribute__ 的函数，以及所有顶层
    // 非函数声明（静态表/初始化器等）文本中引用到的函数都作为根。原型不扫描：
    // 否则所有原型里的名字都会成为根，什么都删不掉。
    for (idx, seg) in segments.iter().enumerate() {
        let raw = &text[seg.start..seg.end];
        match &seg.kind {
            SegKind::Func { .. } => {
                if !starts_with_word(raw, "static") || raw.contains("__attribute__") {
                    mark(idx, &mut reachable, &mut queue);
                }
            }
            SegKind::Decl => {
                let mut idents = Vec::new();
                collect_idents(raw, &mut idents);
                for name in idents {
                    if let Some(&fi) = func_by_name.get(name) {
                        mark(fi, &mut reachable, &mut queue);
                    }
                }
            }
            SegKind::Proto { .. } => {}
        }
    }

    // 工作队列求可达闭包：扫描可达函数全文里的标识符（不剔字符串/注释，保守）。
    while let Some(idx) = queue.pop_front() {
        let seg = &segments[idx];
        let raw = &text[seg.start..seg.end];
        let mut idents = Vec::new();
        collect_idents(raw, &mut idents);
        for name in idents {
            if let Some(&fi) = func_by_name.get(name) {
                if !reachable.contains(&fi) {
                    mark(fi, &mut reachable, &mut queue);
                }
            }
        }
    }

    let mut deleted_names: HashSet<&str> = HashSet::new();
    for (idx, seg) in segments.iter().enumerate() {
        if let SegKind::Func { name } = &seg.kind {
            if !reachable.contains(&idx) {
                deleted_names.insert(name.as_str());
            }
        }
    }

    let mut deletions: Vec<(usize, usize)> = Vec::new();
    for (idx, seg) in segments.iter().enumerate() {
        let remove = match &seg.kind {
            SegKind::Func { .. } => !reachable.contains(&idx),
            SegKind::Proto { name } => deleted_names.contains(name.as_str()),
            SegKind::Decl => false,
        };
        if remove {
            deletions.push((seg.start, extend_newline(text, seg.end)));
        }
    }
    if deletions.is_empty() {
        return Some(text.to_string());
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for (start, end) in deletions {
        out.push_str(&text[last..start]);
        last = end;
    }
    out.push_str(&text[last..]);
    Some(out)
}

/// 删除范围延伸过紧随其后的一个换行（函数/原型各占整行，避免留下空壳行）。
fn extend_newline(text: &str, end: usize) -> usize {
    let b = text.as_bytes();
    if end < b.len() && b[end] == b'\n' {
        end + 1
    } else if end + 1 < b.len() && b[end] == b'\r' && b[end + 1] == b'\n' {
        end + 2
    } else {
        end
    }
}

fn starts_with_word(raw: &str, word: &str) -> bool {
    match raw.strip_prefix(word) {
        Some(rest) => rest.is_empty() || rest.as_bytes()[0].is_ascii_whitespace(),
        None => false,
    }
}

/// `trim_split_units` 顶层非函数声明里提取出的定义名。
enum DeclName {
    /// 不是对外可见变量定义的声明（预处理行、typedef、static/extern 声明等）。
    Ignore,
    /// 对外可见变量定义的名字。
    Name(String),
    /// 形状不认识的声明：保守把所属单元当根（整个单元保留），不阻断其它单元淘汰。
    Unknown,
}

/// `[:x]` 数组后缀（生成器产物只出 `[]` / `[N]`；复杂下标一律按 Unknown 保守处理）。
fn strip_array_suffix(mut decl: &str) -> Option<&str> {
    loop {
        let d = decl.trim_end();
        if !d.ends_with(']') {
            return Some(d);
        }
        let open = d.rfind('[')?;
        let inside = &d[open + 1..d.len() - 1];
        if !inside
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_whitespace())
        {
            return None;
        }
        decl = &d[..open];
    }
}

/// 顶层 `Decl` 段里的对外变量定义名（split 整单元淘汰用）。
///
/// `typedef`/`static`/`extern`/预处理行与空声明不是定义；初始化器在第一个 `=` 处切掉，
/// 数组后缀与指针后缀按末尾标识符取名；带 `(`/`{`/`,` 等复杂声明形状返回 `Unknown`
/// （调用方把所属单元整体当根，避免误删）。
fn external_decl_name(raw: &str) -> DeclName {
    let code = strip_comments(raw);
    let t = code.trim();
    if t.is_empty() || t == ";" || t.starts_with('#') {
        return DeclName::Ignore;
    }
    if starts_with_word(t, "typedef")
        || starts_with_word(t, "static")
        || starts_with_word(t, "extern")
    {
        return DeclName::Ignore;
    }
    let Some(body) = t.strip_suffix(';') else {
        return DeclName::Unknown;
    };
    let body = body.trim_end();
    let decl = match body.find('=') {
        Some(i) => body[..i].trim_end(),
        None => body,
    };
    let Some(decl) = strip_array_suffix(decl) else {
        return DeclName::Unknown;
    };
    if decl.contains('(')
        || decl.contains(')')
        || decl.contains('{')
        || decl.contains('}')
        || decl.contains(',')
    {
        return DeclName::Unknown;
    }
    let name_start = decl
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map(|p| p + 1)
        .unwrap_or(0);
    let name = &decl[name_start..];
    let Some(first) = name.bytes().next() else {
        return DeclName::Unknown;
    };
    if !(first.is_ascii_alphabetic() || first == b'_')
        || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        || is_keyword(name)
    {
        return DeclName::Unknown;
    }
    if decl[..name_start].trim().is_empty() {
        return DeclName::Unknown;
    }
    DeclName::Name(name.to_string())
}

/// 函数文本里是否带「必须保留该单元」的 `__attribute__`。
///
/// 生成器每个单元都有 `static inline __attribute__((always_inline))` 辅助函数，
/// `unused` 也只是编译提示，都不产生外部可见符号或构造期副作用；其余属性
/// （如 `used`/`constructor`/`section`）保守把整单元当根。
fn has_root_attribute(raw: &str) -> bool {
    let mut rest = raw;
    while let Some(i) = rest.find("__attribute__") {
        let after = &rest[i + "__attribute__".len()..];
        let Some(open) = after.find('(') else {
            return true;
        };
        let bytes = after.as_bytes();
        let mut depth = 0i32;
        let mut end = None;
        for (j, &c) in bytes.iter().enumerate().skip(open) {
            if c == b'(' {
                depth += 1;
            } else if c == b')' {
                depth -= 1;
                if depth == 0 {
                    end = Some(j + 1);
                    break;
                }
            }
        }
        let Some(end) = end else {
            return true;
        };
        let attr = &after[open..end];
        if attr != "((always_inline))" && attr != "((unused))" {
            return true;
        }
        rest = &after[end..];
    }
    false
}

/// Phase 2：split 模式整单元淘汰。
///
/// `units` 是 `(单元键, 单元 .c 文本)`（按输出顺序）；`root_texts` 是始终参与的公共
/// 文本（公共头、运行库头与 `.c`）。对每个单元解析顶层定义（非 `static` 函数与对外
/// 变量定义）并收集全文标识符（不剔字符串/注释，保守当引用），以 `main` 所在单元、
/// 根单元（键 `""`，承载站点表）、带 `__attribute__` 的单元、形状不认识的声明所在
/// 单元以及 `root_texts` 提到的符号所属单元为根求单元级可达闭包。
///
/// 返回与 `units` 等长的保留掩码；找不到 `main` 定义、任一单元扫描失败（注释/字面量
/// 未闭合或花括号不配平）时返回 `None`（调用方保留全部单元，fail-open）。被保留的
/// 单元文本不做任何修改，跨程序 `.o` 缓存继续复用。
pub fn trim_split_units(units: &[(String, String)], root_texts: &[&str]) -> Option<Vec<bool>> {
    let mut owner: HashMap<String, Vec<usize>> = HashMap::new();
    let mut refs: Vec<Vec<&str>> = Vec::with_capacity(units.len());
    let mut roots: Vec<usize> = Vec::new();
    let mut main_units: Vec<usize> = Vec::new();
    let mut always_keep = vec![false; units.len()];
    for (ui, (key, text)) in units.iter().enumerate() {
        let segments = parse_segments(text, 0)?;
        for seg in &segments {
            let raw = &text[seg.start..seg.end];
            match &seg.kind {
                SegKind::Func { name } => {
                    if has_root_attribute(raw) {
                        always_keep[ui] = true;
                    }
                    if !starts_with_word(raw, "static") {
                        owner.entry(name.clone()).or_default().push(ui);
                        if name == "main" {
                            main_units.push(ui);
                        }
                    }
                }
                SegKind::Decl => match external_decl_name(raw) {
                    DeclName::Ignore => {}
                    DeclName::Name(name) => owner.entry(name).or_default().push(ui),
                    DeclName::Unknown => always_keep[ui] = true,
                },
                SegKind::Proto { .. } => {}
            }
        }
        let mut idents = Vec::new();
        collect_idents(text, &mut idents);
        refs.push(idents);
        if key.is_empty() {
            // 根单元承载站点表 `lx_sites`，始终保留
            roots.push(ui);
        }
    }
    if main_units.is_empty() {
        return None;
    }
    roots.extend(main_units);
    roots.extend(
        always_keep
            .iter()
            .enumerate()
            .filter_map(|(i, &k)| k.then_some(i)),
    );
    for text in root_texts {
        let mut idents = Vec::new();
        collect_idents(text, &mut idents);
        for name in idents {
            if let Some(owners) = owner.get(name) {
                roots.extend(owners.iter().copied());
            }
        }
    }
    let mut keep = vec![false; units.len()];
    let mut queue: VecDeque<usize> = VecDeque::new();
    for root in roots {
        if !keep[root] {
            keep[root] = true;
            queue.push_back(root);
        }
    }
    while let Some(ui) = queue.pop_front() {
        for name in &refs[ui] {
            if let Some(owners) = owner.get(*name) {
                for &owner_ui in owners {
                    if !keep[owner_ui] {
                        keep[owner_ui] = true;
                        queue.push_back(owner_ui);
                    }
                }
            }
        }
    }
    Some(keep)
}

fn is_keyword(name: &str) -> bool {
    matches!(
        name,
        "if" | "for"
            | "while"
            | "switch"
            | "else"
            | "do"
            | "return"
            | "sizeof"
            | "struct"
            | "union"
            | "enum"
            | "typedef"
            | "goto"
            | "break"
            | "continue"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SegKind {
    Func { name: String },
    Proto { name: String },
    Decl,
}

#[derive(Debug)]
struct Segment {
    start: usize,
    end: usize,
    kind: SegKind,
}

/// 把程序段切成顶层构造。只识别生成器会产出的形态；任何异常都返回 `None`。
fn parse_segments(text: &str, prog_start: usize) -> Option<Vec<Segment>> {
    let b = text.as_bytes();
    let len = b.len();
    let mut out = Vec::new();
    let mut pos = prog_start;
    loop {
        let start = skip_trivia(b, pos)?;
        if start >= len {
            break;
        }
        if b[start] == b'#' {
            // 预处理行整行（含 `\` 续行）当普通声明保留
            let mut i = start;
            loop {
                while i < len && b[i] != b'\n' {
                    i += 1;
                }
                if i >= len {
                    return Some(out_plus(
                        out,
                        Segment {
                            start,
                            end: len,
                            kind: SegKind::Decl,
                        },
                    ));
                }
                let mut back = i;
                if back > start && b[back - 1] == b'\r' {
                    back -= 1;
                }
                let escaped = back > start && b[back - 1] == b'\\';
                i += 1;
                if !escaped {
                    break;
                }
            }
            out.push(Segment {
                start,
                end: i,
                kind: SegKind::Decl,
            });
            pos = i;
            continue;
        }
        let (end, kind) = scan_segment(text, start)?;
        out.push(Segment { start, end, kind });
        pos = end;
    }
    Some(out)
}

fn out_plus(mut out: Vec<Segment>, seg: Segment) -> Vec<Segment> {
    out.push(seg);
    out
}

/// 跳过空白与注释（未闭合块注释 → `None`）。
fn skip_trivia(b: &[u8], mut i: usize) -> Option<usize> {
    let len = b.len();
    loop {
        while i < len && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i + 1 < len && b[i] == b'/' && b[i + 1] == b'/' {
            while i < len && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < len && b[i] == b'/' && b[i + 1] == b'*' {
            i += 2;
            loop {
                if i + 1 >= len {
                    return None;
                }
                if b[i] == b'*' && b[i + 1] == b'/' {
                    i += 2;
                    break;
                }
                i += 1;
            }
            continue;
        }
        return Some(i);
    }
}

/// 扫一个顶层构造，返回 `(结束偏移, 类别)`。
fn scan_segment(text: &str, start: usize) -> Option<(usize, SegKind)> {
    let b = text.as_bytes();
    let len = b.len();
    let mut i = start;
    let mut depth = 0i32;
    let mut kind: Option<SegKind> = None;
    while i < len {
        let c = b[i];
        if c == b'/' && i + 1 < len && b[i + 1] == b'/' {
            i += 2;
            while i < len && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && i + 1 < len && b[i + 1] == b'*' {
            i += 2;
            loop {
                if i + 1 >= len {
                    return None;
                }
                if b[i] == b'*' && b[i + 1] == b'/' {
                    i += 2;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if c == b'"' || c == b'\'' {
            i = skip_literal(b, i)?;
            continue;
        }
        match c {
            b'{' => {
                if depth == 0 && kind.is_none() {
                    kind = Some(classify_definition(&text[start..i]));
                }
                depth += 1;
                i += 1;
            }
            b'}' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                i += 1;
                if depth == 0 {
                    if matches!(kind, Some(SegKind::Func { .. })) {
                        return Some((i, kind.take().unwrap()));
                    }
                }
            }
            b';' if depth == 0 => {
                i += 1;
                let k = match kind.take() {
                    Some(k) => k,
                    None => match prototype_name(&text[start..i]) {
                        Some(name) => SegKind::Proto { name },
                        None => SegKind::Decl,
                    },
                };
                return Some((i, k));
            }
            _ => i += 1,
        }
    }
    None
}

/// 跳过字符串/字符字面量（含反斜杠转义），返回结束引号后的偏移。
fn skip_literal(b: &[u8], start: usize) -> Option<usize> {
    let quote = b[start];
    let mut i = start + 1;
    while i < b.len() {
        if b[i] == b'\\' {
            i += 2;
            continue;
        }
        if b[i] == quote {
            return Some(i + 1);
        }
        if b[i] == b'\n' {
            // 普通字面量不允许裸换行；未闭合按扫描失败处理
            return None;
        }
        i += 1;
    }
    None
}

/// 首个顶层 `{` 之前的文本：以 `)` 结尾且能解析出函数名才算函数定义。
fn classify_definition(prefix: &str) -> SegKind {
    let code = strip_comments(prefix);
    match parse_decl_name(code.trim()) {
        Some(name) => SegKind::Func { name },
        None => SegKind::Decl,
    }
}

/// 顶层原型（分号结尾、无函数体）→ 函数名；typedef/函数指针变量/带初始化都返回 None。
fn prototype_name(text: &str) -> Option<String> {
    let code = strip_comments(text);
    let t = code.trim();
    let decl = t.strip_suffix(';')?.trim_end();
    if decl.starts_with("typedef") || decl.contains('{') || decl.contains('=') {
        return None;
    }
    parse_decl_name(decl)
}

/// `ret_type name(params)` → `name`。只认最后一个 `)` 配对的 `(` 前紧邻的标识符，
/// 因此函数指针变量（`int (*fp)(void)`）不会被误认成名为 `int` 的函数。
fn parse_decl_name(decl: &str) -> Option<String> {
    let t = decl.trim();
    if !t.ends_with(')') {
        return None;
    }
    let b = t.as_bytes();
    let mut depth = 0i32;
    let mut open = None;
    for i in (0..b.len()).rev() {
        match b[i] {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    open = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let open = open?;
    let before = t[..open].trim_end();
    let name_start = before
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map(|p| p + 1)
        .unwrap_or(0);
    let name = &before[name_start..];
    let first = *name.as_bytes().first()?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    if !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') || is_keyword(name) {
        return None;
    }
    let pre = before[..name_start].trim();
    if pre.is_empty() {
        return None;
    }
    Some(name.to_string())
}

/// 去掉 C 注释（保留字面量内容），用于函数头/原型判断。
fn strip_comments(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                let quote = b[i];
                out.push(quote as char);
                i += 1;
                while i < b.len() {
                    out.push(b[i] as char);
                    if b[i] == b'\\' {
                        i += 1;
                        if i < b.len() {
                            out.push(b[i] as char);
                        }
                    } else if b[i] == quote {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'/' if i + 1 < b.len() && b[i + 1] == b'/' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < b.len() && b[i + 1] == b'*' => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(b.len());
                out.push(' ');
            }
            c => {
                out.push(c as char);
                i += 1;
            }
        }
    }
    out
}

/// 扫描 ASCII 标识符（不去字符串/注释：保守当引用）。
fn collect_idents<'a>(text: &'a str, out: &mut Vec<&'a str>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(&text[start..i]);
        } else {
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrap(prog: &str) -> String {
        format!("/* runtime */\nstatic void lx_rt_helper(void) {{}}\n/*@runtime-end*/\n{prog}")
    }

    #[test]
    fn trims_dead_functions_and_prototypes() {
        let tail = "static int used(int a);\nstatic int dead(int a);\nint main(void) {\n    return used(1);\n}\nstatic int used(int a) {\n    return a + 1;\n}\nstatic int dead(int a) {\n    return a * 2;\n}\n";
        let out = trim_program(&wrap(tail)).expect("应裁剪");
        assert!(out.contains("/* runtime */"));
        assert!(out.contains("int main(void)"));
        assert!(out.contains("static int used(int a) {"), "{out}");
        assert!(out.contains("static int used(int a);"), "{out}");
        assert!(!out.contains("static int dead(int a);"), "{out}");
        assert!(!out.contains("static int dead(int a) {"), "{out}");
        assert!(!out.contains("a * 2"), "{out}");
        // 运行库段与原文逐字节一致
        let rt = "/* runtime */\nstatic void lx_rt_helper(void) {}\n/*@runtime-end*/\n";
        assert!(out.starts_with(rt));
    }

    #[test]
    fn prototypes_are_not_references_and_multiline_signatures_work() {
        let tail = "static int\nlive(int (*cb)(int)) {\n    return cb(1);\n}\nstatic int dead_a(int a,\n                 int b);\nstatic int dead_a(int a,\n                 int b) {\n    return a + b;\n}\nstatic int dead_b(void) { return 7; }\nint main(void) {\n    return live(0);\n}\n";
        let out = trim_program(&wrap(tail)).expect("应裁剪");
        assert!(out.contains("static int\nlive(int (*cb)(int))"), "{out}");
        assert!(!out.contains("dead_a"), "{out}");
        assert!(!out.contains("dead_b"), "{out}");
        // 原型自身不算引用：dead_b 没有其它引用，必须删掉
        assert!(out.contains("int main(void)"));
    }

    #[test]
    fn static_tables_and_declarations_keep_referenced_functions() {
        let tail = "static int cb(void) { return 1; }\nstatic int (*const tbl[])(void) = { cb };\nstatic int orphan(void) { return 2; }\nstatic int helper(void) { return 3; }\nstatic void (*const unused_tbl[])(void) = { helper };\nint main(void) {\n    return tbl[0]();\n}\n";
        let out = trim_program(&wrap(tail)).expect("应裁剪");
        assert!(out.contains("static int cb(void) {"), "{out}");
        assert!(out.contains("static int helper(void) {"), "{out}");
        assert!(out.contains("unused_tbl"), "{out}");
        assert!(!out.contains("orphan"), "{out}");
    }

    #[test]
    fn non_static_and_attribute_functions_are_roots() {
        let tail = "int exported(int a) {\n    return a;\n}\nstatic int __attribute__((used)) kept(void) { return 1; }\nstatic int dead(void) { return 2; }\nint main(void) { return 0; }\n";
        let out = trim_program(&wrap(tail)).expect("应裁剪");
        assert!(out.contains("int exported(int a)"), "{out}");
        assert!(out.contains("kept(void)"), "{out}");
        assert!(!out.contains("dead"), "{out}");
    }

    #[test]
    fn literals_and_comments_do_not_break_braces_and_stay_conservative() {
        let tail = "static int mentioned(void) { return 1; }\nstatic int dead(void) { return 2; }\nstatic int never_named(void) { return 3; }\nint main(void) {\n    const char *s = \"} {\";\n    /* } mentioned */\n    // dead\n    return s[0];\n}\n";
        let out = trim_program(&wrap(tail)).expect("应裁剪");
        assert!(out.contains("main(void)"));
        // 注释/字符串里提到 mentioned / dead 也保守保留
        assert!(out.contains("mentioned(void)"), "{out}");
        assert!(out.contains("dead(void)"), "{out}");
        // 完全没被提到的函数照常删掉
        assert!(!out.contains("never_named"), "{out}");
    }

    #[test]
    fn fail_open_on_missing_marker_or_main_and_malformed_input() {
        let no_marker = "static int dead(void) { return 1; }\nint main(void) { return 0; }\n";
        assert!(trim_program(no_marker).is_none());

        let no_main = "static int dead(void) { return 1; }\n";
        assert!(trim_program(&wrap(no_main)).is_none());

        let dup = "static int f(void) { return 1; }\nstatic int f(void) { return 2; }\nint main(void) { return 0; }\n";
        assert!(trim_program(&wrap(dup)).is_none());

        let unbalanced = "static int f(void) {\n    return 1;\nint main(void) { return 0; }\n";
        assert!(trim_program(&wrap(unbalanced)).is_none());

        let unterminated_comment =
            "static int f(void) { return 1; }\n/* oops\nint main(void) { return 0; }\n";
        assert!(trim_program(&wrap(unterminated_comment)).is_none());

        let unterminated_string =
            "static int f(void) { return 1; }\nint main(void) { return \"oops; }\n";
        assert!(trim_program(&wrap(unterminated_string)).is_none());
    }

    #[test]
    fn deterministic_and_run_helpers_untouched() {
        let tail = "static lx_str lx_tup_s_to_string(lx_str v) {\n    return v;\n}\nstatic int lx_vec_push_dummy(int a) { return a; }\nstatic int dead_inst_foo(int a) { return a; }\nint main(void) {\n    lx_str s = lx_tup_s_to_string((lx_str){\"x\", 1});\n    lx_consume(lx_vec_push_dummy((int)s.len));\n    return 0;\n}\n";
        let a = trim_program(&wrap(tail)).expect("应裁剪");
        let b = trim_program(&wrap(tail)).expect("应裁剪");
        assert_eq!(a, b);
        assert!(a.contains("lx_tup_s_to_string"));
        assert!(a.contains("lx_vec_push_dummy"));
        assert!(!a.contains("dead_inst_foo"));
        // 运行库里的 lx_rt_helper 保留，只删除程序段的死函数
        assert_eq!(a.matches("lx_rt_helper").count(), 1);
    }

    fn split_unit(key: &str, body: &str) -> (String, String) {
        (key.to_string(), format!("#include \"lx_prog.h\"\n\n{body}"))
    }

    #[test]
    fn split_trim_keeps_reachable_units_and_drops_unused_ones() {
        let units = vec![
            split_unit("entry", "int main(void) { return lx_main(); }\n"),
            split_unit(
                "",
                "int lx_main(void) { return lx_a__used() + lx_glob; }\nint lx_glob = 1;\n",
            ),
            split_unit(
                "a",
                "int lx_a__used(void) { return lx_a__helper(); }\n\
                 static int lx_a__helper(void) { return 1; }\n\
                 int lx_a__dead(void) { return 2; }\n",
            ),
            split_unit("b", "int lx_b__unused(void) { return 3; }\n"),
            split_unit("c", "int lx_c__via_header(void) { return 4; }\n"),
            split_unit("d", "int lx_d__dead(void) { return 5; }\n"),
        ];
        let root_texts = ["int lx_c__via_header(void);\n"];
        let keep = trim_split_units(&units, &root_texts).expect("应能整单元淘汰");
        assert_eq!(keep, vec![true, true, true, false, true, false]);
        assert_eq!(
            trim_split_units(&units, &root_texts).expect("应能整单元淘汰"),
            keep
        );
    }

    #[test]
    fn split_trim_external_globals_and_attributes_keep_units() {
        let units = vec![
            split_unit("entry", "int main(void) { return lx_read_glob(); }\n"),
            split_unit(
                "",
                "int lx_read_glob(void) { return lx_shared_g + lx_tbl[0]; }\n",
            ),
            split_unit("g", "int lx_shared_g = 7;\n"),
            split_unit("tbl", "const int lx_tbl[] = { 1, 2 };\n"),
            split_unit(
                "attr",
                "int __attribute__((used)) lx_ctor(void) { return 0; }\n",
            ),
            split_unit("fp", "int (*lx_fp)(void) = 0;\n"),
            split_unit(
                "inline",
                "static inline __attribute__((always_inline)) void lx_inline_h(void) {}\n\
                 int lx_inline_unused(void) { return 0; }\n",
            ),
            split_unit("dead", "static int lx_internal = 1;\n"),
        ];
        let keep = trim_split_units(&units, &[]).expect("应能整单元淘汰");
        assert_eq!(keep, vec![true, true, true, true, true, true, false, false]);
    }

    #[test]
    fn split_trim_ignores_prototypes_and_internal_definitions() {
        let units = vec![
            split_unit("entry", "int main(void) { return 0; }\n"),
            split_unit("", "int lx_root(void) { return 0; }\n"),
            split_unit("proto", "int lx_proto_only(void);\n"),
            split_unit(
                "static_def",
                "static int lx_static_fn(void) { return 1; }\n",
            ),
        ];
        let keep = trim_split_units(&units, &[]).expect("应能整单元淘汰");
        assert_eq!(keep, vec![true, true, false, false]);
    }

    #[test]
    fn split_trim_fails_open_on_missing_main_or_malformed_unit() {
        let no_main = vec![
            split_unit("", "int lx_root(void) { return 0; }\n"),
            split_unit("dead", "int lx_dead(void) { return 1; }\n"),
        ];
        assert!(trim_split_units(&no_main, &[]).is_none());

        let malformed = vec![
            split_unit("entry", "int main(void) { return 0;\n"),
            split_unit("", "int lx_root(void) { return 0; }\n"),
        ];
        assert!(trim_split_units(&malformed, &[]).is_none());

        let unterminated = vec![
            split_unit("entry", "int main(void) { return 0; }\n/* oops\n"),
            split_unit("", "int lx_root(void) { return 0; }\n"),
        ];
        assert!(trim_split_units(&unterminated, &[]).is_none());
    }
}
