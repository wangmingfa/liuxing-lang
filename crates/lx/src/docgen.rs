//! `lx doc`：从源码里的 `///` 文档注释生成 Markdown 手册。
//!
//! 只做语法层的事：逐个文件解析成 AST，按出现顺序把每个项连同它上方的
//! `///` 注释块写成小节。不跑语义分析，也不跨文件展开模块——每个文件独立成节，
//! 手册里看到的就是"这个文件里有什么、怎么用"。
//!
//! ```text
//! /// 三个数求和。
//! pub fn sum3(a: i32, b: i32, c: i32): i32 { a + b + c }
//! ```
//!
//! 生成的节标题就是签名（`### pub fn sum3(a: i32, b: i32, c: i32): i32`），
//! 下方是注释正文。`//` 普通注释不当文档（免得把实现说明混进手册），
//! 空行会断开"注释块与项"的关联；`#[test]` 一类属性行不算断开。

use std::path::Path;

use crate::ast::{
    EnumDecl, FnDecl, FnSig, ImplBlock, Item, Param, SelfKind, StructDecl, TraitDecl,
};
use crate::diagnostics::{self, line_col};
use crate::lexer;
use crate::parser;

/// `lx doc <文件.lx|目录>... [-o <输出.md>]`
///
/// 不给 `-o` 就打到标准输出；给目录时只看该目录下直接的 `*.lx`（不递归），
/// 并且用目录里的 `lx.toml` 的 `[package] name` 当手册标题。
pub fn run(args: &[String]) -> u8 {
    let mut out: Option<String> = None;
    let mut paths: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" => {
                i += 1;
                match args.get(i) {
                    Some(p) => out = Some(p.clone()),
                    None => {
                        eprintln!("error: `-o` 需要一个输出文件路径");
                        return 2;
                    }
                }
            }
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            _ => paths.push(args[i].clone()),
        }
        i += 1;
    }
    if paths.is_empty() {
        eprintln!("error: `doc` 需要一个 `.lx` 文件或包目录");
        return 2;
    }

    let mut files: Vec<String> = Vec::new();
    let mut pkg_name: Option<String> = None;
    for p in &paths {
        if p.ends_with(".lx") {
            files.push(p.clone());
        } else if Path::new(p).is_dir() {
            if pkg_name.is_none() {
                if let Ok(m) = crate::manifest::load_dir(p) {
                    if !m.name.is_empty() {
                        pkg_name = Some(m.name.clone());
                    }
                }
            }
            let mut found: Vec<String> = std::fs::read_dir(p)
                .into_iter()
                .flatten()
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|q| q.extension().map(|x| x == "lx").unwrap_or(false))
                .map(|q| q.to_string_lossy().to_string())
                .collect();
            found.sort();
            if found.is_empty() {
                eprintln!("error: 目录 `{p}` 里没有 `.lx` 文件");
                return 2;
            }
            files.extend(found);
        } else {
            eprintln!("error: 找不到 `{p}`（要 `.lx` 文件或包目录）");
            return 2;
        }
    }

    let mut md = String::new();
    match &pkg_name {
        Some(n) => md.push_str(&format!("# 包 `{n}` 的手册\n\n")),
        None => md.push_str("# 手册\n\n"),
    }
    for f in &files {
        let src = match std::fs::read_to_string(f) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: 无法读取 `{f}`: {e}");
                return 2;
            }
        };
        match docs_for(&src, f) {
            Ok(part) => md.push_str(&part),
            Err(rendered) => {
                eprint!("{rendered}");
                return 1;
            }
        }
    }

    match out {
        Some(p) => {
            if let Err(e) = std::fs::write(&p, &md) {
                eprintln!("error: 无法写入 `{p}`: {e}");
                return 2;
            }
            println!("已写入 {p}");
            0
        }
        None => {
            print!("{md}");
            0
        }
    }
}

