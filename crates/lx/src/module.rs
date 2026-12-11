//! 跨文件模块：按 `@` 路径**按需加载**文件，并在文本层拼成 `mod a { mod b { … } }`。
//!
//! 约定（C13.1）：
//! - 目录结构就是模块结构：`a/b.lx` = 模块 `a::b`，`a.lx` = 模块 `a` 自身的项；
//! - 没有 `mod NAME;`，也没有 `mod.lx`——代码里 `@a::b::f`（或 `use @a::b::f;`）第一次出现时，
//!   加载器去找 `a.lx`、`a/b.lx`、`a/b/f.lx`（存在才加载）；没被引用的文件不参与编译；
//! - `self::` / `super::` 引用按当时所在的模块（含 inline `mod`）折算成绝对路径再加载。
//!
//! 展开发生在**文本层**（词法之前），所以 lexer/parser/sema 都按 inline `mod` 处理；
//! 偏移量不再对应原文件，因此同时产出 [`SourceMap`]，诊断据此还原文件名与行号。

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::diagnostics::{line_col, render, Diag, Span};
use crate::lexer::{lex, Tok};

/// 模块文件的定位与读取，抽象出来便于用内存映射写单测。
pub trait Resolver {
    /// 在 `dir` 里找模块 `name` 对应的文件（`dir/name.lx`）。
    fn locate(&self, dir: &str, name: &str) -> Option<String>;
    /// 读取文件内容。
    fn read(&self, path: &str) -> Option<String>;
}

/// 真实文件系统解析：`dir/name.lx`。目录只是命名空间，没有入口文件。
pub struct FsResolver;

impl Resolver for FsResolver {
    fn locate(&self, dir: &str, name: &str) -> Option<String> {
        let cand = format!("{dir}/{name}.lx");
        if std::path::Path::new(&cand).is_file() {
            return Some(cand);
        }
        None
    }
    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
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
}

/// 展开后的合并源码 + 反向映射。用 [`SourceMap::render`] 出诊断即可拿到原文件名与行号。
#[derive(Debug, Clone)]
pub struct SourceMap {
    chunks: Vec<Chunk>,
    root_path: String,
    root_src: String,
}

impl SourceMap {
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

