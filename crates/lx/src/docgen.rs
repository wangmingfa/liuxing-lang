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
//!
//! `--strict` 额外扫一遍源码里的 `pub` 项：缺 `///` 的给 `W0120` 告警写到
//! stderr；只告警不阻断（退出码仍是 0），手册内容与不带 `--strict` 时一致。

use std::path::Path;

use crate::ast::{
    EnumDecl, FnDecl, FnSig, ImplBlock, Item, Param, SelfKind, StructDecl, TraitDecl, TypeAliasDecl,
};
use crate::diagnostics::{self, Diag, line_col};
use crate::lexer::{self, Tok};
use crate::parser;

/// `lx doc <文件.lx|目录>... [-o <输出.md>] [--strict]`
///
/// 不给 `-o` 就打到标准输出；给目录时只看该目录下直接的 `*.lx`（不递归），
/// 并且用目录里的 `lx.toml` 的 `[package] name` 当手册标题。
/// `--strict` 只加告警（stderr），不改变手册内容与退出码。
pub fn run(args: &[String]) -> u8 {
    let mut out: Option<String> = None;
    let mut strict = false;
    let mut paths: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--strict" => strict = true,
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

    // 先收集每个文件的文档段，再从标题行生成目录（索引页）。
    // 目录锚点直接由实际生成的标题文字算出，保证链接与标题一一对应。
    let mut parts: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for f in &files {
        let src = match std::fs::read_to_string(f) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: 无法读取 `{f}`: {e}");
                return 2;
            }
        };
        if strict {
            for d in missing_doc_diags(&src) {
                warnings.push(diagnostics::render_terminal(f, &src, &d));
            }
        }
        match docs_for(&src, f) {
            Ok(part) => parts.push(part),
            Err(rendered) => {
                eprint!("{rendered}");
                return 1;
            }
        }
    }

    // 告警只进 stderr，不影响手册内容与退出码（先告警不阻断，见看板 lint 线）。
    for w in &warnings {
        eprintln!("{w}\n");
    }
    if !warnings.is_empty() {
        eprintln!(
            "{} 个 pub 项缺少文档注释（`lx doc` 告警，不阻断）",
            warnings.len()
        );
    }

    let mut md = String::new();
    match &pkg_name {
        Some(n) => md.push_str(&format!("# 包 `{n}` 的手册\n\n")),
        None => md.push_str("# 手册\n\n"),
    }
    md.push_str(&build_toc(&parts));
    for part in &parts {
        md.push_str(part);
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

/// GitHub 风格锚点：小写、空白换 `-`、去掉标点（保留 Unicode 字母/数字、`-`、`_`）。
/// 用于对 `docs_for` 生成的标题文字生成 Markdown 跳转锚点。
fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in text.trim().chars() {
        if ch.is_whitespace() {
            if !last_dash && !out.is_empty() {
                out.push('-');
                last_dash = true;
            }
        } else if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_lowercase().next().unwrap_or(ch));
            last_dash = ch == '-';
        }
        // 其余标点（反引号、尖括号、括号、冒号、点、斜杠…）一律丢弃
    }
    out.trim_matches('-').to_string()
}

/// 从所有文件文档段里抽标题，生成开头的目录（索引页）。
/// `## file` 是一级条目，其下 `### 签名` 是二级条目；条目链接到对应锚点。
/// 若没有任何 `##` 标题（例如只有诊断错误段），返回空串。
fn build_toc(parts: &[String]) -> String {
    let mut out = String::new();
    let mut any = false;
    // GitHub 对重复标题的锚点追加 -1/-2…，目录必须同规则才能对上正文。
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    fn anchor(base: &str, seen: &mut std::collections::HashMap<String, usize>) -> String {
        if base.is_empty() {
            return String::new();
        }
        let n = seen.entry(base.to_string()).or_insert(0);
        let a = if *n == 0 {
            base.to_string()
        } else {
            format!("{base}-{n}")
        };
        *n += 1;
        a
    }
    for part in parts {
        for line in part.lines() {
            if let Some(title) = line.strip_prefix("## ") {
                // 文件级：只有一份文档段时也值得给目录（文件下可能有多个项）
                if !any {
                    out.push_str("## 目录\n\n");
                }
                any = true;
                out.push_str(&format!(
                    "- [{}](#{})\n",
                    title,
                    anchor(&slug(title), &mut seen)
                ));
            } else if let Some(title) = line.strip_prefix("### ") {
                out.push_str(&format!(
                    "  - [{}](#{})\n",
                    title,
                    anchor(&slug(title), &mut seen)
                ));
            }
        }
    }
    if any {
        out.push('\n');
    }
    out
}

