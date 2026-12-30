//! `.lxpkg`：预编译包 MVP。
//!
//! MVP 只支持**纯 Lx、单文件、无依赖、无 FFI、无泛型/ trait/全局变量**的库包：
//! - `lx pack <包目录>` 把库包编译成预编译对象，并生成一份只含公开声明的接口 stub；
//! - 接口 stub 用 `#[lxpkg]` 标记“有 Lx ABI、无函数体”的函数/方法，消费方仍用
//!   普通 Lx 语法做类型检查，codegen 只发射原型，链接预编译对象；
//! - 消费方在 `lx.toml` 里写 `alias = { lxpkg = "path/to/foo.lxpkg" }`，依赖别名
//!   必须等于包名（MVP 直接复用现有包前缀/符号命名，不做符号重映射）。
//!
//! 归档格式是带 magic 和 FNV-1a 校验的简单二进制容器，零额外依赖：
//! ```text
//! "LXPACK1\n" + u32 meta_len + meta + u32 file_count +
//! (u32 path_len + path + u64 data_len + data)* + u64 checksum
//! ```

use std::path::{Path, PathBuf};

use crate::ast::{ExprKind, Item, Type};
use crate::diagnostics::Diag;
use crate::manifest::ManifestError;

const MAGIC: &[u8] = b"LXPACK1\n";
const ARCHIVE_FORMAT: &str = "lxpkg-v1";

/// 预编译包元数据（`meta` 段的 `key=value` 行）。
#[derive(Debug, Clone, Default)]
pub struct LxPkgMeta {
    pub name: String,
    pub version: String,
    pub target: String,
    pub abi: String,
    pub object: String,
}

/// 依赖节点上记录的预编译信息。
#[derive(Debug, Clone, Default)]
pub struct PrebuiltPkg {
    pub archive: String,
    pub hash: String,
    pub target: String,
    pub objects: Vec<String>,
}

/// 抽取后的结果：包根目录 + 元数据 + 预编译对象绝对路径。
pub struct ExtractedPkg {
    pub dir: String,
    pub meta: LxPkgMeta,
    pub hash: String,
    pub objects: Vec<String>,
}

fn fnv64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn put_u32(out: &mut Vec<u8>, v: usize) {
    out.extend_from_slice(&(v as u32).to_le_bytes());
}

fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn get_u32(data: &[u8], pos: &mut usize) -> Result<usize, String> {
    let b = data
        .get(*pos..pos.checked_add(4).ok_or("偏移溢出")?)
        .ok_or("归档被截断")?;
    *pos += 4;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

fn get_u64(data: &[u8], pos: &mut usize) -> Result<u64, String> {
    let b = data
        .get(*pos..pos.checked_add(8).ok_or("偏移溢出")?)
        .ok_or("归档被截断")?;
    *pos += 8;
    let mut arr = [0u8; 8];
    arr.copy_from_slice(b);
    Ok(u64::from_le_bytes(arr))
}

fn get_bytes<'a>(data: &'a [u8], pos: &mut usize, len: usize) -> Result<&'a [u8], String> {
    let end = pos.checked_add(len).ok_or("偏移溢出")?;
    let b = data.get(*pos..end).ok_or("归档被截断")?;
    *pos = end;
    Ok(b)
}

