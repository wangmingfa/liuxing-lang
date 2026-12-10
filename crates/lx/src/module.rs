//! 跨文件模块：把 `mod NAME;` 展开成 `mod NAME { …子文件内容… }`。
//!
//! 设计取舍：展开发生在**文本层**（词法之前），因此 lexer/parser 与 AST 一行都不用改——
//! A3 已支持的 inline `mod`（sema 递归声明、codegen `flatten_mod_items` 摊平、
//! `m::f` 限定名调用）直接复用。代价是偏移量不再对应原文件，所以展开器同时产出一张
//! [`SourceMap`]：记录"展开后文本的哪一段来自哪个文件的哪一段"，诊断据此还原成
//! 正确的文件名和行号。

use std::rc::Rc;

use crate::diagnostics::{render, Diag, Span};
use crate::lexer::{lex, Tok};

/// 模块文件的定位与读取，抽象出来便于用内存映射写单测。
pub trait Resolver {
    /// 在 `dir` 里找模块 `name` 对应的文件，返回路径。
    fn locate(&self, dir: &str, name: &str) -> Option<String>;
    /// 读取文件内容。
    fn read(&self, path: &str) -> Option<String>;
}

/// 真实文件系统解析：先 `dir/name.lx`，再 `dir/name/mod.lx`。
pub struct FsResolver;