    /// 把合并源码坐标下的诊断翻译回原文件并渲染。
    pub fn render(&self, d: &Diag) -> String {
        match self.lookup(d.span.start) {
            Some(c) => {
                let shift = d.span.start.saturating_sub(c.exp_start) + c.local_start;
                let end_shift = d.span.end.saturating_sub(c.exp_start) + c.local_start;
                let s = shift.min(c.src.len());
                let e = end_shift.max(s).min(c.src.len());
                render(&c.path, &c.src, &Diag::new(d.code, d.msg.clone(), Span::new(s, e)))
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

struct LoadedFile {
    path: String,
    src: Rc<str>,
}

/// 从入口文件出发，按 `@` / `self::` / `super::` 引用按需加载模块文件，
/// 返回合并源码与来源映射。没有依赖（不读 `lx.toml`）时的简写。
pub fn expand_file(
    src: &str,
    path: &str,
    res: &dyn Resolver,
) -> Result<(String, SourceMap), ModuleError> {
    expand_file_with(src, path, res, &BTreeMap::new())
}

/// 带依赖的展开：`deps` 是 `lx.toml [deps]` 里的「别名 → 依赖目录」。
///
/// 依赖的根模块文件是 `<目录>/lib.lx`，其余 `<目录>/a/b.lx` 就是 `<别名>::a::b`；
/// 依赖内部照常用 `@`（指它自己的包根）与 `self::`/`super::`。
pub fn expand_file_with(
    src: &str,
    path: &str,
    res: &dyn Resolver,
    deps: &BTreeMap<String, String>,
) -> Result<(String, SourceMap), ModuleError> {
    let dir = parent_dir(path);
    let mut loaded: BTreeMap<String, LoadedFile> = BTreeMap::new();
    let pkg = Pkg {
        prefix: Vec::new(),
        root: dir,
    };
    load_module(&pkg, &[], path, src, res, deps, &mut loaded, 0)?;

    let mut out = String::new();
    let mut chunks: Vec<Chunk> = Vec::new();
    emit(&[], &loaded, &mut out, &mut chunks);
    Ok((
        out,
        SourceMap {
            chunks,
            root_path: path.to_string(),
            root_src: src.to_string(),
        },
    ))
}

fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(0) => "/".to_string(),
        Some(i) => path[..i].to_string(),
        None => ".".to_string(),
    }
}

/// 模块 `segs` 对应的文件路径：`<root>/<a>/<b>.lx`；根模块没有文件（就是入口文件）。
fn module_file(root: &str, segs: &[String]) -> String {
    format!("{}/{}.lx", root, segs.join("/"))
}

/// 一个包在模块树里的位置：`prefix` 是它在合并源码里的键前缀（入口包为空、
/// 依赖包为 `[别名]`），`root` 是它的文件系统根目录。
struct Pkg {
    prefix: Vec<String>,
    root: String,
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
    deps: &BTreeMap<String, String>,
    loaded: &mut BTreeMap<String, LoadedFile>,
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
        key,
        LoadedFile {
            path: path.to_string(),
            src: Rc::from(src),
        },
    );
    // 包内引用（`@` / `self::` / `super::`）：目标是本包内的模块路径
    for target in scan_refs(src, rel) {
        if target.is_empty() {
            continue;
        }
        if pkg.prefix.is_empty() {
            if let Some(first) = target.first() {
                if deps.contains_key(first) {
                    return Err(ModuleError::new(
                        "LX0279",
                        format!(
                            "模块 `{first}` 与 `lx.toml` 里的依赖别名同名；本地模块和依赖请换一个名字"
                        ),
                        path,
                        src,
                        Span::new(0, 0),
                    ));
                }
            }
        }
        load_target(pkg, &target, path, src, res, deps, loaded, depth)?;
    }
    // 依赖引用：裸首段就是 `[deps]` 里的别名（`json::parse`、`use json::parse;`）
    if pkg.prefix.is_empty() {
        for (alias, rest) in scan_dep_refs(src, deps) {
            let Some(dep_root) = deps.get(&alias) else {
                continue;
            };
            let dep = Pkg {
                prefix: vec![alias.clone()],
                root: dep_root.clone(),
            };
            // 依赖根模块（`lib.lx`）：即使没有这个文件也要占一个锚点节点，
            // 否则 `emit` 找不到 `别名` 这一层。
            if !loaded.contains_key(&alias) {
                let lib = format!("{}/lib.lx", dep.root);
                match res.read(&lib) {
                    Some(text) => {
                        load_module(&dep, &[], &lib, &text, res, deps, loaded, depth + 1)?
                    }
                    None => {
                        loaded.insert(
                            alias.clone(),
                            LoadedFile {
                                path: String::new(),
                                src: Rc::from(""),
                            },
                        );
                    }
                }
            }
            load_target(&dep, &rest, path, src, res, deps, loaded, depth)?;
        }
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
    deps: &BTreeMap<String, String>,
    loaded: &mut BTreeMap<String, LoadedFile>,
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
            Some(t) => load_module(pkg, anc, &acand, &t, res, deps, loaded, depth + 1)?,
            None => {
                loaded.insert(
                    ak,
                    LoadedFile {
                        path: String::new(),
                        src: Rc::from(""),
                    },
                );
            }
        }
    }
    load_module(pkg, target, &cand, &text, res, deps, loaded, depth + 1)
}