fn valid_rel_path(p: &str) -> bool {
    !p.is_empty()
        && !p.starts_with('/')
        && !p.contains('\\')
        && p.split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

/// 写一个 `.lxpkg` 归档。`files` 的路径必须是安全相对路径。
pub fn encode_archive(meta: &LxPkgMeta, files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    if meta.name.is_empty() {
        return Err("lxpkg 元数据缺少 `name`".to_string());
    }
    let meta_text = format!(
        "format={}\nname={}\nversion={}\ntarget={}\nabi={}\nobject={}\n",
        ARCHIVE_FORMAT, meta.name, meta.version, meta.target, meta.abi, meta.object
    );
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    put_u32(&mut out, meta_text.len());
    out.extend_from_slice(meta_text.as_bytes());
    put_u32(&mut out, files.len());
    for (path, data) in files {
        if !valid_rel_path(path) {
            return Err(format!("非法归档路径：`{path}`"));
        }
        put_u32(&mut out, path.len());
        out.extend_from_slice(path.as_bytes());
        put_u64(&mut out, data.len() as u64);
        out.extend_from_slice(data);
    }
    let sum = fnv64(&out);
    put_u64(&mut out, sum);
    Ok(out)
}

/// 解码并校验归档。
pub fn decode_archive(data: &[u8]) -> Result<(LxPkgMeta, Vec<(String, Vec<u8>)>), String> {
    if data.len() < MAGIC.len() + 8 {
        return Err("文件太小，不是有效的 `.lxpkg`".to_string());
    }
    if &data[..MAGIC.len()] != MAGIC {
        return Err("不是 `.lxpkg` 归档（magic 不匹配）".to_string());
    }
    let body_end = data.len() - 8;
    let expect = fnv64(&data[..body_end]);
    let got = u64::from_le_bytes(data[body_end..].try_into().unwrap());
    if expect != got {
        return Err("`.lxpkg` 归档校验和错误（文件损坏或被修改）".to_string());
    }
    let mut pos = MAGIC.len();
    let meta_len = get_u32(data, &mut pos)?;
    let meta_text = String::from_utf8(get_bytes(data, &mut pos, meta_len)?.to_vec())
        .map_err(|_| "lxpkg 元数据不是 UTF-8".to_string())?;
    let mut meta = LxPkgMeta::default();
    for line in meta_text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "format" if v.trim() != ARCHIVE_FORMAT => {
                return Err(format!("不支持的 lxpkg 格式 `{}`", v.trim()));
            }
            "name" => meta.name = v.trim().to_string(),
            "version" => meta.version = v.trim().to_string(),
            "target" => meta.target = v.trim().to_string(),
            "abi" => meta.abi = v.trim().to_string(),
            "object" => meta.object = v.trim().to_string(),
            _ => {}
        }
    }
    if meta.name.is_empty() {
        return Err("lxpkg 元数据缺少包名".to_string());
    }
    if meta.abi.is_empty() {
        return Err("lxpkg 元数据缺少编译器 ABI 指纹".to_string());
    }
    let count = get_u32(data, &mut pos)?;
    let mut files = Vec::with_capacity(count);
    for _ in 0..count {
        let plen = get_u32(data, &mut pos)?;
        let p = String::from_utf8(get_bytes(data, &mut pos, plen)?.to_vec())
            .map_err(|_| "lxpkg 文件路径不是 UTF-8".to_string())?;
        if !valid_rel_path(&p) {
            return Err(format!("非法归档路径：`{p}`"));
        }
        let dlen = get_u64(data, &mut pos)?;
        let dlen = usize::try_from(dlen).map_err(|_| "归档条目过大".to_string())?;
        let bytes = get_bytes(data, &mut pos, dlen)?.to_vec();
        files.push((p, bytes));
    }
    if pos != body_end {
        return Err("lxpkg 归档末尾有多余数据".to_string());
    }
    Ok((meta, files))
}

