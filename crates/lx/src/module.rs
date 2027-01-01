//! 跨文件模块：按 `@` 路径**按需加载**文件，并在文本层拼成 `mod a { mod b { … } }`。
//!
//! 约定（C13.1）：
//! - 目录结构就是模块结构：`a/b.lx` = 模块 `a::b`，`a.lx` = 模块 `a` 自身的项；
//! - 没有 `mod NAME;`，也没有 `mod.lx`——代码里 `@a::b::f`（或 `use @a::b::f;`）第一次出现时，
//!   加载器去找 `a.lx`、`a/b.lx`、`a/b/f.lx`（存在才加载）；没被引用的文件不参与编译；
//! - `self::` / `super::` 引用按当时所在的模块（含 inline `mod`）折算成绝对路径再加载；
//! - 裸首段是「本包 `lx.toml` 里声明的依赖别名」时，加载依赖包（C15 支持多层）：
//!   依赖包内部的依赖拼在自己的前缀后面（`json → text` 得 `json::text::…`），
//!   而间接依赖只能在声明它的包里引用，入口包直引报 `LX0290`。
//!
//! 展开发生在**文本层**（词法之前），所以 lexer/parser/sema 都按 inline `mod` 处理；
//! 偏移量不再对应原文件，因此同时产出 [`SourceMap`]，诊断据此还原文件名与行号。

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::diagnostics::{Diag, Span, line_col, render, render_terminal};
use crate::lexer::{Tok, lex};
use crate::manifest::{ConstValue, PackageGraph};

/// 模块文件的定位与读取，抽象出来便于用内存映射写单测。
pub trait Resolver {
    /// 在 `dir` 里找模块 `name` 对应的文件（`dir/name.lx`）。
    fn locate(&self, dir: &str, name: &str) -> Option<String>;
    /// 读取文件内容。
    fn read(&self, path: &str) -> Option<String>;
    /// 列出 `dir` 及其子目录下的 `.lx` 文件（路径经 `paths::normalize`，已排序）。
    /// 默认不支持枚举（内存映射/记录型解析器可不实现），返回空。
    fn list_lx(&self, _dir: &str) -> Vec<String> {
        Vec::new()
    }
}

/// 真实文件系统解析：`dir/name.lx`。目录只是命名空间，没有入口文件。
pub struct FsResolver;