/// 扫描源码里「裸首段就是依赖别名」的路径（`json::parse`、`use json::a::b;`）。
/// 返回 `(别名, 别名之后的模块路径)`。
fn scan_dep_refs(src: &str, deps: &BTreeMap<String, String>) -> Vec<(String, Vec<String>)> {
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
        let rest: Vec<String> = segs[1..].to_vec();
        if !out.iter().any(|(a, r)| *a == alias && *r == rest) {
            out.push((alias, rest));
        }
        i = j.max(i + 1);
    }
    out
}

/// 把加载好的模块树拼成 inline `mod` 文本，并记录每段内容的来源。
fn emit(
    segs: &[String],
    loaded: &BTreeMap<String, LoadedFile>,
    out: &mut String,
    chunks: &mut Vec<Chunk>,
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
        out.push_str(&format!("mod {name} {{\n"));
        if !file.is_empty() {
            out.push_str(&format!("// # {file}\n"));
        }
        emit(&child_segs, loaded, out, chunks);
        out.push_str("\n}\n");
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
        if let (Some(Tok::Ident(n)), Some(t)) =
            (toks.get(i + 1).map(|t| &t.tok), toks.get(i + 2))
        {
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
            let cand = format!("{dir}/{name}.lx");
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
            (
                "/p/json/lib.lx",
                "pub fn parse(): i32 { @util::twice() }\n",
            ),
            ("/p/json/util.lx", "pub fn twice(): i32 { 2 }\n"),
        ]);
        let mut deps = BTreeMap::new();
        deps.insert("json".to_string(), "/p/json".to_string());
        let (out, _sm) = expand_file_with(
            "fn main() { println(json::parse()) }\n",
            "/p/main.lx",
            &res,
            &deps,
        )
        .unwrap();
        assert!(out.contains("mod json {"), "依赖应包成 mod json：{out}");
        assert!(out.contains("// # /p/json/lib.lx"), "{out}");
        assert!(out.contains("mod util {"), "{out}");
        assert!(out.contains("// # /p/json/util.lx"), "{out}");
    }

    #[test]
    fn dep_alias_must_not_collide_with_local_mod() {
        let res = map(&[("/p/json/lib.lx", "pub fn parse(): i32 { 1 }\n")]);
        let mut deps = BTreeMap::new();
        deps.insert("json".to_string(), "/p/json".to_string());
        let err = expand_file_with(
            "mod json {\n  pub fn f(): i32 { 1 }\n}\nfn main() { println(@json::f()) }\n",
            "/p/main.lx",
            &res,
            &deps,
        )
        .unwrap_err();
        assert_eq!(err.code, "LX0279");
    }

    #[test]
    fn inline_mod_plus_same_name_file_is_rejected() {
        // 内联 `mod a { … }` 的同时目录里又有 a.lx：两份定义会拼成嵌套 a::a
        let res = map(&[("/p/a.lx", "pub fn f(): i32 { 2 }\n")]);
        let err = expand_file("mod a {\n  pub fn f(): i32 { 1 }\n}\nfn main() { println(@a::f()) }\n", "/p/main.lx", &res)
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
        let (out, _sm) = expand_file("fn main() { println(@geo::area()) }\n", "/p/main.lx", &res)
            .unwrap();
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
        let (out, _sm) = expand_file("fn main() { @my_mod::x::f() }\n", "/p/main.lx", &res).unwrap();
        assert!(out.contains("mod my_mod {"), "{out}");
        assert!(out.contains("mod x {"), "{out}");
        assert!(out.contains("fn f()"), "{out}");
    }

    #[test]
    fn unreferenced_files_are_not_compiled() {
        let res = map(&[("/p/draft.lx", "fn broken( { \n")]);
        let (out, _sm) = expand_file("fn main() {}\n", "/p/main.lx", &res).unwrap();
        assert_eq!(out, "fn main() {}\n");
    }

    #[test]
    fn inline_mod_is_untouched() {
        let res = map(&[]);
        let src = "mod keep { fn f() {} }\n";
        let (out, _sm) = expand_file(src, "/p/main.lx", &res).unwrap();
        assert_eq!(out, src);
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