fn toml_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 抽取 `.lxpkg` 到缓存目录，校验 ABI 指纹与目标平台。返回抽取目录与对象路径。
pub fn extract(archive_path: &str) -> Result<ExtractedPkg, ManifestError> {
    let bytes = std::fs::read(archive_path).map_err(|e| {
        ManifestError::new(
            "LX0400",
            archive_path,
            format!("无法读取预编译包 `{archive_path}`：{e}"),
        )
    })?;
    let hash = format!("{:016x}", fnv64(&bytes));
    let (meta, files) =
        decode_archive(&bytes).map_err(|msg| ManifestError::new("LX0400", archive_path, msg))?;
    let want_abi = crate::compiler_fingerprint();
    if meta.abi != want_abi {
        return Err(ManifestError::new(
            "LX0401",
            archive_path,
            format!(
                "预编译包 `{}` 的编译器 ABI 指纹不匹配：包为 `{}`，当前 lx 为 `{want_abi}`；请用当前 lx 重新 `lx pack`",
                meta.name, meta.abi
            ),
        ));
    }
    let host = crate::buildcfg::Target::resolve(None).triple();
    if meta.target != host {
        return Err(ManifestError::new(
            "LX0401",
            archive_path,
            format!(
                "预编译包 `{}` 的目标平台是 `{}`，当前目标为 `{host}`（MVP 暂不支持跨平台预编译包）",
                meta.name, meta.target
            ),
        ));
    }
    let cache = crate::cachepaths::dir("LX_LXPKG_CACHE_DIR", "lxpkg/v1")
        .join(format!("{}-{}", meta.name, hash));
    let done = cache.join(".done");
    let object_paths: Vec<String> = if meta.object.is_empty() {
        Vec::new()
    } else {
        vec![crate::paths::join(&cache.to_string_lossy(), &meta.object)]
    };
    if done.is_file() && object_paths.iter().all(|p| Path::new(p).is_file()) {
        return Ok(ExtractedPkg {
            dir: cache.to_string_lossy().into_owned(),
            meta,
            hash,
            objects: object_paths,
        });
    }
    let tmp = PathBuf::from(format!(
        "{}.tmp.{}",
        cache.to_string_lossy(),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| {
        ManifestError::new(
            "LX0400",
            archive_path,
            format!("无法创建预编译包缓存目录 `{}`：{e}", tmp.display()),
        )
    })?;
    let write_err = |e: std::io::Error| {
        ManifestError::new("LX0400", archive_path, format!("写入预编译包缓存失败：{e}"))
    };
    // 生成接口包的 lx.toml，让它看起来就是一个普通单文件库包。
    let mut man = String::new();
    man.push_str("[package]\n");
    man.push_str(&format!("name = \"{}\"\n", toml_escape(&meta.name)));
    if !meta.version.is_empty() {
        man.push_str(&format!("version = \"{}\"\n", toml_escape(&meta.version)));
    }
    man.push_str("kind = \"lib\"\n\n[lib]\npath = \"lib.lx\"\n");
    std::fs::write(tmp.join("lx.toml"), man).map_err(write_err)?;
    for (p, data) in &files {
        let out = tmp.join(p);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(write_err)?;
        }
        std::fs::write(&out, data).map_err(write_err)?;
    }
    std::fs::write(tmp.join(".done"), b"").map_err(write_err)?;
    if std::fs::rename(&tmp, &cache).is_err() {
        // 并发抽取时另一个进程可能已经落好；存在即复用。
        if !cache.join(".done").is_file() {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(ManifestError::new(
                "LX0400",
                archive_path,
                format!("无法安装预编译包缓存目录 `{}`", cache.display()),
            ));
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
    let objects = if meta.object.is_empty() {
        Vec::new()
    } else {
        vec![crate::paths::join(&cache.to_string_lossy(), &meta.object)]
    };
    Ok(ExtractedPkg {
        dir: cache.to_string_lossy().into_owned(),
        meta,
        hash,
        objects,
    })
}

// ---------------------------------------------------------------------------
// 接口 stub 生成
// ---------------------------------------------------------------------------

fn bad(msg: impl Into<String>) -> String {
    msg.into()
}

fn check_public_ty(t: &Type, where_: &str) -> Result<String, String> {
    match t {
        Type::Dyn(_) => Err(bad(format!(
            "{where_}: MVP 暂不支持 `dyn` trait 类型出现在预编译包公开签名中"
        ))),
        Type::Array { elem, len } => {
            check_public_ty(elem, where_)?;
            if !matches!(len.kind, ExprKind::Int { .. }) {
                return Err(bad(format!("{where_}: MVP 暂不支持非常量长度数组类型")));
            }
            Ok(t.render())
        }
        Type::Ref { inner, .. } => {
            check_public_ty(inner, where_)?;
            Ok(t.render())
        }
        Type::Slice(inner) => {
            check_public_ty(inner, where_)?;
            Ok(t.render())
        }
        Type::Tuple(items) => {
            for x in items {
                check_public_ty(x, where_)?;
            }
            Ok(t.render())
        }
        Type::Fn { params, ret, .. } => {
            for x in params {
                check_public_ty(x, where_)?;
            }
            if let Some(r) = ret {
                check_public_ty(r, where_)?;
            }
            Ok(t.render())
        }
        Type::Path { args, .. } => {
            for a in args {
                check_public_ty(a, where_)?;
            }
            Ok(t.render())
        }
        Type::Raise { base, .. } => {
            check_public_ty(base, where_)?;
            Err(bad(format!("{where_}: `raise E` 只能出现在函数返回类型位")))
        }
        Type::Never => Ok(t.render()),
    }
}

/// 返回类型位额外允许 `T raise E` / `T raise?`（错误类型同样需是公开可表达的普通类型）。
fn check_return_ty(t: &Type, where_: &str) -> Result<String, String> {
    match t {
        Type::Raise { base, err } => {
            if matches!(&**base, Type::Raise { .. }) {
                return Err(bad(format!("{where_}: 不支持嵌套的 `raise` 返回类型")));
            }
            check_public_ty(base, where_)?;
            if let crate::ast::RaiseAnn::Concrete(e) = err {
                check_public_ty(e, where_)?;
            }
            Ok(t.render())
        }
        other => check_public_ty(other, where_),
    }
}

fn render_param(p: &crate::ast::Param, where_: &str) -> Result<String, String> {
    if let Some(k) = p.self_kind {
        return Ok(match k {
            crate::ast::SelfKind::Value => {
                if p.is_mut {
                    "mut self".to_string()
                } else {
                    "self".to_string()
                }
            }
            crate::ast::SelfKind::Ref => "&self".to_string(),
            crate::ast::SelfKind::RefMut => "&mut self".to_string(),
            crate::ast::SelfKind::Static => {
                return Err(bad(format!("{where_}: 非法的 self 接收者")));
            }
        });
    }
    if p.optional || p.default.is_some() {
        return Err(bad(format!(
            "{where_}: MVP 暂不支持公开 API 使用可选/默认参数"
        )));
    }
    let name = p
        .name
        .as_deref()
        .ok_or_else(|| bad(format!("{where_}: 参数缺少名字")))?;
    let ty =
        p.ty.as_ref()
            .ok_or_else(|| bad(format!("{where_}: 参数 `{name}` 缺少显式类型")))?;
    let ty_s = check_public_ty(ty, where_)?;
    let mut s = String::new();
    if p.is_mut {
        s.push_str("mut ");
    }
    s.push_str(name);
    if p.label {
        s.push('~');
    }
    s.push_str(": ");
    s.push_str(&ty_s);
    Ok(s)
}

fn render_fn_sig(f: &crate::ast::FnDecl, where_: &str) -> Result<String, String> {
    if f.is_async || f.is_blocking || f.is_extern {
        return Err(bad(format!(
            "{where_}: MVP 暂不支持 async/blocking/extern 函数 `{}`",
            f.name
        )));
    }
    if !f.generics.is_empty() {
        return Err(bad(format!("{where_}: MVP 暂不支持泛型函数 `{}`", f.name)));
    }
    if f.is_variadic {
        return Err(bad(format!("{where_}: 不支持变参函数 `{}`", f.name)));
    }
    if !f.attrs.is_empty() {
        return Err(bad(format!(
            "{where_}: MVP 暂不支持公开函数 `{}` 带属性（如 derive/export/ffi）",
            f.name
        )));
    }
    let mut params = Vec::new();
    for p in &f.params {
        params.push(render_param(p, where_)?);
    }
    let mut sig = format!("{}({})", f.name, params.join(", "));
    if let Some(r) = &f.ret {
        sig.push_str(": ");
        sig.push_str(&check_return_ty(r, where_)?);
    }
    Ok(sig)
}

fn render_field(f: &crate::ast::FieldDecl, where_: &str) -> Result<String, String> {
    if f.default.is_some() {
        return Err(bad(format!(
            "{where_}: MVP 暂不支持字段默认值 `{}`",
            f.name
        )));
    }
    let ty = check_public_ty(&f.ty, where_)?;
    let mut s = String::new();
    if f.is_pub {
        s.push_str("pub ");
    }
    s.push_str(&f.name);
    if f.label {
        s.push('~');
    }
    s.push_str(": ");
    s.push_str(&ty);
    Ok(s)
}

fn type_mods(is_pub: bool, is_copy: bool, is_unsafe_share: bool) -> String {
    let mut s = String::new();
    if is_pub {
        s.push_str("pub ");
    }
    if is_copy {
        s.push_str("copy ");
    }
    if is_unsafe_share {
        s.push_str("unsafe share ");
    }
    s
}

fn check_no_generics_attrs(
    generics: &[crate::ast::GenericParam],
    attrs: &[crate::ast::Attr],
    what: &str,
) -> Result<(), String> {
    if !generics.is_empty() {
        return Err(bad(format!("{what}: MVP 暂不支持泛型")));
    }
    if !attrs.is_empty() {
        return Err(bad(format!(
            "{what}: MVP 暂不支持公开类型带属性（如 derive/unsafe share 属性）"
        )));
    }
    Ok(())
}

fn render_struct(s: &crate::ast::StructDecl) -> Result<String, String> {
    let what = format!("结构体 `{}`", s.name);
    check_no_generics_attrs(&s.generics, &s.attrs, &what)?;
    if !s.methods.is_empty() {
        return Err(bad(format!(
            "{what}: MVP 暂不支持写在类型体内的方法，请改成 `impl {} {{ ... }}`",
            s.name
        )));
    }
    if s.fields
        .iter()
        .any(|f| f.name.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(bad(format!("{what}: MVP 暂不支持元组结构体")));
    }
    let mut out = String::new();
    out.push_str(&type_mods(s.is_pub, s.is_copy, s.is_unsafe_share));
    out.push_str(&format!("struct {} {{\n", s.name));
    for f in &s.fields {
        let fs = render_field(f, &what)?;
        out.push_str(&format!("    {fs},\n"));
    }
    out.push_str("}\n");
    Ok(out)
}

fn render_enum(e: &crate::ast::EnumDecl) -> Result<String, String> {
    let what = format!("枚举 `{}`", e.name);
    check_no_generics_attrs(&e.generics, &e.attrs, &what)?;
    let mut out = String::new();
    out.push_str(&type_mods(e.is_pub, e.is_copy, e.is_unsafe_share));
    out.push_str(&format!("enum {} {{\n", e.name));
    for v in &e.variants {
        match &v.fields {
            crate::ast::VariantFields::Unit => {
                out.push_str(&format!("    {},\n", v.name));
            }
            crate::ast::VariantFields::Tuple(tys) => {
                let mut parts = Vec::new();
                for t in tys {
                    parts.push(check_public_ty(t, &what)?);
                }
                out.push_str(&format!("    {}({}),\n", v.name, parts.join(", ")));
            }
            crate::ast::VariantFields::Struct(fs) => {
                out.push_str(&format!("    {} {{\n", v.name));
                for f in fs {
                    let fs = render_field(f, &what)?;
                    out.push_str(&format!("        {fs},\n"));
                }
                out.push_str("    },\n");
            }
        }
    }
    out.push_str("}\n");
    Ok(out)
}

fn slice_span(raw: &str, span: crate::diagnostics::Span) -> Option<&str> {
    raw.get(span.start..span.end)
}

/// 从库源码生成接口 stub，并返回第一个公开顶层项的名字（用于让驱动编译加载包）。
pub fn generate_interface(raw: &str, path: &str) -> Result<(String, Option<String>), String> {
    let mut diags = Vec::new();
    let toks = crate::lexer::lex(raw, &mut diags);
    let prog = crate::parser::parse_program(&toks, &mut diags);
    let errors: Vec<&Diag> = diags.iter().filter(|d| !d.is_warning()).collect();
    if !errors.is_empty() {
        let mut msg = String::new();
        for d in errors {
            msg.push_str(&crate::diagnostics::render_terminal(path, raw, d));
            msg.push('\n');
        }
        return Err(msg.trim_end().to_string());
    }
    let mut pub_types = std::collections::BTreeSet::new();
    for item in &prog.items {
        match item {
            Item::Struct(s) if s.is_pub => {
                pub_types.insert(s.name.clone());
            }
            Item::Enum(e) if e.is_pub => {
                pub_types.insert(e.name.clone());
            }
            _ => {}
        }
    }
    let mut out = String::from("// 由 `lx pack` 生成的 .lxpkg 接口声明（请勿手改）。\n");
    let mut anchor: Option<String> = None;
    for item in &prog.items {
        match item {
            Item::Use(u) => {
                let text = slice_span(raw, u.span).unwrap_or("").trim();
                if !text.is_empty() {
                    out.push_str(text);
                    if !text.ends_with(';') {
                        out.push(';');
                    }
                    out.push('\n');
                }
            }
            Item::Struct(s) => {
                out.push_str(&render_struct(s)?);
                if s.is_pub && anchor.is_none() {
                    anchor = Some(s.name.clone());
                }
            }
            Item::Enum(e) => {
                out.push_str(&render_enum(e)?);
                if e.is_pub && anchor.is_none() {
                    anchor = Some(e.name.clone());
                }
            }
            Item::TypeAlias(t) => {
                let what = format!("类型别名 `{}`", t.name);
                check_no_generics_attrs(&t.generics, &[], &what)?;
                let ty = check_public_ty(&t.ty, &what)?;
                let p = if t.is_pub { "pub " } else { "" };
                out.push_str(&format!("{p}type {} = {};\n", t.name, ty));
                if t.is_pub && anchor.is_none() {
                    anchor = Some(t.name.clone());
                }
            }
            Item::Const(c) => {
                let text = slice_span(raw, c.span)
                    .ok_or_else(|| format!("常量 `{}` 的源码范围无效", c.name))?;
                if c.is_pub {
                    out.push_str("pub ");
                }
                out.push_str(text.trim());
                if !text.trim_end().ends_with(';') {
                    out.push(';');
                }
                out.push('\n');
                if c.is_pub && anchor.is_none() {
                    anchor = Some(c.name.clone());
                }
            }
            Item::Fn(f) => {
                if !f.is_pub {
                    continue;
                }
                let what = format!("函数 `{}`", f.name);
                let sig = render_fn_sig(f, &what)?;
                out.push_str("#[lxpkg]\n");
                out.push_str(&format!("pub fn {sig};\n"));
                if anchor.is_none() {
                    anchor = Some(f.name.clone());
                }
            }
            Item::Impl(b) => {
                let target_name = match &b.target {
                    Type::Path { path, args } if args.is_empty() && path.len() == 1 => {
                        path[0].clone()
                    }
                    _ => {
                        if b.trait_path.is_some() || !b.derived {
                            return Err(bad(
                                "MVP 暂不支持泛型/复合类型的 impl 块出现在预编译包公开接口中",
                            ));
                        }
                        continue;
                    }
                };
                if !pub_types.contains(&target_name) {
                    // 私有类型的内部 impl 不需要进接口。
                    continue;
                }
                if b.derived || b.trait_path.is_some() || !b.assocs.is_empty() {
                    return Err(bad(format!(
                        "类型 `{target_name}`: MVP 暂不支持 trait impl / derive 出现在预编译包公开接口中"
                    )));
                }
                if !b.generics.is_empty() {
                    return Err(bad(format!("类型 `{target_name}`: MVP 暂不支持泛型 impl")));
                }
                out.push_str(&format!("impl {target_name} {{\n"));
                for m in &b.methods {
                    let what = format!("方法 `{target_name}::{}`", m.name);
                    let sig = render_fn_sig(m, &what)?;
                    out.push_str("    #[lxpkg]\n");
                    out.push_str(&format!("    fn {sig};\n"));
                }
                out.push_str("}\n");
            }
            Item::Trait(_) => {
                return Err(bad("MVP 暂不支持 trait 声明出现在预编译包中"));
            }
            Item::GlobalLet(g) => {
                return Err(bad(format!(
                    "MVP 暂不支持顶层全局变量 `{}`（预编译对象暂无跨包全局初始化合并）",
                    g.name
                )));
            }
            Item::Mod(m) => {
                return Err(bad(format!(
                    "MVP 仅支持单文件库包，暂不支持模块 `{}`",
                    m.name
                )));
            }
            Item::ExternType(t) => {
                return Err(bad(format!("MVP 暂不支持 `extern type {}`", t.name)));
            }
        }
    }
    Ok((out, anchor))
}

/// `lx pack` 主实现。返回退出码。
pub fn pack_cmd(args: &[String]) -> u8 {
    let mut dir: Option<String> = None;
    let mut out_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" => {
                i += 1;
                match args.get(i) {
                    Some(p) => out_path = Some(p.clone()),
                    None => {
                        eprintln!("error: `-o` 需要一个 `.lxpkg` 输出路径");
                        return 2;
                    }
                }
            }
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            other => {
                if dir.is_some() {
                    eprintln!("error: `lx pack` 只接受一个包目录参数");
                    return 2;
                }
                dir = Some(other.to_string());
            }
        }
        i += 1;
    }
    let dir = dir.unwrap_or_else(|| ".".to_string());
    let man = match crate::manifest::load_dir(&dir) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error[{}]: {}\n  --> {}", e.code, e.msg, e.path);
            return 2;
        }
    };
    if man.name.is_empty() {
        eprintln!("error[LX0402]: `{dir}/lx.toml` 缺少 `[package] name`，无法作为预编译包");
        return 2;
    }
    if !man.deps.is_empty() {
        eprintln!(
            "error[LX0402]: MVP 暂不支持带 `[deps]` 的包（`{}` 有 {} 个依赖）",
            man.name,
            man.deps.len()
        );
        return 2;
    }
    if !man.ffi.is_empty() {
        eprintln!(
            "error[LX0402]: MVP 暂不支持带 `[[ffi]]` 的包（`{}`）",
            man.name
        );
        return 2;
    }
    if man.kind.want_bin() || !man.bins.is_empty() {
        eprintln!(
            "error[LX0402]: MVP 仅支持纯库包（`{}` 声明了 bin）",
            man.name
        );
        return 2;
    }
    let lib_file = man.lib_file(&dir);
    let raw = match std::fs::read_to_string(&lib_file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error[LX0402]: 无法读取库根文件 `{lib_file}`：{e}");
            return 2;
        }
    };
    // 单文件限制：包内不能有其它会参与模块加载的 .lx 文件。
    let lib_canon = std::fs::canonicalize(&lib_file).ok();
    if let Some(extra) = find_extra_lx(&dir, lib_canon.as_deref()) {
        eprintln!(
            "error[LX0402]: MVP 仅支持单文件库包，但发现额外源码 `{extra}`（请等模块级接口元数据支持后再试）"
        );
        return 2;
    }
    let (stub, anchor) = match generate_interface(&raw, &lib_file) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("error[LX0403]: {msg}");
            return 2;
        }
    };
    if anchor.is_none() {
        eprintln!(
            "error[LX0403]: 预编译包 `{}` 没有公开顶层项可导出（至少需要一个 pub 函数/结构体/枚举/常量/类型别名）",
            man.name
        );
        return 2;
    }
    let target = crate::buildcfg::Target::resolve(None);
    let target_triple = target.triple();
    let abi = crate::compiler_fingerprint();
    let version = man.version.map(|v| v.to_string()).unwrap_or_default();
    let tmp_root = std::env::temp_dir().join(format!(
        "lx-pack-{}-{}",
        sanitize_name(&man.name),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_root);
    let mut files: Vec<(String, Vec<u8>)> = vec![("lib.lx".to_string(), stub.into_bytes())];
    let mut object_rel = String::new();
    if let Some(anchor_name) = anchor {
        if let Err(e) = std::fs::create_dir_all(&tmp_root) {
            eprintln!(
                "error[LX0400]: 无法创建打包临时目录 `{}`：{e}",
                tmp_root.display()
            );
            return 2;
        }
        let pkg_dir = match std::fs::canonicalize(&dir) {
            Ok(p) => p.to_string_lossy().into_owned(),
            Err(_) => dir.clone(),
        };
        let driver_toml = format!(
            "[package]\nname = \"lxpkg_driver\"\n\n[[bin]]\nname = \"lxpkg_driver\"\npath = \"main.lx\"\n\n[deps]\n{} = {{ path = \"{}\" }}\n",
            man.name,
            toml_escape(&pkg_dir)
        );
        if let Err(e) = std::fs::write(tmp_root.join("lx.toml"), driver_toml) {
            eprintln!("error[LX0400]: 写驱动 lx.toml 失败：{e}");
            return 2;
        }
        let driver_main = format!("use {}::{};\n\nfn main() {{}}\n", man.name, anchor_name);
        if let Err(e) = std::fs::write(tmp_root.join("main.lx"), driver_main) {
            eprintln!("error[LX0400]: 写驱动 main.lx 失败：{e}");
            return 2;
        }
        let cdir = tmp_root.join("c");
        let main_path = tmp_root.join("main.lx").to_string_lossy().into_owned();
        let cdir_s = cdir.to_string_lossy().into_owned();
        let dce = crate::dce::DisableTrimGuard::new();
        let code = crate::build(
            &[
                main_path.clone(),
                "--split".to_string(),
                "--emit-c".to_string(),
                "--c".to_string(),
                cdir_s,
            ],
            false,
            &[],
        );
        drop(dce);
        if code != 0 {
            let _ = std::fs::remove_dir_all(&tmp_root);
            eprintln!("error[LX0400]: 预编译包 `{}` 的 C 源码生成失败", man.name);
            return 1;
        }
        let unit_c = cdir.join(format!("{}.c", crate::unit_file_name(&man.name)));
        if !unit_c.is_file() {
            let _ = std::fs::remove_dir_all(&tmp_root);
            eprintln!(
                "error[LX0400]: 未找到包单元 `{}`（包名需为合法模块名）",
                unit_c.display()
            );
            return 1;
        }
        let obj_path = tmp_root.join("lxpkg.o");
        let mut spec = crate::buildcfg::BuildSpec::default_for("-O1", target);
        spec.cflags.push("-fPIC".to_string());
        spec.cflags.push("-Wno-unused-function".to_string());
        spec.cflags.push("-Wno-unused-variable".to_string());
        spec.cflags.push("-Wno-unused-const-variable".to_string());
        let st = std::process::Command::new(&spec.cc)
            .args(&spec.cflags)
            .arg("-I")
            .arg(&cdir)
            .arg("-c")
            .arg(&unit_c)
            .arg("-o")
            .arg(&obj_path)
            .status();
        match st {
            Ok(s) if s.success() => {}
            Ok(s) => {
                let _ = std::fs::remove_dir_all(&tmp_root);
                eprintln!(
                    "error[LX0400]: 编译预编译对象 `{}` 的 C 单元失败（退出码 {:?}）",
                    man.name,
                    s.code()
                );
                return 1;
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&tmp_root);
                eprintln!("error[LX0400]: 无法执行 C 编译器 `{}`：{e}", spec.cc);
                return 1;
            }
        }
        let obj = match std::fs::read(&obj_path) {
            Ok(v) => v,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&tmp_root);
                eprintln!("error[LX0400]: 读取预编译对象失败：{e}");
                return 1;
            }
        };
        object_rel = format!("lib/lxpkg_{}.o", sanitize_name(&man.name));
        files.push((object_rel.clone(), obj));
    }
    let meta = LxPkgMeta {
        name: man.name.clone(),
        version: version.clone(),
        target: target_triple.clone(),
        abi,
        object: object_rel,
    };
    let bytes = match encode_archive(&meta, &files) {
        Ok(b) => b,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp_root);
            eprintln!("error[LX0400]: 生成 lxpkg 归档失败：{e}");
            return 1;
        }
    };
    let out = out_path.unwrap_or_else(|| {
        let ver = if version.is_empty() {
            "0.0.0"
        } else {
            &version
        };
        crate::paths::join(
            &dir,
            &format!("{}-{}-{}.lxpkg", man.name, ver, target_triple),
        )
    });
    if let Some(parent) = Path::new(&out).parent()
        && !parent.as_os_str().is_empty()
        && std::fs::create_dir_all(parent).is_err()
    {
        let _ = std::fs::remove_dir_all(&tmp_root);
        eprintln!("error[LX0400]: 无法创建输出目录 `{}`", parent.display());
        return 1;
    }
    if let Err(e) = std::fs::write(&out, &bytes) {
        let _ = std::fs::remove_dir_all(&tmp_root);
        eprintln!("error[LX0400]: 写入 `{out}` 失败：{e}");
        return 1;
    }
    let _ = std::fs::remove_dir_all(&tmp_root);
    println!(
        "{}: 已生成预编译包 → {out}（{} 字节，对象数 {}）",
        lib_file,
        bytes.len(),
        files.len().saturating_sub(1)
    );
    0
}