impl Resolver for FsResolver {
    fn locate(&self, dir: &str, name: &str) -> Option<String> {
        for cand in [format!("{dir}/{name}.lx"), format!("{dir}/{name}/mod.lx")] {
            if std::path::Path::new(&cand).is_file() {
                return Some(cand);
            }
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
    /// 与 [`SourceMap::render`] 同一套 lookup 语义；落在 `mod NAME {` 包裹行或
    /// `// # 路径` 标记行上的 span 归到根文件。供 LSP 生成结构化诊断用。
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
}

/// 递归深度上限，防御异常嵌套。
const MAX_DEPTH: usize = 32;

/// 从入口文件出发展开所有 `mod NAME;`，返回合并源码与来源映射。
pub fn expand_file(
    src: &str,
    path: &str,
    res: &dyn Resolver,
) -> Result<(String, SourceMap), ModuleError> {
    let dir = parent_dir(path);
    let (text, chunks) = expand(src, &dir, path, res, &mut Vec::new(), 0)?;
    Ok((
        text,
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

/// 找出所有 `mod NAME;` / `pub mod NAME;`（仅分号形式；inline 块原样保留）。
/// 返回 (起始偏移, 结束偏移, 模块名)。
pub(crate) fn bare_mods(src: &str) -> Vec<(usize, usize, String)> {
    let mut diags = Vec::new();
    let toks = lex(src, &mut diags);
    // 词法错误留给后续正式解析去报，避免重复噪声
    let mut hits = Vec::new();
    let mut i = 0;
    while i + 1 < toks.len() {
        let has_pub = toks[i].tok == Tok::Pub;
        let k = if has_pub { i + 1 } else { i };
        if toks[k].tok != Tok::Mod {
            i += 1;
            continue;
        }
        let name = match toks.get(k + 1) {
            Some(t) => match &t.tok {
                Tok::Ident(n) => n.clone(),
                _ => {
                    i += 1;
                    continue;
                }
            },
            None => break,
        };
        match toks.get(k + 2) {
            Some(s) if s.tok == Tok::Semi => {
                hits.push((toks[i].span.start, s.span.end, name));
                i = k + 3;
            }
            // `mod NAME { ... }` 是 inline 块，原样保留
            _ => i += 1,
        }
    }
    hits
}

/// 展开一个文件，返回合并文本与**相对该文本**的块列表。
fn expand(
    src: &str,
    dir: &str,
    path: &str,
    res: &dyn Resolver,
    stack: &mut Vec<String>,
    depth: usize,
) -> Result<(String, Vec<Chunk>), ModuleError> {
    if depth > MAX_DEPTH {
        return Err(ModuleError::new(
            "LX0271",
            format!("模块嵌套超过 {MAX_DEPTH} 层，疑似循环引用"),
            path,
            src,
            Span::new(0, 0),
        ));
    }
    let hits = bare_mods(src);
    let owned: Rc<str> = Rc::from(src);
    if hits.is_empty() {
        return Ok((
            src.to_string(),
            vec![Chunk {
                exp_start: 0,
                exp_end: src.len(),
                path: path.to_string(),
                src: owned.clone(),
                local_start: 0,
            }],
        ));
    }

    stack.push(path.to_string());
    let mut out = String::new();
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut last = 0usize; // src 里已搬运到的位置

    let run = |out: &mut String, chunks: &mut Vec<Chunk>, from: usize, to: usize| {
        if to > from {
            let exp_start = out.len();
            out.push_str(&src[from..to]);
            chunks.push(Chunk {
                exp_start,
                exp_end: out.len(),
                path: path.to_string(),
                src: owned.clone(),
                local_start: from,
            });
        }
    };

    let result = (|| -> Result<(), ModuleError> {
        for (start, end, name) in &hits {
            run(&mut out, &mut chunks, last, *start);
            let child = match res.locate(dir, name) {
                Some(p) => p,
                None => {
                    return Err(ModuleError::new(
                        "LX0270",
                        format!(
                            "找不到模块 `{name}`：期望 {dir}/{name}.lx 或 {dir}/{name}/mod.lx",
                        ),
                        path,
                        src,
                        Span::new(*start, *end),
                    ))
                }
            };
            if stack.iter().any(|p| *p == child) {
                let mut chain = stack.clone();
                chain.push(child.clone());
                return Err(ModuleError::new(
                    "LX0271",
                    format!("模块循环引用：{}", chain.join(" -> ")),
                    path,
                    src,
                    Span::new(*start, *end),
                ));
            }
            let raw = match res.read(&child) {
                Some(s) => s,
                None => {
                    return Err(ModuleError::new(
                        "LX0270",
                        format!("无法读取模块 `{name}`（`{child}`）"),
                        path,
                        src,
                        Span::new(*start, *end),
                    ))
                }
            };
            let (body, body_chunks) =
                expand(&raw, &parent_dir(&child), &child, res, stack, depth + 1)?;
            // 包成 inline mod；body 在 out 里的起点 = 当前长度 + 前缀长度
            let prefix = format!("mod {name} {{\n// # {child}\n");
            let base = out.len() + prefix.len();
            out.push_str(&prefix);
            out.push_str(&body);
            out.push_str("\n}");
            for c in body_chunks {
                chunks.push(Chunk {
                    exp_start: base + c.exp_start,
                    exp_end: base + c.exp_end,
                    path: c.path,
                    src: c.src,
                    local_start: c.local_start,
                });
            }
            last = *end;
        }
        Ok(())
    })();

    stack.pop();
    result?;
    run(&mut out, &mut chunks, last, src.len());
    Ok((out, chunks))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// 内存文件系统：路径 -> 内容
    struct MapResolver(HashMap<String, String>);

    impl Resolver for MapResolver {
        fn locate(&self, dir: &str, name: &str) -> Option<String> {
            for cand in [format!("{dir}/{name}.lx"), format!("{dir}/{name}/mod.lx")] {
                if self.0.contains_key(&cand) {
                    return Some(cand);
                }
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
    fn loads_sibling_file_into_mod() {
        let res = map(&[("/p/geo.lx", "fn area(): i32 { 12 }\n")]);
        let (out, _sm) = expand_file("mod geo;\nfn main() {}", "/p/main.lx", &res).unwrap();
        assert!(out.contains("mod geo {"), "{out}");
        assert!(out.contains("fn area()"), "{out}");
        assert!(out.contains("// # /p/geo.lx"), "应带来源标记：{out}");
        assert!(bare_mods(&out).is_empty(), "仍有未展开的裸 mod：{out}");
    }

    #[test]
    fn nested_modules_and_dir_layout() {
        let res = map(&[
            ("/p/outer/mod.lx", "mod inner;\nfn helper(): i32 { 5 }\n"),
            ("/p/outer/inner.lx", "fn deep(): i32 { 6 }\n"),
        ]);
        let (out, _sm) = expand_file("mod outer;\n", "/p/main.lx", &res).unwrap();
        assert!(out.contains("fn deep()"), "应递归加载：{out}");
        assert!(out.contains("fn helper()"), "{out}");
        assert!(bare_mods(&out).is_empty(), "{out}");
    }

    #[test]
    fn missing_module_reports_lx0270() {
        let res = map(&[]);
        let e = expand_file("mod nope;\n", "/p/main.lx", &res).unwrap_err();
        assert_eq!(e.code, "LX0270");
        assert!(e.msg.contains("nope"), "{}", e.msg);
        assert_eq!(&e.src[e.span.start..e.span.end], "mod nope;");
    }

    #[test]
    fn cycle_reports_lx0271() {
        let res = map(&[("/p/a.lx", "mod b;\n"), ("/p/b.lx", "mod a;\n")]);
        let e = expand_file("mod a;\n", "/p/main.lx", &res).unwrap_err();
        assert_eq!(e.code, "LX0271");
        assert!(e.msg.contains("循环引用"), "{}", e.msg);
    }

    #[test]
    fn inline_mod_is_untouched() {
        let res = map(&[]);
        let src = "mod keep { fn f() {} }\n";
        let (out, _sm) = expand_file(src, "/p/main.lx", &res).unwrap();
        assert_eq!(out, src);
    }

    #[test]
    fn mod_word_in_comment_or_string_is_ignored() {
        let res = map(&[("/p/util.lx", "fn u() {}\n")]);
        let src = "// mod comment;\nlet s = \"mod fake;\"\nmod util;\n";
        let (out, _sm) = expand_file(src, "/p/main.lx", &res).unwrap();
        assert!(out.contains("fn u()"), "{out}");
        assert!(out.contains("// mod comment;"), "注释不该被展开：{out}");
        assert!(out.contains("\"mod fake;\""), "字符串不该被展开：{out}");
        assert_eq!(out.matches("mod util {").count(), 1, "{out}");
    }

    /// SourceMap 要把合并坐标翻译回原文件的行号。
    #[test]
    fn source_map_restores_child_file_and_line() {
        let res = map(&[("/p/geo.lx", "fn a() {}\nfn b() { oops() }\n")]);
        let (text, sm) = expand_file(
            "mod geo;\nfn main() { geo::b() }\n",
            "/p/main.lx",
            &res,
        )
        .unwrap();
        // 在合并文本里定位 `oops`
        let off = text.find("oops").expect("应有 oops");
        let d = Diag::new("LX0206", "未定义的名字 `oops`", Span::new(off, off + 4));
        let s = sm.render(&d);
        assert!(s.contains("/p/geo.lx"), "应指到子文件：{s}");
        assert!(s.contains(":2:"), "应是子文件第 2 行：{s}");
    }

    /// 仓库里的 examples/multi_file 必须能被真实文件系统解析器展开，
    /// 这样示例一旦漏文件或被改动，测试就会红。
    #[test]
    fn repo_multi_file_example_expands() {
        let main = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/multi_file/main.lx"
        );
        let src = std::fs::read_to_string(main).expect("示例入口应存在");
        let (text, _sm) = expand_file(&src, main, &FsResolver).unwrap();
        for f in ["fn tri_area", "fn make_rect", "fn name()"] {
            assert!(text.contains(f), "展开后应包含 `{f}`");
        }
        assert!(bare_mods(&text).is_empty(), "不应残留裸 mod");
    }

    #[test]
    fn source_map_keeps_root_file_line() {
        let res = map(&[("/p/geo.lx", "fn a() {}\nfn b() {}\nfn c() {}\n")]);
        let (text, sm) = expand_file(
            "mod geo;\nfn main() { nope() }\n",
            "/p/main.lx",
            &res,
        )
        .unwrap();
        let off = text.find("nope").expect("应有 nope");
        let s = sm.render(&Diag::new("LX0206", "x", Span::new(off, off + 4)));
        assert!(s.contains("/p/main.lx"), "应指到主文件：{s}");
        // 主文件里 `fn main` 在第 2 行，不应因展开而漂移
        assert!(s.contains(":2:"), "主文件行号不该漂移：{s}");
    }
}