impl Resolver for FsResolver {
    fn locate(&self, dir: &str, name: &str) -> Option<String> {
        let cand = crate::paths::join(dir, &format!("{name}.lx"));
        if crate::paths::is_file(&cand) {
            return Some(cand);
        }
        None
    }
    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
    fn list_lx(&self, dir: &str) -> Vec<String> {
        // 递归但有界：跳过隐藏目录与构建产物，深度/文件数封顶，避免在大仓库根目录
        // 或工作区根上补全时扫全盘。排序保证输出确定。
        const MAX_DEPTH: usize = 12;
        const MAX_FILES: usize = 512;
        let mut out: Vec<String> = Vec::new();
        let mut stack: Vec<(String, usize)> = vec![(crate::paths::normalize(dir), 0)];
        while let Some((d, depth)) = stack.pop() {
            if depth > MAX_DEPTH || out.len() >= MAX_FILES {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&d) else {
                continue;
            };
            let mut entries: Vec<std::path::PathBuf> =
                rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
            entries.sort();
            for p in entries {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name.is_empty() {
                    continue;
                }
                if p.is_dir() {
                    if name.starts_with('.') || name == "target" || name == "node_modules" {
                        continue;
                    }
                    stack.push((crate::paths::normalize(&p.to_string_lossy()), depth + 1));
                } else if name.ends_with(".lx") {
                    out.push(crate::paths::normalize(&p.to_string_lossy()));
                    if out.len() >= MAX_FILES {
                        break;
                    }
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }
}

/// 展开失败：带上出错文件与其原文，诊断可按该文件渲染。
#[derive(Debug)]
pub struct ModuleError {
    pub code: &'static str,
    pub msg: String,
    pub path: String,
    pub src: String,
    pub span: Span,
}

impl ModuleError {
    fn new(code: &'static str, msg: impl Into<String>, path: &str, src: &str, span: Span) -> Self {
        ModuleError {
            code,
            msg: msg.into(),
            path: path.to_string(),
            src: src.to_string(),
            span,
        }
    }
}

/// 展开文本里的一段来源映射：`exp_start..exp_end` ↔ `src` 里的 `local_start..`。
#[derive(Debug, Clone)]
pub struct Chunk {
    pub exp_start: usize,
    pub exp_end: usize,
    pub path: String,
    /// 该片段所属文件的原文；一个文件的多段共享同一份（故用 `Rc`）
    pub src: Rc<str>,
    pub local_start: usize,
    /// 该片段所属的逻辑模块路径（`[]` = 包根，`["core", "str"]` 等）。
    pub module: Vec<String>,
}

/// 展开后的合并源码 + 反向映射。用 [`SourceMap::render`] 出诊断即可拿到原文件名与行号。
#[derive(Debug, Clone)]
pub struct SourceMap {
    chunks: Vec<Chunk>,
    root_path: String,
    root_src: String,
    /// 合成 `mod NAME { … }` 包裹层的 span（模块路径 -> 包裹范围），
    /// 供按文件重建 AST 时还原 `ModDecl.span`。
    mod_spans: std::collections::HashMap<Vec<String>, Span>,
}

impl SourceMap {
    /// 单文件来源映射：直接把整段 `src` 挂成包根 chunk（文档块/单块检查用）。
    pub fn single(path: &str, src: &str) -> SourceMap {
        let rc: Rc<str> = Rc::from(src);
        SourceMap {
            chunks: vec![Chunk {
                exp_start: 0,
                exp_end: src.len(),
                path: path.to_string(),
                src: rc,
                local_start: 0,
                module: Vec::new(),
            }],
            root_path: path.to_string(),
            root_src: src.to_string(),
            mod_spans: std::collections::HashMap::new(),
        }
    }

    /// 找包含 `offset` 的最内层块（嵌套 mod 时取跨度最小的一段）。
    fn lookup(&self, offset: usize) -> Option<&Chunk> {
        let mut best: Option<&Chunk> = None;
        for c in &self.chunks {
            if offset >= c.exp_start && offset < c.exp_end {
                let len = c.exp_end - c.exp_start;
                match best {
                    Some(b) if (b.exp_end - b.exp_start) <= len => {}
                    _ => best = Some(c),
                }
            }
        }
        best
    }

    /// 根文件原文（模块展开前的入口源码）。
    pub fn root_source(&self) -> &str {
        &self.root_src
    }

    /// 根文件的路径（前端缓存识别「落在根文件 chunk」的 span 用）。
    pub fn root_path(&self) -> &str {
        &self.root_path
    }

    /// 把合并源码坐标下的 span 还原成 (所属原文件路径, 该文件内的局部 span)。
    /// 落在 `mod NAME {` 包裹行或 `// # 路径` 标记行上的 span 归到根文件。
    pub fn map_span(&self, span: Span) -> (&str, Span) {
        match self.lookup(span.start) {
            Some(c) => {
                let s = span.start.saturating_sub(c.exp_start) + c.local_start;
                let e = span.end.saturating_sub(c.exp_start) + c.local_start;
                let s = s.min(c.src.len());
                let e = e.min(c.src.len()).max(s);
                (&c.path, Span::new(s, e))
            }
            None => {
                let s = span.start.min(self.root_src.len());
                let e = span.end.min(self.root_src.len()).max(s);
                (&self.root_path, Span::new(s, e))
            }
        }
    }

    /// 前端缓存用：把合并源码坐标的 span 转成（原文件路径，文件内局部 span）。
    /// 落在 `mod` 包裹行/来源注释行上的 span 用空路径标记为「绝对偏移」，避免被误映射。
    pub fn cache_span(&self, span: Span) -> (&str, Span) {
        // 词法器给 EOF 记号的 span 恰在文件末尾（chunk.exp_end），而 `lookup`
        // 按半开区间 `[exp_start, exp_end)` 查找会漏到下一个 chunk（或落空，
        // 退化成裸绝对偏移）。跨入口复用解析缓存时，绝对偏移会套到别的文件上，
        // 让 sema 的 lowered 提升标记错位；零长 span 落在 chunk 末尾时归给该 chunk。
        let chunk = self.lookup(span.start).or_else(|| {
            if span.start == span.end {
                self.chunks.iter().find(|c| c.exp_end == span.start)
            } else {
                None
            }
        });
        match chunk {
            Some(c) => {
                let s = span.start.saturating_sub(c.exp_start) + c.local_start;
                let e = span.end.saturating_sub(c.exp_start) + c.local_start;
                let s = s.min(c.src.len());
                let e = e.min(c.src.len()).max(s);
                (&c.path, Span::new(s, e))
            }
            None => ("", span),
        }
    }

    /// 前端缓存用：把缓存的（原文件路径，文件内局部 span）还原成当前展开坐标。
    pub fn restore_span(&self, path: &str, local: Span) -> Span {
        if path.is_empty() {
            return local;
        }
        for c in &self.chunks {
            if c.path != path {
                continue;
            }
            let base = c.local_start;
            let len = c.src.len();
            if local.start >= base && local.start <= base + len {
                let s = c.exp_start + (local.start - base);
                let e = c.exp_start + (local.end.clamp(base, base + len) - base);
                return Span::new(s, e.max(s));
            }
        }
        local
    }

    /// 模块子树覆盖的源文件片段（按展开顺序，去重 path+src）。
    pub fn chunks_in_span(&self, span: Span) -> Vec<(String, Rc<str>)> {
        let mut out: Vec<(String, Rc<str>)> = Vec::new();
        for c in &self.chunks {
            if c.exp_start < span.end && c.exp_end > span.start {
                if !out
                    .iter()
                    .any(|(p, s)| p == &c.path && s.as_ref() == c.src.as_ref())
                {
                    out.push((c.path.clone(), c.src.clone()));
                }
            }
        }
        out
    }

    /// 前端 parse 缓存用：按展开顺序列出每个源文件片段及其所属逻辑模块路径。
    pub fn parse_chunks(&self) -> Vec<(Vec<String>, String, Rc<str>, usize, usize)> {
        self.chunks
            .iter()
            .map(|c| {
                (
                    c.module.clone(),
                    c.path.clone(),
                    c.src.clone(),
                    c.exp_start,
                    c.exp_end,
                )
            })
            .collect()
    }

    /// 合成 `mod NAME { … }` 包裹层的 span（没有该层/根模块时返回空 span）。
    pub fn mod_span(&self, module: &[String]) -> Span {
        self.mod_spans
            .get(module)
            .copied()
            .unwrap_or_else(Span::default)
    }

    /// 展开坐标 `span` 覆盖的文本（只拼接实际源文件片段，不含合成包裹行）。
    pub fn text_in_span(&self, span: Span) -> String {
        let mut out = String::new();
        for c in &self.chunks {
            let s = span.start.max(c.exp_start);
            let e = span.end.min(c.exp_end);
            if s < e {
                let a = s - c.exp_start + c.local_start;
                let b = (e - c.exp_start + c.local_start).min(c.src.len());
                if a < b {
                    out.push_str(&c.src[a..b]);
                }
            }
        }
        out
    }

    /// 某个展开坐标所在的原文件：路径 + 原文。
    /// 落在 `mod NAME {` 包裹行上的偏移归到根文件。
    pub fn origin(&self, offset: usize) -> (&str, &str) {
        match self.lookup(offset) {
            Some(c) => (&c.path, &c.src),
            None => (&self.root_path, &self.root_src),
        }
    }

    /// 本次展开涉及的所有源文件路径（根文件在前，其余按首次出现去重）。
    /// 供多作用域 DSL 配置按源文件目录解析 `lx.dsl.toml`。
    pub fn file_paths(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let push = |p: &str, out: &mut Vec<String>| {
            if !p.is_empty() && !out.iter().any(|x| x == p) {
                out.push(p.to_string());
            }
        };
        push(&self.root_path, &mut out);
        for c in &self.chunks {
            push(&c.path, &mut out);
        }
        out
    }

    /// 把合并源码坐标下的诊断翻译回原文件并渲染（纯文本）。
    pub fn render(&self, d: &Diag) -> String {
        self.render_with(d, render)
    }

    /// 同 [`Self::render`]，但走到终端时按级别上色（warning 黄 / error 红）。
    pub fn render_terminal(&self, d: &Diag) -> String {
        self.render_with(d, render_terminal)
    }

    /// 终端批量输出用：渲染一条诊断并在末尾补一个空行，让连续打印的多条诊断
    /// 之间有视觉间隔。配套地，汇总行不再自带前导换行，避免多出空行。
    pub fn render_terminal_block(&self, d: &Diag) -> String {
        format!("{}\n\n", self.render_terminal(d))
    }

    fn render_with(&self, d: &Diag, render: fn(&str, &str, &Diag) -> String) -> String {
        match self.lookup(d.span.start) {
            Some(c) => {
                let shift = d.span.start.saturating_sub(c.exp_start) + c.local_start;
                let end_shift = d.span.end.saturating_sub(c.exp_start) + c.local_start;
                let s = shift.min(c.src.len());
                let e = end_shift.max(s).min(c.src.len());
                render(
                    &c.path,
                    &c.src,
                    &Diag::new(d.code, d.msg.clone(), Span::new(s, e)),
                )
            }
            // `mod NAME {` 包裹行与 `// # 路径` 标记不属于任何原文件片段
            None => render(&self.root_path, &self.root_src, d),
        }
    }

    /// §9.3 站点表用：把合并源码偏移还原成（原文件路径, 该文件内的 1 起始行号）。
    /// 落在 `mod NAME {` 包裹行上的偏移归到根文件。
    pub fn locate(&self, offset: usize) -> (String, usize) {
        let (path, sp) = self.map_span(Span::new(offset, offset));
        let line = match self.lookup(offset) {
            Some(c) => line_col(&c.src, sp.start).0,
            None => line_col(&self.root_src, sp.start).0,
        };
        (path.to_string(), line)
    }
}

/// 递归深度上限，防御异常嵌套。
const MAX_DEPTH: usize = 32;

#[derive(Clone)]
struct LoadedFile {
    path: String,
    src: Rc<str>,
    /// 追加到同一模块体里的额外源文件：白盒测试（`X_wbtest.lx` → `mod X`）、
    /// 编译器注入的包元数据常量等。每段单独成 chunk，诊断才能把行号还原到各自文件，
    /// 而不是落到 `X.lx` 的偏移上。
    extra: Vec<(String, Rc<str>)>,
    /// 所属包在 `PackageGraph::pkgs` 里的下标；预置 core / lx::hot 为 None。
    pkg_node: Option<usize>,
}

/// 白盒测试注入：把 `src`（`X_wbtest.lx` 的内容）拼进键为 `module` 的模块体。
///
/// 模块必须由本次展开自己建立（同目录的 `X.lx`），否则没有可拼的地方；
/// 调用方负责先确认文件存在并给出可读的报错。
#[derive(Clone, Debug)]
pub struct ExtraPart {
    /// 目标模块在合并源码里的键（根包下就是模块名，如 `mylib`）
    pub module: String,
    /// 注入内容的来源路径，用于诊断与 `// # <path>` 标记
    pub path: String,
    pub src: String,
}

/// 从入口文件出发，按 `@` / `self::` / `super::` 引用按需加载模块文件，
/// 返回合并源码与来源映射。没有依赖（不读 `lx.toml`）时的简写。
/// 编译器预置的标准库：编译期内嵌，任何程序都参与编译。
///
/// 为什么要无条件加载：`impl` 是全局扩展，不是「用到才引入」的普通项。
/// 如果按引用加载，没人写 `@core::str` 就不会编译 core，`s.chars()` 只能落回内建。
/// 新增文件在这里加一行即可（`include_str!` 会让 cargo 跟踪改动）。
pub const CORE_FILES: &[(&str, &str)] = &[
    ("str", include_str!("../../../core/str.lx")),
    ("encoding", include_str!("../../../core/encoding.lx")),
    ("path", include_str!("../../../core/path.lx")),
    ("option", include_str!("../../../core/option.lx")),
    ("vec", include_str!("../../../core/vec.lx")),
    ("char", include_str!("../../../core/char.lx")),
    ("map", include_str!("../../../core/map.lx")),
    ("set", include_str!("../../../core/set.lx")),
    ("ord", include_str!("../../../core/ord.lx")),
    ("ffi", include_str!("../../../core/ffi.lx")),
    ("json", include_str!("../../../core/json.lx")),
    ("xml", include_str!("../../../core/xml.lx")),
    ("regex", include_str!("../../../core/regex.lx")),
    ("sync", include_str!("../../../core/sync.lx")),
    ("file", include_str!("../../../core/file.lx")),
    ("net", include_str!("../../../core/net.lx")),
    ("http", include_str!("../../../core/http.lx")),
    ("http_async", include_str!("../../../core/http_async.lx")),
    ("http2", include_str!("../../../core/http2.lx")),
    ("http_server", include_str!("../../../core/http_server.lx")),
    ("bench", include_str!("../../../core/bench.lx")),
    ("fmt", include_str!("../../../core/fmt.lx")),
    ("time", include_str!("../../../core/time.lx")),
];

/// 热重载快照模块 `lx::hot` 的源文件；不暴露为 `core::hot`，避免同一模块源码被编译两份。
pub const HOT_SOURCE: &str = include_str!("../../../core/hot.lx");

/// 判断一个输入路径是否指向预置标准库源文件（`core/<name>.lx`，名字在 `CORE_FILES` 里）。
/// 直接 `lx check core/*.lx` 时用它让 sema 按标准库口径检查（`&mut` 回嵌豁免等）。
pub fn is_core_source_path(path: &str) -> bool {
    let p = std::path::Path::new(path);
    let parent = p
        .parent()
        .and_then(|d| d.file_name())
        .and_then(|n| n.to_str());
    let stem = p.file_stem().and_then(|n| n.to_str());
    let ext = p.extension().and_then(|n| n.to_str());
    parent == Some(CORE_ROOT)
        && ext == Some("lx")
        && (CORE_FILES.iter().any(|(name, _)| Some(*name) == stem) || stem == Some("hot"))
}

/// 内嵌源码归一成 LF：`include_str!` 原样嵌字节，Windows 上 checkout 成 CRLF 时
/// 嵌进来的也是 CRLF；统一掉才能让不同平台的编译结果、诊断行号一致。
fn lf(src: &str) -> std::borrow::Cow<'_, str> {
    if src.contains('\r') {
        std::borrow::Cow::Owned(src.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(src)
    }
}

/// `core` 是标准库保留的命名空间
const CORE_ROOT: &str = "core";
/// 标准库的对外固定命名空间：`lx::hot` 映射到 `core/hot.lx`。
const HOT_ROOT: &str = "lx";

/// 文档块检查的「基础层」：str/vec 的算法层 + 它们依赖的 ord/char，以及 map/set/ffi。
/// 1644 行（全量的 26%），仓库文档里 343/358 个块只用这一层就够。
///
/// **必须闭包**：`core/vec.lx` 的 `sort_by_cmp` 签名里写着 `core::ord::Ordering`，
/// 少一个模块 prelude 自身就会报 LX0207，而 `docmd` 把这类码当「依赖上文块」降级成跳过——
/// 漏拼不会红，只会静默少查。所以这里只放闭包内的模块，越界由 `docmd` 的兜底重查接住；
/// `tests/doc_core_subset.rs` 会扫 core 源码里的 `core::x::` 引用，断言基础层闭包不变。
pub const CORE_BASE: &[&str] = &[
    "str", "vec", "ord", "char", "map", "set", "ffi", "file", "bench", "option", "encoding",
    "path", "fmt", "xml", "time",
];

/// 序列化层：只有 `json` 章节的示例用到（`core/json.lx` 1974 行，占全量 32%）。
pub const CORE_JSON: &[&str] = &["json", "xml"];

/// 网络层：只有 net/http 章节的示例用到（合计 2556 行，占全量 41%）。
pub const CORE_NET: &[&str] = &["net", "http", "http_async", "http2", "http_server"];

/// 热重载快照层：`lx::hot` / `core::hot`，只在热构建与手写快照测试里用到。
pub const CORE_HOT: &[&str] = &["hot"];

/// 正则层：`core/regex.lx`（字面量降级与 `Regex` 运行时），只在正则示例/用户程序里用到。
pub const CORE_REGEX: &[&str] = &["regex"];

/// 同步原语层：`core/sync.lx`，只在并发/同步示例用到。
pub const CORE_SYNC: &[&str] = &["sync"];

/// 预置标准库的 inline 形式：`mod core { mod str { … } … }`。
/// `lx check <file.md>` 这种直接走 lexer/parser/sema 的入口拿它拼在源码后面，
/// 才能与真实编译环境一致（否则文档里用到 core 方法的示例会被判成「没有方法」）。
pub fn core_prelude() -> String {
    build_core_prelude(None)
}

/// 只拼基础层（`CORE_BASE`）的 prelude：文档块检查的快路径。
/// 漏掉的名字由 `docmd::check_block` 用全量 prelude 兜底重查，结论以全量为准。
pub fn core_prelude_base() -> String {
    build_core_prelude(Some(CORE_BASE))
}

fn build_core_prelude(only: Option<&[&str]>) -> String {
    let mut out = String::from("\nmod core {\n");
    for (name, src) in CORE_FILES {
        if let Some(list) = only {
            if !list.contains(name) {
                continue;
            }
        }
        out.push_str(&format!("mod {name} {{\n{}\n}}\n", lf(src)));
    }
    out.push_str("}\n");
    if only.is_none() || only.map(|l| l.contains(&"hot")).unwrap_or(false) {
        out.push_str(&format!(
            "mod {HOT_ROOT} {{\nmod hot {{\n{}\n}}\n}}\n",
            lf(HOT_SOURCE)
        ));
    }
    out
}

/// core 里声明过的名字：模块名、类型名、trait 名、函数/方法名（`fn`/`struct`/`enum`/
/// `trait`/`mod` 后面那个标识符）。
///
/// 用途是分辨「文档块依赖上文块」和「快路径少拼了 core 模块」：两者都报
/// LX0206/LX0207/LX0249，但后者的缺失名字一定在这张表里，前者一定不在
/// （除非名字碰巧同形，那最多多一次全量重查，结论不变）。
pub fn is_core_declared(name: &str) -> bool {
    core_declared_names().contains(name)
}

fn core_declared_names() -> &'static std::collections::HashSet<String> {
    use std::sync::OnceLock;
    static NAMES: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut set = std::collections::HashSet::new();
        for (name, _) in CORE_FILES {
            set.insert((*name).to_string());
        }
        let full = core_prelude();
        let mut diags = Vec::new();
        let toks = crate::lexer::lex(&full, &mut diags);
        let mut want = false;
        for t in toks {
            let is_decl_kw = matches!(
                t.tok,
                crate::lexer::Tok::Fn
                    | crate::lexer::Tok::Struct
                    | crate::lexer::Tok::Enum
                    | crate::lexer::Tok::Trait
                    | crate::lexer::Tok::Mod
            );
            match &t.tok {
                _ if is_decl_kw => want = true,
                crate::lexer::Tok::Ident(s) if want => {
                    set.insert(s.clone());
                    want = false;
                }
                _ => want = false,
            }
        }
        set
    })
}