fn sanitize_name(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            s.push(c);
        } else {
            s.push('_');
        }
    }
    if s.is_empty() { "pkg".to_string() } else { s }
}

fn find_extra_lx(dir: &str, lib_canon: Option<&Path>) -> Option<String> {
    fn walk(dir: &Path, lib_canon: Option<&Path>, depth: usize) -> Option<String> {
        if depth > 8 {
            return None;
        }
        let rd = std::fs::read_dir(dir).ok()?;
        for ent in rd.flatten() {
            let p = ent.path();
            let name = ent.file_name().to_string_lossy().to_string();
            if matches!(
                name.as_str(),
                "target" | ".git" | "examples" | "tests" | "test"
            ) {
                continue;
            }
            if p.is_dir() {
                if let Some(found) = walk(&p, lib_canon, depth + 1) {
                    return Some(found);
                }
            } else if p.extension().is_some_and(|e| e == "lx") {
                let canon = std::fs::canonicalize(&p).ok();
                if lib_canon.is_some() && canon.as_deref() == lib_canon {
                    continue;
                }
                return Some(p.to_string_lossy().into_owned());
            }
        }
        None
    }
    walk(Path::new(dir), lib_canon, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_roundtrip_and_checksum() {
        let meta = LxPkgMeta {
            name: "math".into(),
            version: "0.1.0".into(),
            target: "macos-aarch64".into(),
            abi: "abc".into(),
            object: "lib/lxpkg.o".into(),
        };
        let files = vec![
            (
                "lib.lx".to_string(),
                b"pub fn add(a: i32, b: i32): i32;\n".to_vec(),
            ),
            ("lib/lxpkg.o".to_string(), vec![1, 2, 3, 4]),
        ];
        let bytes = encode_archive(&meta, &files).unwrap();
        let (m2, f2) = decode_archive(&bytes).unwrap();
        assert_eq!(m2.name, "math");
        assert_eq!(m2.abi, "abc");
        assert_eq!(f2, files);
        let mut bad = bytes.clone();
        bad[12] ^= 1;
        assert!(decode_archive(&bad).is_err());
    }

    #[test]
    fn generates_bodyless_interface_for_public_items() {
        let src = r#"
pub struct Point {
    pub x: i32,
    pub y: i32,
}

pub const SCALE: i32 = 2

pub fn add(a: i32, b: i32): i32 {
    return a + b
}

fn helper(): i32 { return 1 }

impl Point {
    fn sum(self): i32 {
        return self.x + self.y
    }
}
"#;
        let (stub, anchor) = generate_interface(src, "lib.lx").unwrap();
        assert_eq!(anchor.as_deref(), Some("Point"));
        assert!(stub.contains("pub struct Point"));
        assert!(stub.contains("pub const SCALE: i32 = 2;"));
        assert!(stub.contains("#[lxpkg]\npub fn add(a: i32, b: i32): i32;"));
        assert!(stub.contains("#[lxpkg]\n    fn sum(self): i32;"));
        assert!(!stub.contains("helper"));
        assert!(!stub.contains("return a + b"));
    }
}