/// 一个文件的文档小节；语法有错时把渲染好的诊断整块返回（调用方不再产出文档）。
fn docs_for(src: &str, path: &str) -> Result<String, String> {
    let mut diags = Vec::new();
    let tokens = lexer::lex(src, &mut diags);
    let program = parser::parse_program(&tokens, &mut diags);
    if diagnostics::error_count(&diags) > 0 {
        let mut s = String::new();
        for d in diags.iter().filter(|d| !d.is_warning()) {
            s.push_str(&diagnostics::render_terminal(path, src, d));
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
                // `#[derive(...)]` 展开出来的合成 impl 不在手册里重复展示
                if i.derived {
                    continue;
                }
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
            Item::TypeAlias(t) => {
                section(
                    out,
                    level,
                    &sig_type_alias(t),
                    doc_above(lines, t.span.start),
                );
            }
            Item::ExternType(t) => {
                section(
                    out,
                    level,
                    &format!(
                        "{}extern type {}{};",
                        if t.is_pub { "pub " } else { "" },
                        t.name,
                        if t.generics.is_empty() {
                            String::new()
                        } else {
                            format!(
                                "<{}>",
                                t.generics
                                    .iter()
                                    .map(|g| g.name.clone())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        }
                    ),
                    doc_above(lines, t.span.start),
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
            Item::Use(u) if u.is_pub => {
                let shown = if u.path.first().map(String::as_str) == Some("@") {
                    format!("@{}", u.path[1..].join("::"))
                } else {
                    u.path.join("::")
                };
                let mut sig = format!("pub use {shown}");
                if let Some(a) = &u.alias {
                    sig.push_str(&format!(" as {a}"));
                }
                sig.push(';');
                section(out, level, &sig, doc_above(lines, u.span.start));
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

/// 项上方紧邻的 `///` 注释块的正文（`#[…]` 属性行不算断开；空行或别的行就断开）。
fn doc_above(lines: &[&str], offset: usize) -> String {
    doc_block_above(lines, offset)
        .join("\n")
        .trim_end()
        .to_string()
}

/// 抽 `doc_above` 的行收集部分：返回紧邻的 doc 行正文（已去 `/// ` 前缀、按源码顺序）。
/// 与 `doc_above` 的唯一差别是不合并成串——lint 只需判断"有没有 doc 块"，
/// 空 `///` 占位也算存在（正文是空串），这样"显式留空占位"不会被当成缺文档。
fn doc_block_above<'a>(lines: &'a [&'a str], offset: usize) -> Vec<&'a str> {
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
    picked
}

/// `--strict`：扫源码里所有 `pub` 顶层项（含 `impl` 内 pub 方法），缺 `///` 的给
/// `W0120` 告警。走一遍 lexer token 找 `pub` 起点，不碰 parser/AST——这样 trait
/// 这种 AST 里没 span 的项也能定位。`pub` 字段不单独算项（跟随 struct 的文档即可）。
fn missing_doc_diags(src: &str) -> Vec<Diag> {
    let lines: Vec<&str> = src.lines().collect();
    let mut diags = Vec::new();
    let tokens = lexer::lex(src, &mut diags);
    // 有词法错误就不报缺文档（先让语法错误说话），免得噪音掩盖真问题
    if diagnostics::error_count(&diags) > 0 {
        return Vec::new();
    }

    // 找 `pub` token 后面紧跟的项关键字位置。`pub` 之后可能的修饰：
    // `async` / `blocking` / `copy` / `unsafe` / `share`（share 是上下文键，落到 Ident）。
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].tok != Tok::Pub {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        // `pub(all)` 的括号参数不算修饰关键字，跳过 `( all )`
        if j < tokens.len() && tokens[j].tok == Tok::LParen {
            j += 1;
            if j < tokens.len() && matches!(&tokens[j].tok, Tok::Ident(s) if s == "all") {
                j += 1;
            }
            if j < tokens.len() && tokens[j].tok == Tok::RParen {
                j += 1;
            }
        }
        // 跳过 pub 与项关键字之间的修饰 token
        while j < tokens.len()
            && matches!(
                tokens[j].tok,
                Tok::Async | Tok::Blocking | Tok::Copy | Tok::Unsafe
            )
        {
            j += 1;
        }
        if j < tokens.len() && matches!(&tokens[j].tok, Tok::Ident(s) if s == "share") {
            j += 1;
        }
        // 项起点是这一行的 pub token（doc_above 从 pub 所在行往上找注释）。
        // `type` 是上下文关键字，在 token 流里是 Ident("type") + 标识符。
        let is_type_alias = j + 1 < tokens.len()
            && matches!(&tokens[j].tok, Tok::Ident(s) if s == "type")
            && matches!(tokens[j + 1].tok, Tok::Ident(_));
        let is_item = is_type_alias
            || (j < tokens.len()
                && matches!(
                    tokens[j].tok,
                    Tok::Fn | Tok::Struct | Tok::Enum | Tok::Trait | Tok::Const | Tok::Let
                ));
        if is_item && doc_block_above(&lines, tokens[i].span.start).is_empty() {
            let kind = if is_type_alias {
                "type"
            } else {
                tokens[j].tok.text()
            };
            diags.push(Diag::new(
                "W0120",
                format!("pub {kind} 缺少文档注释；无话可写请放一行空的 `///` 占位"),
                crate::diagnostics::Span::new(tokens[i].span.start, tokens[i].span.end),
            ));
        }
        i += 1;
    }
    diags
}

fn sig_type_alias(t: &TypeAliasDecl) -> String {
    format!(
        "{}type {} = {}",
        if t.is_pub { "pub " } else { "" },
        t.name,
        t.ty.render()
    )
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
    let kw = if m.is_async {
        "async "
    } else if m.is_blocking {
        "blocking "
    } else {
        ""
    };
    format!(
        "{kw}fn {}{}({}){}",
        m.name,
        generics_text(&m.generics),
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
                            .map(|b| b.render())
                            .collect::<Vec<_>>()
                            .join(" + ")
                    )
                }
            })
            .collect();
        format!("<{}>", parts.join(", "))
    };
    match &i.trait_path {
        Some(t) => format!("impl{gens} {} for {}", t.render(), i.target.render()),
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
                .map(|f| format!(
                    "{}{}: {}",
                    if f.is_pub { "pub " } else { "" },
                    f.name,
                    f.ty.render()
                ))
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
                        .map(|b| b.render())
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

    // ---- `--strict`：pub 项缺文档告警（W0120）--------------------------------

    #[test]
    fn strict_flags_pub_items_without_docs() {
        let src = "\
             pub fn a() { }\n\
             pub struct S { x: i32 }\n\
             pub enum E { A }\n\
             pub trait T { fn m(); }\n\
             pub const C: i32 = 1;\n\
             pub let g: i32 = 2;\n";
        let ds = missing_doc_diags(src);
        assert_eq!(ds.len(), 6, "六个 pub 项都该告警：{ds:?}");
        assert!(ds.iter().all(|d| d.code == "W0120"), "{ds:?}");
        let codes = ds.iter().map(|d| d.msg.clone()).collect::<Vec<_>>();
        assert!(codes.iter().any(|m| m.contains("pub fn")), "{codes:?}");
        assert!(codes.iter().any(|m| m.contains("pub trait")), "{codes:?}");
    }

    #[test]
    fn strict_kinds_private_and_empty_placeholder() {
        let src = "\
             fn private() { }\n\
             /// 有文档。\n\
             pub fn documented() { }\n\
             ///\n\
             pub fn placeholder() { }\n\
             #[test]\n\
             /// 属性隔开仍算有文档。\n\
             pub fn attributed() { }\n";
        let ds = missing_doc_diags(src);
        assert!(
            ds.is_empty(),
            "私有/有文档/空占位/属性隔开都不该告警：{ds:?}"
        );
    }

    #[test]
    fn strict_recognizes_pub_all_items() {
        let src = "\
             /// 有文档。\n\
             pub(all) struct S { x: i32 }\n\
             pub(all) enum E { A { y: i32 } }\n";
        let ds = missing_doc_diags(src);
        assert_eq!(ds.len(), 1, "只有没文档的 pub(all) enum 告警：{ds:?}");
        assert!(ds[0].msg.contains("pub enum"), "{:?}", ds[0]);
    }

    #[test]
    fn strict_catches_pub_methods_in_impl() {
        let src = "\
             /// 类型说明。\n\
             pub struct S { x: i32 }\n\
             impl S {\n\
                 /// 取 x。\n\
                 pub fn get(&self): i32 { self.x }\n\
                 pub fn bad(&self): i32 { 0 }\n\
             }\n";
        let ds = missing_doc_diags(src);
        assert_eq!(ds.len(), 1, "只有 impl 里那个没文档的 pub fn 告警：{ds:?}");
        assert!(ds[0].msg.contains("pub fn"), "{:?}", ds[0]);
    }

    #[test]
    fn strict_respects_attribute_and_blank_line_boundary() {
        let src = "\
             /// 这条挂到 a 上。\n\
             #[test]\n\
             pub fn a() { }\n\
             /// 空行断开，b 没文档。\n\
             \n\
             pub fn b() { }\n";
        let ds = missing_doc_diags(src);
        assert_eq!(ds.len(), 1, "只有 b 告警：{ds:?}");
    }

    #[test]
    fn slug_matches_github_style_anchors() {
        assert_eq!(slug("fn add(a: i32, b: i32): i32"), "fn-adda-i32-b-i32-i32");
        assert_eq!(slug("pub struct Point<T>"), "pub-struct-pointt");
        assert_eq!(slug("  多个   空格  "), "多个-空格");
        assert_eq!(slug("`code` & <T>"), "code-t");
    }

    #[test]
    fn build_toc_links_files_and_items() {
        let parts = vec![
            "## a.lx\n\n### fn foo()\n\n### struct Bar\n".to_string(),
            "## b.lx\n\n### fn baz()\n".to_string(),
        ];
        let toc = build_toc(&parts);
        assert!(toc.starts_with("## 目录\n\n"), "{toc}");
        assert!(toc.contains("- [a.lx](#alx)"), "{toc}");
        assert!(toc.contains("  - [fn foo()](#fn-foo)"), "{toc}");
        assert!(toc.contains("  - [struct Bar](#struct-bar)"), "{toc}");
        assert!(toc.contains("- [b.lx](#blx)"), "{toc}");
        // 只有一个 目录 标题（不重复）
        assert_eq!(toc.matches("## 目录").count(), 1);
    }

    #[test]
    fn build_toc_dedups_repeated_anchor() {
        // 两个文件都有 fn main()：第二个锚点应是 fn-main-1（同 GitHub 规则）
        let parts = vec![
            "## a.lx\n\n### fn main()\n".to_string(),
            "## b.lx\n\n### fn main()\n".to_string(),
        ];
        let toc = build_toc(&parts);
        assert!(toc.contains("  - [fn main()](#fn-main)"), "{toc}");
        assert!(toc.contains("  - [fn main()](#fn-main-1)"), "{toc}");
    }

    #[test]
    fn build_toc_empty_on_no_headings() {
        assert_eq!(build_toc(&[]), "");
        assert_eq!(build_toc(&["some text\n".to_string()]), "");
    }
}