/// 只展开预置标准库：返回 [`expand_file_with`] 拼在用户程序前面那段 `mod core { … }`
/// 的**同构文本**（含 `// # @core/x.lx` 来源注释）。
///
/// `crate::prelude` 用它建基线——这样基线里的 core 与拼接路径逐字相同（记号数、
/// 行号都对得上），`--verbose` 的「N 个记号」两条路径才能报同一个数。
pub fn expand_core_only() -> (String, SourceMap) {
    expand_core_only_inner(true)
}

/// 直接检查 `core/hot.lx` 时的专用基线：不含 `mod lx { mod hot { … } }`，
/// 避免同一份 HOT_SOURCE 既作为待查根模块、又作为基线里的 `lx::hot`
/// 出现两次，导致裸名 `HotError` / `Encoder` 与 `lx::hot::HotError` 解析分裂。
pub fn expand_core_only_without_hot() -> (String, SourceMap) {
    expand_core_only_inner(false)
}

fn expand_core_only_inner(include_hot: bool) -> (String, SourceMap) {
    let mut loaded: BTreeMap<String, LoadedFile> = BTreeMap::new();
    inject_core(&mut loaded, include_hot).expect("内嵌 core 不含用户模块，注入不会撞保留名");
    let mut out = String::new();
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut mod_spans: std::collections::HashMap<Vec<String>, Span> =
        std::collections::HashMap::new();
    let core_start = out.len();
    out.push_str(&format!("mod {CORE_ROOT} {{\n"));
    emit(
        &[CORE_ROOT.to_string()],
        &loaded,
        &mut out,
        &mut chunks,
        &mut mod_spans,
    );
    out.push_str("\n}\n");
    mod_spans.insert(
        vec![CORE_ROOT.to_string()],
        Span::new(core_start, out.len()),
    );
    if include_hot && loaded.contains_key(HOT_ROOT) {
        let lx_start = out.len();
        out.push_str(&format!("mod {HOT_ROOT} {{\n"));
        emit(
            &[HOT_ROOT.to_string()],
            &loaded,
            &mut out,
            &mut chunks,
            &mut mod_spans,
        );
        out.push_str("\n}\n");
        mod_spans.insert(vec![HOT_ROOT.to_string()], Span::new(lx_start, out.len()));
    }
    (
        out,
        SourceMap {
            chunks,
            root_path: String::new(),
            root_src: String::new(),
            mod_spans,
        },
    )
}

/// `core` 是标准库保留的命名空间：用户模块树里出现 `core` / `core::…` 直接报 LX0295。
/// 注入与不注入 core 两条路径都要查——不注入时没有 [`inject_core`] 的键冲突兜底。
fn reject_core_names(loaded: &BTreeMap<String, LoadedFile>) -> Result<(), ModuleError> {
    if let Some(k) = loaded.keys().find(|k| {
        k.as_str() == CORE_ROOT
            || k.starts_with("core::")
            || k.as_str() == HOT_ROOT
            || k.starts_with("lx::")
    }) {
        let f = &loaded[k];
        return Err(ModuleError::new(
            "LX0295",
            format!("`core`/`lx` 是标准库保留的模块名，不能再定义自己的 `{k}`；请改名"),
            &f.path,
            &f.src,
            Span::new(0, 0),
        ));
    }
    Ok(())
}

/// 把预置标准库挂到模块树根下（`mod core { mod str { … } }`），
/// SourceMap 里记成 `@core/str.lx`，诊断能指回仓库里的源文件。
/// 直接检查 `core/hot.lx` 时 `include_hot=false`：该文件自身就是 `lx::hot` 的源码，
/// 再注入一份 `mod lx { mod hot { … } }` 会让裸名 `HotError`/`ResourceId` 与
/// `lx::hot::HotError`/`lx::hot::ResourceId` 解析成两个不同类型（LX0352/LX0211）。
fn inject_core(
    loaded: &mut BTreeMap<String, LoadedFile>,
    include_hot: bool,
) -> Result<(), ModuleError> {
    reject_core_names(loaded)?;
    // 模块树要靠祖先锚点串起来：`emit` 从根往下走，没有 `core` 这个 key
    // 就找不到 `core::str`，整块标准库会静默消失。
    loaded.insert(
        CORE_ROOT.to_string(),
        LoadedFile {
            path: "@core".into(),
            src: Rc::from(""),
            extra: Vec::new(),
            pkg_node: None,
        },
    );
    for (name, src) in CORE_FILES {
        loaded.insert(
            format!("{CORE_ROOT}::{name}"),
            LoadedFile {
                path: format!("@core/{name}.lx"),
                src: Rc::from(lf(src).as_ref()),
                extra: Vec::new(),
                pkg_node: None,
            },
        );
    }
    // `lx::hot` 是唯一对外的热重载标准模块名（源文件放 core/hot.lx，但不注册 core::hot，
    // 避免同一份源码在 sema/codegen 的 span 键表里撞车）。
    if include_hot {
        loaded.insert(
            HOT_ROOT.to_string(),
            LoadedFile {
                path: "@lx".into(),
                src: Rc::from(""),
                extra: Vec::new(),
                pkg_node: None,
            },
        );
        loaded.insert(
            format!("{HOT_ROOT}::hot"),
            LoadedFile {
                path: "@core/hot.lx".into(),
                src: Rc::from(lf(HOT_SOURCE).as_ref()),
                extra: Vec::new(),
                pkg_node: None,
            },
        );
    }
    Ok(())
}