/// 一个文件的文档小节；语法有错时把渲染好的诊断整块返回（调用方不再产出文档）。
fn docs_for(src: &str, path: &str) -> Result<String, String> {
    let mut diags = Vec::new();
    let tokens = lexer::lex(src, &mut diags);
    let program = parser::parse_program(&tokens, &mut diags);
    if diagnostics::error_count(&diags) > 0 {
        let mut s = String::new();
        for d in diags.iter().filter(|d| !d.is_warning()) {
            s.push_str(&diagnostics::render(path, src, d));
            s.push('\n');
        }
        return Err(s);
    }

    let lines: Vec<&str> = src.lines().collect();
    let mut out = String::new();
    // `lx doc .` 时路径会带 `./`，标题里去掉它，读起来干净
    let shown = path.strip_prefix("./").unwrap_or(path);
    out.push_str(&format!("## {shown}\n\n"));

    // 文件头的 `//!` 整块当文件说明
    let mut head = String::new();
    for line in &lines {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("//!") {
            head.push_str(rest.strip_prefix(' ').unwrap_or(rest));
            head.push('\n');
        } else if t.is_empty() {
            continue;
        } else {
            break;
        }
    }
    if !head.is_empty() {
        out.push_str(head.trim_end());
        out.push_str("\n\n");
    }

    emit_items(&program.items, &lines, 3, &mut out);
    Ok(out)
}

fn emit_items(items: &[Item], lines: &[&str], level: usize, out: &mut String) {
    for item in items {
        match item {
            Item::Fn(f) => {
                section(out, level, &sig_fn(f), doc_above(lines, f.span.start));
            }
            Item::Struct(s) => {
                section(out, level, &sig_struct(s), doc_above(lines, s.span.start));
                let mut body = String::new();
                for f in &s.fields {
                    body.push_str(&format!(
                        "- {}{}: {}\n",
                        if f.is_pub { "pub " } else { "" },
                        f.name,
                        f.ty.render()
                    ));
                }
                bullets(out, &body);
            }
            Item::Enum(e) => {
                section(out, level, &sig_enum(e), doc_above(lines, e.span.start));
                let mut body = String::new();
                for v in &e.variants {
                    body.push_str(&format!("- `{}`\n", variant_sig(&v.name, &v.fields)));
                }
                bullets(out, &body);
            }
            Item::Trait(t) => {
                section(out, level, &sig_trait(t), String::new());
                let mut body = String::new();
                for m in &t.methods {
                    body.push_str(&format!("- `{}`\n", sig_fnsig(m)));
                }
                bullets(out, &body);
            }
            Item::Impl(i) => {
                section(out, level, &sig_impl(i), String::new());
                // 方法各自成小节（方法体是 `FnDecl`，带 span，能挂上 `///`）
                let methods: Vec<Item> = i.methods.iter().cloned().map(Item::Fn).collect();
                emit_items(&methods, lines, level + 1, out);
            }
            Item::Const(c) => {
                section(
                    out,
                    level,
                    &format!(
                        "{}const {}: {}",
                        if c.is_pub { "pub " } else { "" },
                        c.name,
                        c.ty.render()
                    ),
                    doc_above(lines, c.span.start),
                );
            }
            Item::GlobalLet(g) => {
                let ty = match &g.ty {
                    Some(t) => format!(": {}", t.render()),
                    None => String::new(),
                };
                section(
                    out,
                    level,
                    &format!(
                        "{}let {}{ty}",
                        if g.is_pub { "pub " } else { "" },
                        if g.is_mut {
                            format!("mut {}", g.name)
                        } else {
                            g.name.clone()
                        }
                    ),
                    doc_above(lines, g.span.start),
                );
            }
            Item::Mod(m) => {
                section(
                    out,
                    level,
                    &format!("mod {}", m.name),
                    doc_above(lines, m.span.start),
                );
                if let Some(inner) = &m.items {
                    emit_items(inner, lines, level + 1, out);
                }
            }
            Item::Use(_) => {}
        }
    }
}