/// 入口文件本身就是 `core/hot.lx` 时不再额外注入 `lx::hot`。
fn is_hot_entry(path: &str) -> bool {
    let p = path.replace('\\', "/");
    p == "@core/hot.lx" || p.ends_with("/core/hot.lx") || p == "core/hot.lx"
}

pub fn expand_file(
    src: &str,
    path: &str,
    res: &dyn Resolver,
) -> Result<(String, SourceMap), ModuleError> {
    expand_file_with(src, path, res, &PackageGraph::default())
}

/// 带依赖的展开：`graph` 是整个程序的包图（入口包 + 各层依赖）。
///
/// 依赖的根模块文件是它清单里的 `[lib] path`（默认 `<目录>/lib.lx`），其余
/// `<目录>/a/b.lx` 就是 `<前缀>::a::b`；
/// 依赖内部照常用 `@`（指它自己的包根）与 `self::`/`super::`。
pub fn expand_file_with(
    src: &str,
    path: &str,
    res: &dyn Resolver,
    graph: &PackageGraph,
) -> Result<(String, SourceMap), ModuleError> {
    expand_file_with_extra(src, path, res, graph, &[])
}

/// 带白盒测试注入的展开：`extras` 里的源码拼进对应模块的模块体（见 [`ExtraPart`]）。
pub fn expand_file_with_extra(
    src: &str,
    path: &str,
    res: &dyn Resolver,
    graph: &PackageGraph,
    extras: &[ExtraPart],
) -> Result<(String, SourceMap), ModuleError> {
    expand_file_with_opts(src, path, res, graph, extras, true)
}

/// 不注入预置标准库的展开：调用方已持有一份冻结的 `sema::PreludeEnv` 基线
/// （见 `crate::prelude`），程序里只剩用户自己的模块，core 的全局项由基线提供。
///
/// 语义上等价于 [`expand_file_with`] 展开后再砍掉末尾的 `mod core { … }`：
/// `core` 保留名（LX0295）照样报，用户的 `impl str` 覆盖 core 方法的优先级也由
/// 基线「core 先注册」保证。差异只有 `SourceMap` 里不再有 `@core/*.lx` 条目。
pub fn expand_file_without_core(
    src: &str,
    path: &str,
    res: &dyn Resolver,
    graph: &PackageGraph,
) -> Result<(String, SourceMap), ModuleError> {
    expand_file_with_opts(src, path, res, graph, &[], false)
}

/// 按显式包根展开包内文件：`root` 是包根目录（`@` 指向它），`rel` 是文件相对包根的
/// 模块路径（文件就在包根目录时为空）。供 `lx check` 检查包内子模块时使用。
pub fn expand_file_with_in_package(
    src: &str,
    path: &str,
    root: &str,
    rel: &[String],
    res: &dyn Resolver,
    graph: &PackageGraph,
) -> Result<(String, SourceMap), ModuleError> {
    expand_file_at(src, path, root, rel, res, graph, &[], true)
}

/// 同 [`expand_file_with_in_package`]，但不注入预置标准库（调用方持有冻结基线）。
pub fn expand_file_without_core_in_package(
    src: &str,
    path: &str,
    root: &str,
    rel: &[String],
    res: &dyn Resolver,
    graph: &PackageGraph,
) -> Result<(String, SourceMap), ModuleError> {
    expand_file_at(src, path, root, rel, res, graph, &[], false)
}

fn expand_file_with_opts(
    src: &str,
    path: &str,
    res: &dyn Resolver,
    graph: &PackageGraph,
    extras: &[ExtraPart],
    with_core: bool,
) -> Result<(String, SourceMap), ModuleError> {
    let dir = parent_dir(path);
    expand_file_at(src, path, &dir, &[], res, graph, extras, with_core)
}

fn expand_file_at(
    src: &str,
    path: &str,
    root: &str,
    rel: &[String],
    res: &dyn Resolver,
    graph: &PackageGraph,
    extras: &[ExtraPart],
    with_core: bool,
) -> Result<(String, SourceMap), ModuleError> {
    let mut loaded: BTreeMap<String, LoadedFile> = BTreeMap::new();
    let pkg = Pkg {
        prefix: Vec::new(),
        root: root.to_string(),
        node: 0,
    };
    // 入口本身是包内子模块时，先补齐祖先占位节点，`emit` 才能把 `rel` 串成嵌套 `mod`。
    for i in 1..rel.len() {
        let key = rel[..i].join("::");
        loaded.entry(key).or_insert_with(|| LoadedFile {
            path: String::new(),
            src: Rc::from(""),
            extra: Vec::new(),
            pkg_node: Some(0),
        });
    }
    load_module(&pkg, rel, path, src, res, graph, &mut loaded, extras, 0)?;
    // 注入目标要显式拉进来：模块树是按 `@`/`self::` 引用按需建的，而白盒入口本身
    // 可能一行引用都没有（只有测试函数），没人引用 `X` 就会静默丢掉注入内容。
    for e in extras {
        if loaded.contains_key(&e.module) {
            continue;
        }
        let segs: Vec<String> = e.module.split("::").map(|s| s.to_string()).collect();
        let file = module_file(&pkg.root, &segs);
        if let Some(text) = res.read(&file) {
            load_module(
                &pkg,
                &segs,
                &file,
                &text,
                res,
                graph,
                &mut loaded,
                extras,
                0,
            )?;
        }
    }
    inject_compile_consts(&mut loaded, graph)?;
    let include_hot = !is_hot_entry(path);
    if with_core {
        inject_core(&mut loaded, include_hot)?;
    } else {
        reject_core_names(&loaded)?;
    }

    let mut out = String::new();
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut mod_spans: std::collections::HashMap<Vec<String>, Span> =
        std::collections::HashMap::new();
    // 预置标准库排在用户程序之前：注册顺序决定优先级，后注册的同名方法覆盖先注册的，
    // 所以 core 必须先落地，用户写同名 `impl str` 才能接管（§6.19）。
    if with_core && loaded.contains_key(CORE_ROOT) {
        let core_start = out.len();
        out.push_str(&format!("mod {CORE_ROOT} {{\n"));
        emit(
            &[CORE_ROOT.to_string()],
            &loaded,
            &mut out,
            &mut chunks,
            &mut mod_spans,
        );
        out.push_str("\n}\n");
        mod_spans.insert(
            vec![CORE_ROOT.to_string()],
            Span::new(core_start, out.len()),
        );
        // `lx::hot` 别名根紧跟 core 输出，保证标准库模块先于用户模块注册。
        if include_hot && loaded.contains_key(HOT_ROOT) {
            let lx_start = out.len();
            out.push_str(&format!("mod {HOT_ROOT} {{\n"));
            emit(
                &[HOT_ROOT.to_string()],
                &loaded,
                &mut out,
                &mut chunks,
                &mut mod_spans,
            );
            out.push_str("\n}\n");
            mod_spans.insert(vec![HOT_ROOT.to_string()], Span::new(lx_start, out.len()));
        }
        // 去掉 `core`/`lx` 锚点后根展开不会再走一遍子模块，避免同一份源码进两次
        let mut user_loaded = loaded.clone();
        user_loaded.remove(CORE_ROOT);
        user_loaded.remove(HOT_ROOT);
        emit(&[], &user_loaded, &mut out, &mut chunks, &mut mod_spans);
    } else {
        emit(&[], &loaded, &mut out, &mut chunks, &mut mod_spans);
    }
    Ok((
        out,
        SourceMap {
            chunks,
            root_path: path.to_string(),
            root_src: src.to_string(),
            mod_spans,
        },
    ))
}

fn parent_dir(path: &str) -> String {
    crate::paths::parent(path)
}

/// 模块 `segs` 对应的文件路径：`<root>/<a>/<b>.lx`；根模块没有文件（就是入口文件）。
fn module_file(root: &str, segs: &[String]) -> String {
    crate::paths::join(root, &format!("{}.lx", segs.join("/")))
}

/// 一个包在模块树里的位置：`prefix` 是它在合并源码里的键前缀（入口包为空、
/// 依赖包为 `[别名]`），`root` 是它的文件系统根目录。
struct Pkg {
    prefix: Vec<String>,
    root: String,
    /// 在 [`PackageGraph::pkgs`] 里的下标（本包自己的 `[deps]` 从那取）
    node: usize,
}

impl Pkg {
    fn key(&self, rel: &[String]) -> String {
        let mut v = self.prefix.clone();
        v.extend_from_slice(rel);
        v.join("::")
    }
}

fn load_module(
    pkg: &Pkg,
    rel: &[String],
    path: &str,
    src: &str,
    res: &dyn Resolver,
    graph: &PackageGraph,
    loaded: &mut BTreeMap<String, LoadedFile>,
    extras: &[ExtraPart],
    depth: usize,
) -> Result<(), ModuleError> {
    let key = pkg.key(rel);
    if loaded.contains_key(&key) {
        return Ok(());
    }
    if depth > MAX_DEPTH {
        return Err(ModuleError::new(
            "LX0271",
            format!("模块引用嵌套超过 {MAX_DEPTH} 层，疑似循环引用"),
            path,
            src,
            Span::new(0, 0),
        ));
    }
    loaded.insert(
        key.clone(),
        LoadedFile {
            path: path.to_string(),
            src: Rc::from(src),
            extra: Vec::new(),
            pkg_node: Some(pkg.node),
        },
    );
    // 白盒测试：`X_wbtest.lx` 的内容属于模块 `X` 的模块体。它单独成 chunk（诊断指回
    // 自己那份文件），但引用扫描要跟 `X.lx` 合起来做——否则它在里面写 `@util::`
    // 不会把 util 带进来。下面两个扫描循环用的 `src` 就是合并后的文本。
    let merged;
    let src = match extras.iter().find(|e| e.module == key) {
        Some(e) => {
            if let Some(f) = loaded.get_mut(&key) {
                f.extra.push((e.path.clone(), Rc::from(e.src.as_str())));
            }
            merged = format!("{src}\n{}\n", e.src);
            merged.as_str()
        }
        None => src,
    };
    let empty: BTreeMap<String, usize> = BTreeMap::new();
    let node = graph.pkgs.get(pkg.node);
    let own_deps = node.map(|p| &p.deps).unwrap_or(&empty);
    // 包内引用（`@` / `self::` / `super::`）：目标是本包内的模块路径
    for target in scan_refs(src, rel) {
        if target.is_empty() {
            continue;
        }
        if let Some(first) = target.first() {
            if own_deps.contains_key(first) {
                return Err(ModuleError::new(
                    "LX0279",
                    format!(
                        "模块 `{first}` 与本包 `lx.toml` 里的依赖别名同名；本地模块和依赖请换一个名字"
                    ),
                    path,
                    src,
                    Span::new(0, 0),
                ));
            }
        }
        load_target(pkg, &target, path, src, res, graph, loaded, extras, depth)?;
    }
    // 依赖引用：裸首段是本包 `[deps]` 里的别名（`json::parse`、`use json::parse;`）。
    // 间接依赖（别的包声明的别名）只在「本包既没声明、也没有同名本地模块」时才报 LX0290。
    let all_aliases: BTreeMap<String, bool> = own_deps
        .keys()
        .map(|a| (a.clone(), true))
        .chain(
            node.map(|p| p.foreign.clone())
                .unwrap_or_default()
                .iter()
                .map(|a| (a.clone(), false)),
        )
        .collect();
    for (alias, rest) in scan_dep_refs(src, &all_aliases) {
        let Some(&child) = own_deps.get(&alias) else {
            if is_local_module(pkg, &alias, src, res) {
                continue;
            }
            let declared_by = graph
                .pkgs
                .iter()
                .find(|p| p.deps.contains_key(&alias))
                .map(|p| {
                    if p.prefix.is_empty() {
                        "入口包".to_string()
                    } else {
                        format!("`{}`", p.prefix.join("::"))
                    }
                })
                .unwrap_or_else(|| "别的包".to_string());
            return Err(ModuleError::new(
                "LX0290",
                format!(
                    "`{alias}` 是 {declared_by} 声明的依赖，本包不能直接引用；要用请在自己的 `lx.toml` 里也声明 `{alias}`"
                ),
                path,
                src,
                Span::new(0, 0),
            ));
        };
        let node = &graph.pkgs[child];
        let dep = Pkg {
            prefix: node.prefix.clone(),
            root: node.dir.clone(),
            node: child,
        };
        // 依赖根模块（`[lib] path` 或默认 `lib.lx`）：即使没有这个文件也要占一个锚点节点，
        // 否则 `emit` 找不到这一层（多层时锚点键是 `json::text` 这种完整前缀）。
        let anchor = dep.prefix.join("::");
        if !loaded.contains_key(&anchor) {
            let lib = node.lib.clone();
            match res.read(&lib) {
                Some(text) => load_module(
                    &dep,
                    &[],
                    &lib,
                    &text,
                    res,
                    graph,
                    loaded,
                    extras,
                    depth + 1,
                )?,
                None => {
                    loaded.insert(
                        anchor,
                        LoadedFile {
                            path: String::new(),
                            src: Rc::from(""),
                            extra: Vec::new(),
                            pkg_node: Some(child),
                        },
                    );
                }
            }
        }
        load_target(&dep, &rest, path, src, res, graph, loaded, extras, depth)?;
    }
    Ok(())
}

/// 加载 `pkg` 里的模块 `target`（含祖先占位），文件不存在就当它是个项名、跳过。
fn load_target(
    pkg: &Pkg,
    target: &[String],
    importer_path: &str,
    importer_src: &str,
    res: &dyn Resolver,
    graph: &PackageGraph,
    loaded: &mut BTreeMap<String, LoadedFile>,
    extras: &[ExtraPart],
    depth: usize,
) -> Result<(), ModuleError> {
    if target.is_empty() || loaded.contains_key(&pkg.key(target)) {
        return Ok(());
    }
    let cand = module_file(&pkg.root, target);
    let Some(text) = res.read(&cand) else {
        // 引用里多出来的一段可能是项名而不是模块，文件不存在就跳过。
        return Ok(());
    };
    // 同一层里既写了 `mod a { … }` 又有 `a.lx`：两份定义会拼成嵌套 `a::a`，
    // 名字对不上（还会带出一堆莫名其妙的报错），直接挡住。
    if let Some(first) = target.first() {
        if inline_mod_names(importer_src).contains(first.as_str()) {
            return Err(ModuleError::new(
                "LX0276",
                format!(
                    "模块 `{first}` 在当前文件里有内联定义，同时又存在同名文件 `{cand}`；请删掉其中一个"
                ),
                importer_path,
                importer_src,
                Span::new(0, 0),
            ));
        }
    }
    // `@a::b::c` 只要 `a/b/c.lx` 存在就足够，中间的 `a`、`a::b` 不必有同名文件；
    // 但模块树要靠它们串起来，所以先补齐祖先节点（有文件就真读，没有就占位）。
    for i in 1..target.len() {
        let anc = &target[..i];
        let ak = pkg.key(anc);
        if loaded.contains_key(&ak) {
            continue;
        }
        let acand = module_file(&pkg.root, anc);
        match res.read(&acand) {
            Some(t) => load_module(pkg, anc, &acand, &t, res, graph, loaded, extras, depth + 1)?,
            None => {
                loaded.insert(
                    ak,
                    LoadedFile {
                        path: String::new(),
                        src: Rc::from(""),
                        extra: Vec::new(),
                        pkg_node: Some(pkg.node),
                    },
                );
            }
        }
    }
    load_module(
        pkg,
        target,
        &cand,
        &text,
        res,
        graph,
        loaded,
        extras,
        depth + 1,
    )
}

/// 扫描源码里「裸首段就是依赖别名」的路径（`json::parse`、`use json::a::b;`）。
/// 返回 `(别名, 别名之后的模块路径)`。
fn scan_dep_refs(src: &str, deps: &BTreeMap<String, bool>) -> Vec<(String, Vec<String>)> {
    if deps.is_empty() {
        return Vec::new();
    }
    let mut diags = Vec::new();
    let toks = lex(src, &mut diags);
    if !diags.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let Tok::Ident(name) = &toks[i].tok else {
            i += 1;
            continue;
        };
        if !deps.contains_key(name) {
            i += 1;
            continue;
        }
        // 只认路径的开头（前一个记号不是 `::`）
        if i > 0 && matches!(toks[i - 1].tok, Tok::ColonColon) {
            i += 1;
            continue;
        }
        let mut segs = vec![name.clone()];
        let mut j = i + 1;
        while j + 1 < toks.len() && matches!(toks[j].tok, Tok::ColonColon) {
            match &toks[j + 1].tok {
                Tok::Ident(n) => {
                    segs.push(n.clone());
                    j += 2;
                }
                _ => break,
            }
        }
        let alias = segs[0].clone();
        // 与包内 `@` 扫描一致：路径逐段前缀都要尝试加载，否则 `json::util::twice`
        // 整段当作文件路径去找 `util/twice.lx`，依赖的子模块 `util.lx` 就永远加载不到。
        for k in 1..=segs.len() {
            let rest: Vec<String> = segs[1..k].to_vec();
            if !out.iter().any(|(a, r)| *a == alias && *r == rest) {
                out.push((alias.clone(), rest));
            }
        }
        i = j.max(i + 1);
    }
    out
}

/// `alias` 在本包里是不是个本地模块（同名 `alias.lx` 或内联 `mod alias { … }`）。
/// 是的话，`alias::x` 走包内路径，不能当成「间接依赖」报错。
fn is_local_module(pkg: &Pkg, alias: &str, src: &str, res: &dyn Resolver) -> bool {
    if inline_mod_names(src).contains(alias) {
        return true;
    }
    res.read(&format!("{}/{}.lx", pkg.root, alias)).is_some()
}

/// 编译器提供的包版本编译期常量。
///
/// 源码里引用 `LX_*`（内置 `LX_PKG_VERSION` / `LX_PKG_NAME`，以及 `lx.toml`
/// `[consts]`、`-D KEY=VALUE`、`LX_DEFINE_<KEY>` 定义的任意编译期变量）时，
/// 展开阶段在**所属包的根模块**末尾注入对应的 `const LX_<KEY>: T = ...`：
/// 子模块按裸名向上查找即可，不同依赖包各自拿到自己清单里的值。
/// 没被引用的变量不注入任何东西，token 流 / AST 与原来完全一致。
pub const PKG_VERSION_CONST: &str = "LX_PKG_VERSION";