fn section(out: &mut String, level: usize, title: &str, doc: String) {
    out.push_str(&format!("{} {title}\n\n", "#".repeat(level.min(6))));
    if !doc.is_empty() {
        out.push_str(&doc);
        out.push_str("\n\n");
    }
}

fn bullets(out: &mut String, body: &str) {
    if !body.is_empty() {
        out.push_str(body);
        out.push('\n');
    }
}

/// 项上方紧邻的 `///` 注释块（`#[…]` 属性行不算断开；空行或别的行就断开）。
fn doc_above(lines: &[&str], offset: usize) -> String {
    let (line, _) = line_col(&lines.join("\n"), offset);
    let mut idx = line.saturating_sub(1); // 0 基，指到项所在行
    while idx > 0 {
        let prev = lines[idx - 1].trim_start();
        if prev.starts_with("#[") {
            idx -= 1;
            continue;
        }
        break;
    }
    let mut picked: Vec<&str> = Vec::new();
    while idx > 0 {
        let prev = lines[idx - 1].trim_start();
        // `////` 是普通注释（画分隔线用），不当文档
        if prev.starts_with("////") {
            break;
        }
        let Some(rest) = prev.strip_prefix("///") else {
            break;
        };
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        picked.push(rest);
        idx -= 1;
    }
    picked.reverse();
    picked.join("\n").trim_end().to_string()
}

fn sig_fn(f: &FnDecl) -> String {
    format!(
        "{}fn {}{}({}){}",
        if f.is_pub { "pub " } else { "" },
        f.name,
        generics_text(&f.generics),
        params_text(&f.params),
        ret_text(&f.ret)
    )
}

fn sig_fnsig(m: &FnSig) -> String {
    format!(
        "fn {}({}){}",
        m.name,
        params_text(&m.params),
        ret_text(&m.ret)
    )
}

fn sig_struct(s: &StructDecl) -> String {
    format!(
        "{}{}struct {}{}",
        if s.is_pub { "pub " } else { "" },
        if s.is_copy { "copy " } else { "" },
        s.name,
        generics_text(&s.generics)
    )
}

fn sig_enum(e: &EnumDecl) -> String {
    format!(
        "{}{}enum {}{}",
        if e.is_pub { "pub " } else { "" },
        if e.is_copy { "copy " } else { "" },
        e.name,
        generics_text(&e.generics)
    )
}

fn sig_trait(t: &TraitDecl) -> String {
    format!("{}trait {}", if t.is_pub { "pub " } else { "" }, t.name)
}