/// 当前包名（`[package] name`）的编译期内置常量。
pub const PKG_NAME_CONST: &str = "LX_PKG_NAME";

const CONST_PREFIX: &str = "LX_";

/// 在 `src` 里找所有 `LX_*` 标识符 token（字符串/注释不算），按第一次出现去重。
fn collect_const_refs(src: &str, out: &mut Vec<(String, Span)>) {
    if !src.contains(CONST_PREFIX) {
        return;
    }
    let mut diags = Vec::new();
    let toks = lex(src, &mut diags);
    let mut seen = std::collections::HashSet::new();
    for t in &toks {
        if let Tok::Ident(n) = &t.tok {
            if n.starts_with(CONST_PREFIX) && seen.insert(n.clone()) {
                out.push((n.clone(), t.span));
            }
        }
    }
}

/// 按 `LX_<KEY>` 解析当前包的一个编译期变量；`None` 表示不是已定义的编译期变量
/// （留给后续语义检查，比如用户自己定义的同名常量或真正的未定义标识符）。
fn override_as_str(v: &ConstValue) -> String {
    match v {
        ConstValue::Str(s) => s.clone(),
        ConstValue::Int(n) => n.to_string(),
        ConstValue::Bool(b) => b.to_string(),
    }
}

fn resolve_compile_const(
    node: &crate::manifest::PkgNode,
    graph: &PackageGraph,
    key: &str,
    is_root: bool,
) -> Option<Result<ConstValue, String>> {
    // `-D PKG_VERSION=...` / `LX_DEFINE_PKG_VERSION` 只覆盖入口包（pkgs[0]）的版本元数据，
    // 依赖包的 `LX_PKG_VERSION` 仍取各自 `lx.toml`；见 docs/tutorial/03.variables.md §3.5.1。
    if is_root {
        if (key == "PKG_VERSION" || key == "PKG_NAME")
            && let Some(v) = graph.global_defs.get(key)
        {
            return Some(Ok(ConstValue::Str(override_as_str(v))));
        }
    }
    if key == "PKG_VERSION" {
        return Some(match &node.version {
            Some(v) => Ok(ConstValue::Str(v.to_string())),
            None => Err("当前包的 `lx.toml` 没有填写 `[package] version`".to_string()),
        });
    }
    if key == "PKG_NAME" {
        return Some(if node.name.is_empty() {
            Err("当前包的 `lx.toml` 没有填写 `[package] name`".to_string())
        } else {
            Ok(ConstValue::Str(node.name.clone()))
        });
    }
    if key == "OS" {
        return Some(Ok(ConstValue::Str(graph.target.os.clone())));
    }
    if key == "ARCH" {
        return Some(Ok(ConstValue::Str(graph.target.arch.clone())));
    }
    if key == "TARGET" {
        return Some(Ok(ConstValue::Str(graph.target.triple())));
    }
    if let Some(v) = graph.global_defs.get(key) {
        return Some(Ok(v.clone()));
    }
    // `[consts.<os>]` 命中当前目标 OS 时优先于基础 `[consts]`
    let rule = node
        .consts_by_os
        .get(&graph.target.os)
        .and_then(|m| m.get(key))
        .or_else(|| node.consts.get(key));
    if let Some(rule) = rule {
        // 入口包里 `{ pkg = "version" / "name" }` 跟随命令行/环境的同名内置覆盖
        if is_root {
            if let crate::manifest::ConstRule::Pkg { field } = rule {
                let builtin_key = match field {
                    crate::manifest::PkgField::Version => "PKG_VERSION",
                    crate::manifest::PkgField::Name => "PKG_NAME",
                };
                if let Some(v) = graph.global_defs.get(builtin_key) {
                    return Some(Ok(ConstValue::Str(override_as_str(v))));
                }
            }
        }
        return Some(rule.eval(node));
    }
    // 只在别的 OS 小节里定义，当前目标没有默认值：给出比「未定义标识符」更明确的诊断
    let only_os: Vec<&str> = node
        .consts_by_os
        .iter()
        .filter(|(_, m)| m.contains_key(key))
        .map(|(os, _)| os.as_str())
        .collect();
    if !only_os.is_empty() {
        return Some(Err(format!(
            "只在 `[consts.{}]` 中定义了 `{key}`，当前目标系统是 `{}` 且 `[consts]` 没有默认值",
            only_os.join("]` / `[consts."),
            graph.target.os
        )));
    }
    None
}

fn lx_str_literal(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:X}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn render_compile_const(name: &str, v: &ConstValue) -> String {
    match v {
        ConstValue::Str(s) => format!("const {name}: str = {}\n", lx_str_literal(s)),
        ConstValue::Int(n) => format!("const {name}: i64 = {n}\n"),
        ConstValue::Bool(b) => format!("const {name}: bool = {b}\n"),
    }
}

/// 引用内置 / 清单 / 命令行 / 环境编译期变量的包：在其根模块末尾注入真正的值。
///
/// 只扫描包内已加载的用户源文件（含白盒测试段）；预置 core / `lx::hot` 没有包节点。
/// 规则（env/git/date/pkg）只在变量被引用时求值，未引用不产生副作用也不报错。
fn inject_compile_consts(
    loaded: &mut BTreeMap<String, LoadedFile>,
    graph: &PackageGraph,
) -> Result<(), ModuleError> {
    // 节点下标 -> 变量名 -> 第一处引用（报错定位 / 诊断原文）
    let mut refs: BTreeMap<usize, BTreeMap<String, (String, Rc<str>, Span)>> = BTreeMap::new();
    for f in loaded.values() {
        let Some(node) = f.pkg_node else {
            continue;
        };
        let entry = refs.entry(node).or_default();
        let mut found = Vec::new();
        collect_const_refs(&f.src, &mut found);
        for (name, span) in found {
            entry
                .entry(name)
                .or_insert_with(|| (f.path.clone(), f.src.clone(), span));
        }
        for (epath, esrc) in &f.extra {
            let mut found = Vec::new();
            collect_const_refs(esrc, &mut found);
            for (name, span) in found {
                entry
                    .entry(name)
                    .or_insert_with(|| (epath.clone(), esrc.clone(), span));
            }
        }
    }
    for (node_idx, ref_map) in refs {
        let Some(node) = graph.pkgs.get(node_idx) else {
            continue;
        };
        let mut code = String::new();
        for (name, (path, src, span)) in ref_map {
            let Some(key) = name.strip_prefix(CONST_PREFIX) else {
                continue;
            };
            match resolve_compile_const(node, graph, key, node_idx == 0) {
                None => {}
                Some(Err(why)) => {
                    return Err(ModuleError::new(
                        "LX0292",
                        format!("编译期变量 `{name}` 没有值：{why}"),
                        &path,
                        src.as_ref(),
                        span,
                    ));
                }
                Some(Ok(v)) => code.push_str(&render_compile_const(&name, &v)),
            }
        }
        if code.is_empty() {
            continue;
        }
        let root_key = node.prefix.join("::");
        let root = loaded.entry(root_key).or_insert_with(|| LoadedFile {
            path: String::new(),
            src: Rc::from(""),
            extra: Vec::new(),
            pkg_node: Some(node_idx),
        });
        root.extra.push(("@lx/consts".to_string(), Rc::from(code)));
    }
    Ok(())
}

/// 把加载好的模块树拼成 inline `mod` 文本，并记录每段内容的来源。
fn emit(
    segs: &[String],
    loaded: &BTreeMap<String, LoadedFile>,
    out: &mut String,
    chunks: &mut Vec<Chunk>,
    mod_spans: &mut std::collections::HashMap<Vec<String>, Span>,
) {
    if let Some(f) = loaded.get(&segs.join("::")) {
        if !f.src.is_empty() {
            let start = out.len();
            out.push_str(&f.src);
            chunks.push(Chunk {
                exp_start: start,
                exp_end: out.len(),
                path: f.path.clone(),
                src: f.src.clone(),
                local_start: 0,
                module: segs.to_vec(),
            });
        }
        // 追加段（白盒测试）：紧跟在模块体后面，各自成 chunk。换行是必需的：
        // 上一段可能不以换行结尾，直接被 `//` 注释吃掉就全错了。
        for (epath, esrc) in &f.extra {
            if esrc.is_empty() {
                continue;
            }
            out.push_str(&format!("\n// # {epath}\n"));
            let start = out.len();
            out.push_str(esrc);
            chunks.push(Chunk {
                exp_start: start,
                exp_end: out.len(),
                path: epath.clone(),
                src: esrc.clone(),
                local_start: 0,
                module: segs.to_vec(),
            });
        }
    }
    let mut children: Vec<String> = loaded
        .keys()
        .filter(|k| direct_child(k, segs))
        .cloned()
        .collect();
    children.sort();
    for child in children {
        let name = child.rsplit("::").next().unwrap_or_default().to_string();
        let child_segs: Vec<String> = child.split("::").map(|s| s.to_string()).collect();
        let file = loaded
            .get(&child)
            .map(|f| f.path.clone())
            .unwrap_or_default();
        let wrap_start = out.len();
        out.push_str(&format!("mod {name} {{\n"));
        if !file.is_empty() {
            out.push_str(&format!("// # {file}\n"));
        }
        emit(&child_segs, loaded, out, chunks, mod_spans);
        out.push_str("\n}\n");
        mod_spans.insert(child_segs, Span::new(wrap_start, out.len()));
    }
}

/// `key` 是否是 `parent` 的直接子模块（中间不再分层）。
fn direct_child(key: &str, parent: &[String]) -> bool {
    if parent.is_empty() {
        return !key.is_empty() && !key.contains("::");
    }
    let prefix = format!("{}::", parent.join("::"));
    match key.strip_prefix(&prefix) {
        Some(rest) => !rest.is_empty() && !rest.contains("::"),
        None => false,
    }
}

/// 扫描源码里的模块引用，返回**绝对模块路径**。
///
/// 只看 `@`、`self::`、`super::` 开头的路径；`@` 从根算，`self`/`super` 按当时的模块
/// （含 inline `mod` 嵌套）折算。路径里最后一段可能其实是项名，调用方按文件是否存在过滤。
/// 本文件里用 `mod NAME { … }` 内联定义的模块名（只看名字，不管层级）。
fn inline_mod_names(src: &str) -> std::collections::HashSet<String> {
    let mut diags = Vec::new();
    let toks = lex(src, &mut diags);
    let mut out = std::collections::HashSet::new();
    if !diags.is_empty() {
        return out;
    }
    for i in 0..toks.len() {
        if !matches!(toks[i].tok, Tok::Mod) {
            continue;
        }
        if let (Some(Tok::Ident(n)), Some(t)) = (toks.get(i + 1).map(|t| &t.tok), toks.get(i + 2)) {
            if matches!(t.tok, Tok::LBrace) {
                out.insert(n.clone());
            }
        }
    }
    out
}