fn sig_impl(i: &ImplBlock) -> String {
    // `impl<T: Ord> Vec<T>`：把声明的泛型参数（含界限）原样带回，别丢信息
    let gens = if i.generics.is_empty() {
        String::new()
    } else {
        let parts: Vec<String> = i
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
    match &i.trait_path {
        Some(t) => format!("impl{gens} {} for {}", t.join("::"), i.target.render()),
        None => format!("impl{gens} {}", i.target.render()),
    }
}

fn variant_sig(name: &str, fields: &crate::ast::VariantFields) -> String {
    use crate::ast::VariantFields;
    match fields {
        VariantFields::Unit => name.to_string(),
        VariantFields::Tuple(ts) => format!(
            "{}({})",
            name,
            ts.iter().map(|t| t.render()).collect::<Vec<_>>().join(", ")
        ),
        VariantFields::Struct(fs) => format!(
            "{} {{ {} }}",
            name,
            fs.iter()
                .map(|f| format!("{}: {}", f.name, f.ty.render()))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn generics_text(gs: &[crate::ast::GenericParam]) -> String {
    if gs.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = gs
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
}

fn params_text(ps: &[Param]) -> String {
    ps.iter().map(param_text).collect::<Vec<_>>().join(", ")
}

fn param_text(p: &Param) -> String {
    if let Some(kind) = p.self_kind {
        return match kind {
            SelfKind::Value => {
                if p.is_mut {
                    "mut self".to_string()
                } else {
                    "self".to_string()
                }
            }
            SelfKind::Ref => "&self".to_string(),
            SelfKind::RefMut => "&mut self".to_string(),
            // `Self` 出现在函数签名里的静态接收者（构造/取类型用）目前只是占位
            SelfKind::Static => "Self".to_string(),
        };
    }
    let name = p.name.clone().unwrap_or_else(|| "_".to_string());
    match &p.ty {
        Some(t) => format!("{}: {}", name, t.render()),
        None => name,
    }
}

fn ret_text(r: &Option<crate::ast::Type>) -> String {
    match r {
        Some(t) => format!(": {}", t.render()),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(src: &str) -> String {
        docs_for(src, "t.lx").expect("语法应通过")
    }

    #[test]
    fn renders_items_with_doc_comments() {
        let md = doc("//! 示例模块的说明。\n\
             \n\
             /// 三个数求和。\n\
             /// 第二行。\n\
             pub fn sum3(a: i32, b: i32, c: i32): i32 {\n\
                 a + b + c\n\
             }\n\
             \n\
             /// 点。\n\
             pub struct Point<T> {\n\
                 pub x: T,\n\
                 y: i32,\n\
             }\n\
             \n\
             enum Color {\n\
                 Red,\n\
                 Rgb(i32, i32, i32),\n\
                 Named { r: i32 },\n\
             }\n");
        assert!(md.contains("## t.lx"), "{md}");
        assert!(md.contains("示例模块的说明。"), "文件级 //! 要带上：{md}");
        assert!(
            md.contains("### pub fn sum3(a: i32, b: i32, c: i32): i32"),
            "签名要完整：{md}"
        );
        assert!(
            md.contains("三个数求和。\n第二行。"),
            "多行注释要保留换行：{md}"
        );
        assert!(md.contains("### pub struct Point<T>"), "{md}");
        assert!(md.contains("- pub x: T"), "pub 字段要标出来：{md}");
        assert!(md.contains("- y: i32"), "{md}");
        assert!(md.contains("- `Red`"), "{md}");
        assert!(md.contains("- `Rgb(i32, i32, i32)`"), "{md}");
        assert!(md.contains("- `Named { r: i32 }`"), "{md}");
    }

    #[test]
    fn plain_comments_and_blank_lines_do_not_attach() {
        let md = doc("// 普通注释不算文档。\n\
             fn a() { }\n\
             \n\
             /// 这条注释上面有空行，挂不到 b 上。\n\
             \n\
             fn b() { }\n\
             \n\
             /// 被属性隔开仍然算 c 的。\n\
             #[test]\n\
             fn c() { }\n");
        assert!(!md.contains("普通注释"), "`//` 不该进手册：{md}");
        assert!(!md.contains("挂不到 b 上"), "空行要断开：{md}");
        assert!(md.contains("被属性隔开仍然算 c 的。"), "{md}");
        assert!(md.contains("### fn c()"), "{md}");
    }

    #[test]
    fn impl_methods_get_their_own_sections() {
        let md = doc("struct P { x: i32 }\n\
             \n\
             impl P {\n\
                 /// 取 x。\n\
                 fn get(&self): i32 {\n\
                     self.x\n\
                 }\n\
             }\n");
        assert!(md.contains("### impl P"), "{md}");
        assert!(
            md.contains("#### fn get(&self): i32"),
            "方法要比 impl 低一级：{md}"
        );
        assert!(md.contains("取 x。"), "{md}");
    }

    #[test]
    fn four_slashes_is_not_a_doc_comment() {
        let md = doc("//// 分隔线\nfn a() { }\n");
        assert!(!md.contains("分隔线"), "`////` 不该进手册：{md}");
    }

    #[test]
    fn syntax_error_is_reported_instead_of_docs() {
        let e = docs_for("fn (", "bad.lx").unwrap_err();
        assert!(e.contains("bad.lx"), "{e}");
    }
}