fn scan_refs(src: &str, base: &[String]) -> Vec<Vec<String>> {
    let mut diags = Vec::new();
    let toks = lex(src, &mut diags);
    if !diags.is_empty() {
        // 词法错误交给正式解析去报，这里不重复噪声
        return Vec::new();
    }
    let mut out: Vec<Vec<String>> = Vec::new();
    // inline mod 栈：Some(name) 表示这一层花括号是 `mod name {`
    let mut mods: Vec<Option<String>> = Vec::new();
    let mut pending: Option<String> = None;
    let mut i = 0;
    while i < toks.len() {
        match &toks[i].tok {
            Tok::Mod => {
                if let Some(Tok::Ident(n)) = toks.get(i + 1).map(|t| &t.tok) {
                    pending = Some(n.clone());
                }
            }
            Tok::LBrace => mods.push(pending.take()),
            Tok::RBrace => {
                mods.pop();
            }
            Tok::Semi => pending = None,
            Tok::At => {
                let mut segs = Vec::new();
                let mut j = i + 1;
                while let Some(t) = toks.get(j) {
                    match &t.tok {
                        Tok::Ident(n) => {
                            segs.push(n.clone());
                            j += 1;
                        }
                        Tok::ColonColon if !segs.is_empty() => j += 1,
                        _ => break,
                    }
                }
                for k in 1..=segs.len() {
                    out.push(segs[..k].to_vec());
                }
                i = j;
                continue;
            }
            Tok::SelfKw if is_colon_colon(&toks, i + 1) => {
                let mut cur = base.to_vec();
                cur.extend(mods.iter().flatten().cloned());
                let (segs, j) = chain_after(&toks, i + 2);
                for s in segs {
                    cur.push(s);
                    out.push(cur.clone());
                }
                i = j;
                continue;
            }
            Tok::Ident(n) if n == "super" && is_colon_colon(&toks, i + 1) => {
                let mut cur = base.to_vec();
                cur.extend(mods.iter().flatten().cloned());
                let mut j = i + 1;
                let mut ups = 0;
                while is_colon_colon(&toks, j) {
                    match toks.get(j + 1).map(|t| &t.tok) {
                        Some(Tok::Ident(u)) if u == "super" => {
                            ups += 1;
                            j += 2;
                        }
                        _ => break,
                    }
                }
                for _ in 0..ups {
                    cur.pop();
                }
                let (segs, j2) = chain_after(&toks, j);
                for s in segs {
                    cur.push(s);
                    out.push(cur.clone());
                }
                i = j2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// 从 `i` 起读 `Ident (:: Ident)*`，返回段列表和结束位置。
fn chain_after(toks: &[crate::lexer::Token], mut i: usize) -> (Vec<String>, usize) {
    let mut segs = Vec::new();
    while let Some(Tok::Ident(n)) = toks.get(i).map(|t| &t.tok) {
        segs.push(n.clone());
        i += 1;
        if is_colon_colon(toks, i) {
            i += 1;
        } else {
            break;
        }
    }
    (segs, i)
}

fn is_colon_colon(toks: &[crate::lexer::Token], i: usize) -> bool {
    matches!(toks.get(i).map(|t| &t.tok), Some(Tok::ColonColon))
}

/// 源码里引用到的模块路径（供 LSP 找依赖文件用）。不带上下文，只看 `@` 开头的绝对引用。
pub fn refs_of(src: &str) -> Vec<Vec<String>> {
    scan_refs(src, &[])
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// 内存文件系统：路径 -> 内容
    struct MapResolver(HashMap<String, String>);

    impl Resolver for MapResolver {
        fn locate(&self, dir: &str, name: &str) -> Option<String> {
            let cand = crate::paths::join(dir, &format!("{name}.lx"));
            if self.0.contains_key(&cand) {
                return Some(cand);
            }
            None
        }
        fn read(&self, path: &str) -> Option<String> {
            self.0.get(path).cloned()
        }
    }

    fn map(entries: &[(&str, &str)]) -> MapResolver {
        MapResolver(
            entries
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    #[test]
    fn loads_dependency_package_under_alias_prefix() {
        let res = map(&[
            ("/p/json/lib.lx", "pub fn parse(): i32 { @util::twice() }\n"),
            ("/p/json/util.lx", "pub fn twice(): i32 { 2 }\n"),
        ]);
        let g = crate::manifest::graph_of("/p", &[("json", "/p/json")]);
        let (out, _sm) = expand_file_with(
            "fn main() { println(json::parse()) }\n",
            "/p/main.lx",
            &res,
            &g,
        )
        .unwrap();
        assert!(out.contains("mod json {"), "依赖应包成 mod json：{out}");
        assert!(out.contains("// # /p/json/lib.lx"), "{out}");
        assert!(out.contains("mod util {"), "{out}");
        assert!(out.contains("// # /p/json/util.lx"), "{out}");
    }

    #[test]
    fn loads_dep_submodule_referenced_only_by_entry() {
        // 依赖的 lib.lx 自己没提 `@util`，入口包直接 `use json::util::twice`：
        // 扫描依赖路径时要逐段前缀尝试，util.lx 才会被加载。
        let res = map(&[
            ("/p/json/lib.lx", "pub fn parse(): i32 { 1 }\n"),
            ("/p/json/util.lx", "pub fn twice(x: i32): i32 { x * 2 }\n"),
        ]);
        let g = crate::manifest::graph_of("/p", &[("json", "/p/json")]);
        let (out, _sm) = expand_file_with(
            "use json::util::twice;\nfn main() { println(twice(1)) }\n",
            "/p/main.lx",
            &res,
            &g,
        )
        .unwrap();
        assert!(out.contains("mod util {"), "依赖子模块应加载：{out}");
        assert!(out.contains("// # /p/json/util.lx"), "{out}");
    }

    #[test]
    fn loads_transitive_dependency_under_nested_prefix() {
        let res = map(&[
            (
                "/p/json/lib.lx",
                "pub fn loud(s: str): str { text::shout(s) }\n",
            ),
            (
                "/p/text/lib.lx",
                "pub fn shout(s: str): str { @upper::up(s) }\n",
            ),
            ("/p/text/upper.lx", "pub fn up(s: str): str { s }\n"),
        ]);
        let g = crate::manifest::graph_of("/p", &[("json", "/p/json"), ("json::text", "/p/text")]);
        let (out, _sm) = expand_file_with(
            "fn main() { println(json::loud(\"x\")) }\n",
            "/p/main.lx",
            &res,
            &g,
        )
        .unwrap();
        assert!(out.contains("mod json {"), "{out}");
        assert!(out.contains("mod text {"), "传递依赖应嵌在 json 里：{out}");
        assert!(out.contains("// # /p/text/lib.lx"), "{out}");
        assert!(
            out.contains("// # /p/text/upper.lx"),
            "依赖内部 @ 应指它自己的根：{out}"
        );
        // 键是 json::text::upper，不是 text::upper。
        // 注意 `core` 预置模块里也有 `core::json`（`mod json {`），这里取用户依赖
        // 那一份（注入在 core 之后），避免误匹配到 core/json.lx。
        let json_pos = out.rfind("mod json {").expect("应有用户依赖的 mod json");
        let json_block = &out[json_pos..];
        assert!(json_block.contains("mod text {"), "{out}");
    }

    #[test]
    fn transitive_dep_cannot_be_used_by_entry_package() {
        let res = map(&[("/p/text/lib.lx", "pub fn shout(s: str): str { s }\n")]);
        let g = crate::manifest::graph_of("/p", &[("json", "/p/json"), ("json::text", "/p/text")]);
        let err = expand_file_with(
            "fn main() { println(text::shout(\"x\")) }\n",
            "/p/main.lx",
            &res,
            &g,
        )
        .unwrap_err();
        assert_eq!(err.code, "LX0290", "{}", err.msg);
        assert!(err.msg.contains("`json`"), "{}", err.msg);
    }

    #[test]
    fn dep_alias_must_not_collide_with_local_mod() {
        let res = map(&[("/p/json/lib.lx", "pub fn parse(): i32 { 1 }\n")]);
        let g = crate::manifest::graph_of("/p", &[("json", "/p/json")]);
        let err = expand_file_with(
            "mod json {\n  pub fn f(): i32 { 1 }\n}\nfn main() { println(@json::f()) }\n",
            "/p/main.lx",
            &res,
            &g,
        )
        .unwrap_err();
        assert_eq!(err.code, "LX0279");
    }

    #[test]
    fn inline_mod_plus_same_name_file_is_rejected() {
        // 内联 `mod a { … }` 的同时目录里又有 a.lx：两份定义会拼成嵌套 a::a
        let res = map(&[("/p/a.lx", "pub fn f(): i32 { 2 }\n")]);
        let err = expand_file(
            "mod a {\n  pub fn f(): i32 { 1 }\n}\nfn main() { println(@a::f()) }\n",
            "/p/main.lx",
            &res,
        )
        .unwrap_err();
        assert_eq!(err.code, "LX0276");
    }

    #[test]
    fn inline_mod_without_file_is_fine() {
        let res = map(&[]);
        let (out, _sm) = expand_file(
            "mod a {\n  pub fn f(): i32 { 1 }\n}\nfn main() { println(@a::f()) }\n",
            "/p/main.lx",
            &res,
        )
        .unwrap();
        assert_eq!(out.matches("mod a {").count(), 1, "{out}");
    }

    #[test]
    fn loads_file_by_at_path() {
        let res = map(&[("/p/geo.lx", "fn area(): i32 { 12 }\n")]);
        let (out, _sm) =
            expand_file("fn main() { println(@geo::area()) }\n", "/p/main.lx", &res).unwrap();
        assert!(out.contains("mod geo {"), "{out}");
        assert!(out.contains("fn area()"), "{out}");
        assert!(out.contains("// # /p/geo.lx"), "应带来源标记：{out}");
    }

    #[test]
    fn loads_nested_dirs_by_path() {
        let res = map(&[
            ("/p/geo.lx", "fn area(): i32 { 1 }\n"),
            ("/p/geo/poly.lx", "fn tri(): i32 { 2 }\n"),
        ]);
        let (out, _sm) = expand_file("use @geo::poly::tri;\n", "/p/main.lx", &res).unwrap();
        assert!(out.contains("mod geo {"), "{out}");
        assert!(out.contains("mod poly {"), "{out}");
        assert!(out.contains("fn tri()"), "{out}");
    }

    #[test]
    fn missing_files_are_skipped_not_errors() {
        let res = map(&[]);
        let (out, _sm) = expand_file("use @nope::gone::f;\n", "/p/main.lx", &res).unwrap();
        assert!(out.contains("use @nope::gone::f"), "{out}");
        assert!(!out.contains("mod nope"), "{out}");
    }

    #[test]
    fn self_and_super_references_load_files() {
        let res = map(&[
            ("/p/a.lx", "use @a::b::f;\n"),
            ("/p/a/b.lx", "use super::g;\n"),
            ("/p/a/b/c.lx", "use self::h;\n"),
        ]);
        let (out, _sm) = expand_file("use @a::b::c::go;\n", "/p/main.lx", &res).unwrap();
        assert!(out.contains("mod a {"), "{out}");
        assert!(out.contains("mod b {"), "{out}");
        assert!(out.contains("mod c {"), "{out}");
    }

    #[test]
    fn intermediate_dirs_need_no_own_file() {
        // `@my_mod::x::f` 只要求 `my_mod/x.lx` 存在；`my_mod.lx` 可以不存在。
        let res = map(&[("/p/my_mod/x.lx", "pub fn f(): i32 { 7 }\n")]);
        let (out, _sm) =
            expand_file("fn main() { @my_mod::x::f() }\n", "/p/main.lx", &res).unwrap();
        assert!(out.contains("mod my_mod {"), "{out}");
        assert!(out.contains("mod x {"), "{out}");
        assert!(out.contains("fn f()"), "{out}");
    }

    #[test]
    fn unreferenced_files_are_not_compiled() {
        let res = map(&[("/p/draft.lx", "fn broken( { \n")]);
        let (out, _sm) = expand_file("fn main() {}\n", "/p/main.lx", &res).unwrap();
        // 展开结果前面总有预置的 `mod core { … }`，用户程序在末尾
        assert!(out.ends_with("fn main() {}\n"), "实际：{out}");
    }

    #[test]
    fn inline_mod_is_untouched() {
        let res = map(&[]);
        let src = "mod keep { fn f() {} }\n";
        let (out, _sm) = expand_file(src, "/p/main.lx", &res).unwrap();
        // 同上：预置标准库在前，入口源码在末尾
        assert!(out.ends_with(src), "实际：{out}");
    }

    #[test]
    fn at_path_in_comment_or_string_is_ignored() {
        let res = map(&[("/p/util.lx", "fn u() {}\n")]);
        let src = "// @util::fake\nlet s = \"@util::fake\"\nuse @util::u;\n";
        let (out, _sm) = expand_file(src, "/p/main.lx", &res).unwrap();
        assert!(out.contains("fn u()"), "{out}");
        assert_eq!(out.matches("mod util {").count(), 1, "{out}");
    }

    /// SourceMap 要把合并坐标翻译回原文件的行号。
    #[test]
    fn source_map_restores_child_file_and_line() {
        let res = map(&[("/p/geo.lx", "fn a() {}\nfn b() { oops() }\n")]);
        let (text, sm) = expand_file("fn main() { @geo::b() }\n", "/p/main.lx", &res).unwrap();
        let off = text.find("oops").expect("应有 oops");
        let d = Diag::new("LX0206", "未定义的名字 `oops`", Span::new(off, off + 4));
        let s = sm.render(&d);
        assert!(s.contains("/p/geo.lx"), "应指到子文件：{s}");
        assert!(s.contains(":2:"), "应是子文件第 2 行：{s}");
    }

    #[test]
    fn source_map_keeps_root_file_line() {
        let res = map(&[("/p/geo.lx", "fn a() {}\n")]);
        let (text, sm) = expand_file("fn main() { nope() }\n", "/p/main.lx", &res).unwrap();
        let off = text.find("nope").expect("应有 nope");
        let s = sm.render(&Diag::new("LX0206", "x", Span::new(off, off + 4)));
        assert!(s.contains("/p/main.lx"), "应指到主文件：{s}");
        assert!(s.contains(":1:"), "主文件行号不该漂移：{s}");
    }

    #[test]
    fn render_terminal_block_leaves_one_blank_line_after_each_diag() {
        let (text, sm) = expand_file("fn main() { nope() }\n", "/p/main.lx", &map(&[])).unwrap();
        let off = text.find("nope").expect("应有 nope");
        let d = Diag::new("LX0206", "x", Span::new(off, off + 4));
        let plain = sm.render_terminal(&d);
        let block = sm.render_terminal_block(&d);
        // 单条渲染无尾随换行；block 恰好在其后补 `\n\n`（一条空行）
        assert!(!plain.ends_with('\n'));
        assert_eq!(block, format!("{plain}\n\n"));
        // 两条 block 串起来，中间正好隔一个空行，不粘连也不多空
        let joined = format!("{block}{block}");
        assert!(
            joined.contains("\n\nerror[LX0206]"),
            "两条之间应有一个空行：{joined:?}"
        );
    }

    /// 依赖用 `[lib] path` 换库根文件名时，加载器要认它（不是硬编码 lib.lx）
    #[test]
    fn dep_root_honors_lib_path() {
        let root = std::env::temp_dir().join(format!("lx-libpath-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = root.join("app");
        let dep = root.join("libpkg");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&dep).unwrap();
        std::fs::write(
            dep.join("lx.toml"),
            "[package]\nname = \"libpkg\"\n\n[lib]\npath = \"root.lx\"\n",
        )
        .unwrap();
        std::fs::write(
            dep.join("root.lx"),
            "pub fn hi(who: str): str {\n    \"hi \" + who\n}\n",
        )
        .unwrap();
        std::fs::write(
            app.join("lx.toml"),
            format!("[deps]\nlibpkg = \"{}\"\n", dep.to_string_lossy()),
        )
        .unwrap();
        let main = app.join("main.lx");
        std::fs::write(
            &main,
            "use libpkg::hi;\n\nfn main() {\n    println(hi(\"lx\"))\n}\n",
        )
        .unwrap();
        let src = std::fs::read_to_string(&main).unwrap();
        let graph = crate::manifest::load_graph(&main.to_string_lossy()).unwrap();
        let (text, _sm) = expand_file_with(&src, &main.to_string_lossy(), &FsResolver, &graph)
            .expect("库根是 root.lx，应该能加载");
        assert!(text.contains("fn hi"), "展开后应包含依赖的 hi：{text}");
        assert!(
            text.contains("root.lx"),
            "来源映射应指到 root.lx 而不是 lib.lx：{text}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 仓库里的 examples/multi_file 必须能被真实文件系统解析器加载
    #[test]
    fn repo_multi_file_example_expands() {
        let main = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/multi_file/main.lx"
        );
        let src = std::fs::read_to_string(main).expect("示例入口应存在");
        let (text, _sm) = expand_file(&src, main, &FsResolver).unwrap();
        for f in ["fn tri_area", "fn make_rect", "fn name"] {
            assert!(text.contains(f), "展开后应包含 `{f}`");
        }
    }
}
