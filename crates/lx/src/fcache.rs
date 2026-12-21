//! 前端按模块缓存（增量编译第十九批）。
//!
//! 粒度是**顶层模块子树**（`Item::Mod`）：每个顶层模块（含 `core`）以「模块子树内
//! 全部源文件内容 + 全程序接口指纹 + 编译器指纹」为键，缓存 `bodies` 阶段的产物：
//! 诊断、命名实参归一表、`let` 类型推断、await 站点/挂起边、借用日志。改单模块时
//! 只重跑该模块的 sema 体检查，其余模块命中缓存；根文件自身项不缓存（通常很小）。
//!
//! 接口指纹覆盖所有声明签名、`use`、`const`/全局初值、字段/形参默认值（不含函数
//! 体），任一签名变化会让全部模块缓存失效并退回完整检查，保证跨模块语义不漂移。
//! span 落盘时经 `SourceMap` 转成（原路径，局部偏移），不受其它模块改长改短影响。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use crate::ast::*;
use crate::astcodec::{Dec, Enc};
use crate::diagnostics::Span;
use crate::lexer::{Tok, lex};
use crate::lower::Lowered;
use crate::module::SourceMap;

const MAGIC: &[u8; 8] = b"LXFEC002";

struct Fnv64(u64);

impl Fnv64 {
    fn new() -> Self {
        Fnv64(0xcbf2_9ce4_8422_2325)
    }
    fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
    fn feed_str(&mut self, s: &str) {
        self.feed(&(s.len() as u64).to_le_bytes());
        self.feed(s.as_bytes());
    }
    fn finish(self) -> u64 {
        self.0
    }
}

/// 前端缓存根目录：`LX_FRONTEND_CACHE_DIR` 覆盖，否则 target 调试产物旁的
/// `lx-frontend-cache/v1`。sema 单元缓存与 parse 缓存分别落在子目录。
pub fn frontend_cache_root() -> PathBuf {
    std::env::var("LX_FRONTEND_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().and_then(|d| d.parent()).map(|d| d.to_path_buf()))
                .unwrap_or_else(|| PathBuf::from("target"))
                .join("lx-frontend-cache")
                .join("v1")
        })
}

/// 缓存的诊断（错误码在缓存里是字符串，命中时还原为 `&'static str`）。
#[derive(Clone, Debug)]
pub struct CacheDiag {
    pub code: String,
    pub msg: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct AwaitSiteData {
    pub callee: Option<String>,
    pub stmt_site: bool,
    pub nested: bool,
    pub task_kind: Option<u8>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct BorrowData {
    pub local: usize,
    pub path: Vec<String>,
    pub mutable: bool,
    pub start: usize,
    pub end: usize,
    pub escaped: bool,
    pub escape_on_bind: bool,
    pub min_end: usize,
    pub carriers: Vec<usize>,
    pub span: Span,
    pub region: usize,
    pub scope: usize,
}

/// 体检查期间懒创建的泛型 trait 实例（缓存命中时重放注册，供 dyn 检查与后续查表）。
#[derive(Clone, Debug)]
pub struct TraitInstData {
    pub base: String,
    pub key: String,
    pub args: Vec<crate::sema::Ty>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct AccessData {
    pub point: usize,
    pub local: usize,
    pub path: Vec<String>,
    /// 0=Read, 1=Write, 2=Move
    pub kind: u8,
    pub region: usize,
    pub span: Span,
}

/// 一个顶层模块的 sema 体检查产物（span 已还原到当前展开坐标）。
#[derive(Clone, Debug, Default)]
pub struct UnitCache {
    pub diags: Vec<CacheDiag>,
    pub lowered: Vec<(usize, Lowered)>,
    pub let_types: Vec<(usize, Type)>,
    pub suspend_edges: Vec<(String, Vec<String>)>,
    pub await_sites: Vec<AwaitSiteData>,
    pub borrows: Vec<BorrowData>,
    pub accesses: Vec<AccessData>,
    pub dyn_refs: Vec<(String, Vec<(String, crate::sema::Ty)>, Span)>,
    /// 本模块体里合成的多 trait object 交集元数据（key, members, ancestors union）。
    pub dyn_joins: Vec<(String, Vec<String>, Vec<String>)>,
    /// 本模块体里新注册的泛型 trait 实例（重放注册，不能只缓存其产物）。
    pub trait_insts: Vec<TraitInstData>,
    pub locals_count: usize,
    pub point_len: usize,
    pub fn_end_rel: usize,
}

/// 前端缓存会话：构建开始时按当前程序算好每个顶层模块与根文件直接项的键。
pub struct Session {
    dir: PathBuf,
    enabled: bool,
    binary_id: String,
    interface_hash: String,
    sm: SourceMap,
    unit_keys: HashMap<String, (usize, String)>, // 顶层模块名 -> (span.start, key)
    /// 根文件直接项（非 `Item::Mod`）按 `program.items` 下标的键。
    root_keys: HashMap<usize, String>,
    pub hits: usize,
    pub misses: usize,
}

fn item_span(item: &Item) -> Span {
    match item {
        Item::Fn(f) => f.span,
        Item::Struct(s) => s.span,
        Item::Enum(e) => e.span,
        Item::Trait(t) => t.span,
        Item::Impl(b) => b.span,
        Item::Mod(m) => m.span,
        Item::Use(u) => u.span,
        Item::Const(c) => c.span,
        Item::GlobalLet(g) => g.span,
        Item::TypeAlias(t) => t.span,
        Item::ExternType(t) => t.span,
    }
}

/// 扫描一段源里对顶层模块名的引用（`use @a::x`、`@a::x`、`a::x`）。
/// 只用于算出该单元依赖哪些模块的接口指纹，不参与语义校验。
fn scan_module_refs(src: &str, known: &HashSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if known.is_empty() {
        return out;
    }
    let mut diags = Vec::new();
    let toks = lex(src, &mut diags);
    for i in 0..toks.len() {
        match &toks[i].tok {
            Tok::At => {
                if let Some(Tok::Ident(n)) = toks.get(i + 1).map(|t| &t.tok) {
                    if known.contains(n) {
                        out.insert(n.clone());
                    }
                }
            }
            Tok::Ident(n) if known.contains(n) => {
                let next_cc = toks
                    .get(i + 1)
                    .is_some_and(|t| matches!(t.tok, Tok::ColonColon));
                let prev_cc = i > 0 && matches!(toks[i - 1].tok, Tok::ColonColon);
                if next_cc && !prev_cc {
                    out.insert(n.clone());
                }
            }
            Tok::Use => {
                // 路径首段是 `@a` 或 `a::…`；后面的符号名不一定是模块名。
                let mut j = i + 1;
                while let Some(t) = toks.get(j) {
                    match &t.tok {
                        Tok::At => {
                            if let Some(Tok::Ident(n)) = toks.get(j + 1).map(|t| &t.tok) {
                                if known.contains(n) {
                                    out.insert(n.clone());
                                    break;
                                }
                            }
                            j += 1;
                        }
                        Tok::Ident(n) => {
                            if known.contains(n) {
                                out.insert(n.clone());
                            }
                            break;
                        }
                        Tok::Newline | Tok::Semi | Tok::LBrace => break,
                        _ => j += 1,
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn interface_hash_item(item: &Item) -> u64 {
    let mut enc = Enc::new(None);
    enc_items(&mut enc, std::slice::from_ref(item));
    let mut h = Fnv64::new();
    h.feed(&enc.buf);
    h.finish()
}

fn interface_hash_root(program: &Program) -> u64 {
    let mut enc = Enc::new(None);
    let n = program
        .items
        .iter()
        .filter(|i| !matches!(i, Item::Mod(_)))
        .count();
    enc.usize(n);
    for item in &program.items {
        if !matches!(item, Item::Mod(_)) {
            enc_item(&mut enc, item);
        }
    }
    enc.vec(&program.pkg_deps, |e, s| e.str(s));
    enc.vec(&program.pkg_prefixes, |e, s| e.str(s));
    let mut h = Fnv64::new();
    h.feed(&enc.buf);
    h.finish()
}

impl Session {
    pub fn new(program: &Program, sm: &SourceMap, binary_id: &str, enabled: bool) -> Self {
        let dir = frontend_cache_root();
        let interface_hash = if enabled {
            format!("{:016x}", interface_hash_u64(program))
        } else {
            String::new()
        };
        let mut unit_keys = HashMap::new();
        let mut root_keys = HashMap::new();
        if enabled {
            let known: HashSet<String> = program
                .items
                .iter()
                .filter_map(|i| match i {
                    Item::Mod(m) => Some(m.name.clone()),
                    _ => None,
                })
                .collect();
            // 每个顶层模块自己的接口指纹；根文件直接声明单独一份 aggregate。
            let mut mod_iface: HashMap<String, u64> = HashMap::new();
            for item in &program.items {
                if let Item::Mod(m) = item {
                    mod_iface.insert(m.name.clone(), interface_hash_item(item));
                }
            }
            let core_iface = mod_iface.get("core").copied();
            let root_iface = interface_hash_root(program);

            let feed_iface = |h: &mut Fnv64, name: &str| {
                if let Some(v) = mod_iface.get(name) {
                    h.feed_str(name);
                    h.feed_str(&format!("{v:016x}"));
                }
            };

            // 模块键：自身源内容 + 自身接口 + 只包含它引用到的模块接口（外加
            // core 与根声明），不再把全程序接口指纹揉进每个模块键。
            for item in &program.items {
                let Item::Mod(m) = item else { continue };
                let mut h = Fnv64::new();
                h.feed_str("lx-frontend-unit-v2");
                h.feed_str(binary_id);
                h.feed_str(&m.name);
                feed_iface(&mut h, &m.name);
                if let Some(v) = core_iface {
                    h.feed_str("core");
                    h.feed_str(&format!("{v:016x}"));
                }
                h.feed_str("root");
                h.feed_str(&format!("{root_iface:016x}"));
                let mut refs = BTreeSet::new();
                let mut chunks = sm.chunks_in_span(m.span);
                chunks.sort_by(|a, b| a.0.cmp(&b.0));
                chunks.dedup_by(|a, b| a.0 == b.0 && a.1.as_ref() == b.1.as_ref());
                let mut seen = HashSet::new();
                for (path, src) in &chunks {
                    h.feed_str(path);
                    h.feed_str(src);
                    if seen.insert((path.clone(), src.as_ref().to_string())) {
                        refs.extend(scan_module_refs(src, &known));
                    }
                }
                refs.remove(&m.name);
                for dep in &refs {
                    feed_iface(&mut h, dep);
                }
                unit_keys.insert(
                    m.name.clone(),
                    (m.span.start, format!("{:016x}", h.finish())),
                );
            }

            // 根文件直接项：按项文本缓存，各自只依赖根声明 aggregate 与根文件里
            // 引用到的顶层模块接口；改一个根函数的函数体只让这一项 miss。
            let root_refs = scan_module_refs(sm.root_source(), &known);
            for (idx, item) in program.items.iter().enumerate() {
                if matches!(item, Item::Mod(_)) {
                    continue;
                }
                let mut h = Fnv64::new();
                h.feed_str("lx-frontend-root-v2");
                h.feed_str(binary_id);
                h.feed_str(&format!("{root_iface:016x}"));
                if let Some(v) = core_iface {
                    h.feed_str("core");
                    h.feed_str(&format!("{v:016x}"));
                }
                for dep in &root_refs {
                    feed_iface(&mut h, dep);
                }
                let mut ie = Enc::new(None);
                ie.item(item);
                h.feed(&ie.buf);
                root_keys.insert(idx, format!("{:016x}", h.finish()));
            }
        }
        Session {
            dir,
            enabled,
            binary_id: binary_id.to_string(),
            interface_hash,
            sm: sm.clone(),
            unit_keys,
            root_keys,
            hits: 0,
            misses: 0,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn key_for(&self, mod_name: &str) -> Option<String> {
        self.unit_keys.get(mod_name).map(|(_, k)| k.clone())
    }

    pub fn key_for_root(&self, idx: usize) -> Option<String> {
        self.root_keys.get(&idx).cloned()
    }

    pub fn get(&mut self, key: &str) -> Option<UnitCache> {
        if !self.enabled {
            return None;
        }
        let data = std::fs::read(self.dir.join(format!("{key}.bin"))).ok()?;
        if data.len() < 24 || &data[..8] != MAGIC || &data[8..24] != key.as_bytes() {
            return None;
        }
        let payload = &data[24..];
        let mut dec = Dec::new(payload, &self.sm);
        let unit = decode_unit(&mut dec)?;
        if !dec.done() {
            return None;
        }
        self.hits += 1;
        Some(unit)
    }

    pub fn put(&mut self, key: &str, unit: &UnitCache) {
        if !self.enabled {
            return;
        }
        self.misses += 1;
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let mut enc = Enc::new(Some(&self.sm));
        encode_unit(&mut enc, unit);
        let mut buf = Vec::with_capacity(24 + enc.buf.len());
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(key.as_bytes());
        buf.extend_from_slice(&enc.buf);
        let tmp = self.dir.join(format!("{key}.{}.tmp", std::process::id()));
        if std::fs::write(&tmp, &buf).is_err() {
            return;
        }
        let dst = self.dir.join(format!("{key}.bin"));
        let _ = std::fs::remove_file(&dst);
        let _ = std::fs::rename(&tmp, &dst);
    }

    pub fn report(&self) {
        if !crate::cache_env_on("LX_FRONTEND_CACHE_STATS") {
            return;
        }
        eprintln!("frontend-cache: {} hit, {} miss", self.hits, self.misses);
    }

    #[allow(dead_code)]
    pub fn describe(&self) -> String {
        format!(
            "enabled={} binary={} interface={} keys={}",
            self.enabled,
            self.binary_id,
            self.interface_hash,
            self.unit_keys.len() + self.root_keys.len()
        )
    }
}

fn encode_unit(enc: &mut Enc<'_>, u: &UnitCache) {
    enc.vec(&u.diags, |e, d| {
        e.str(&d.code);
        e.str(&d.msg);
        e.span(d.span);
    });
    enc.usize(u.lowered.len());
    for (k, l) in &u.lowered {
        // key 与 value 内部 span 都通过同一个 Enc 的 SourceMap 转换
        enc.span(Span::new(*k, *k));
        enc.lowered(l);
    }
    enc.usize(u.let_types.len());
    for (k, t) in &u.let_types {
        enc.span(Span::new(*k, *k));
        enc.ty(t);
    }
    enc.span_vec(&u.suspend_edges);
    enc.vec(&u.await_sites, |e, a| {
        e.opt_str(&a.callee);
        e.bool(a.stmt_site);
        e.bool(a.nested);
        e.opt(&a.task_kind, |e, k| e.u8(*k));
        e.span(a.span);
    });
    enc.vec(&u.borrows, |e, b| {
        e.usize(b.local);
        e.path(&b.path);
        e.bool(b.mutable);
        e.usize(b.start);
        e.usize(b.end);
        e.bool(b.escaped);
        e.bool(b.escape_on_bind);
        e.usize(b.min_end);
        e.vec(&b.carriers, |e, x| e.usize(*x));
        e.span(b.span);
        e.usize(b.region);
        e.usize(b.scope);
    });
    enc.vec(&u.accesses, |e, a| {
        e.usize(a.point);
        e.usize(a.local);
        e.path(&a.path);
        e.u8(a.kind);
        e.usize(a.region);
        e.span(a.span);
    });
    enc.vec(&u.dyn_refs, |e, (name, bindings, span)| {
        e.str(name);
        e.vec(bindings, |e, (k, t)| {
            e.str(k);
            e.tm_ty(t);
        });
        e.span(*span);
    });
    enc.vec(&u.dyn_joins, |e, (k, members, union)| {
        e.str(k);
        e.vec(members, |e, s| e.str(s));
        e.vec(union, |e, s| e.str(s));
    });
    enc.vec(&u.trait_insts, |e, t| {
        e.str(&t.base);
        e.str(&t.key);
        e.vec(&t.args, |e, ty| e.tm_ty(ty));
        e.span(t.span);
    });
    enc.usize(u.locals_count);
    enc.usize(u.point_len);
    enc.usize(u.fn_end_rel);
}

fn decode_unit(dec: &mut Dec<'_>) -> Option<UnitCache> {
    let diags = dec.vec(|d| {
        Some(CacheDiag {
            code: d.str()?,
            msg: d.str()?,
            span: d.span()?,
        })
    })?;
    let mut lowered = Vec::new();
    let n = dec.usize()?;
    for _ in 0..n {
        let k = dec.span()?.start;
        let l = dec.lowered()?;
        lowered.push((k, l));
    }
    let mut let_types = Vec::new();
    let n = dec.usize()?;
    for _ in 0..n {
        let k = dec.span()?.start;
        let t = dec.ty()?;
        let_types.push((k, t));
    }
    let mut suspend_edges = Vec::new();
    let n = dec.usize()?;
    for _ in 0..n {
        let k = dec.str()?;
        let m = dec.usize()?;
        let mut xs = Vec::with_capacity(m);
        for _ in 0..m {
            xs.push(dec.str()?);
        }
        suspend_edges.push((k, xs));
    }
    let await_sites = dec.vec(|d| {
        Some(AwaitSiteData {
            callee: d.opt_str()?,
            stmt_site: d.bool()?,
            nested: d.bool()?,
            task_kind: d.opt(|d| d.u8())?,
            span: d.span()?,
        })
    })?;
    let borrows = dec.vec(|d| {
        Some(BorrowData {
            local: d.usize()?,
            path: d.path()?,
            mutable: d.bool()?,
            start: d.usize()?,
            end: d.usize()?,
            escaped: d.bool()?,
            escape_on_bind: d.bool()?,
            min_end: d.usize()?,
            carriers: d.vec(|d| d.usize())?,
            span: d.span()?,
            region: d.usize()?,
            scope: d.usize()?,
        })
    })?;
    let accesses = dec.vec(|d| {
        Some(AccessData {
            point: d.usize()?,
            local: d.usize()?,
            path: d.path()?,
            kind: d.u8()?,
            region: d.usize()?,
            span: d.span()?,
        })
    })?;
    let dyn_refs = dec.vec(|d| {
        Some((
            d.str()?,
            d.vec(|d| Some((d.str()?, d.tm_ty()?)))?,
            d.span()?,
        ))
    })?;
    let dyn_joins = dec.vec(|d| Some((d.str()?, d.vec(|d| d.str())?, d.vec(|d| d.str())?)))?;
    let trait_insts = dec.vec(|d| {
        Some(TraitInstData {
            base: d.str()?,
            key: d.str()?,
            args: d.vec(|d| d.tm_ty())?,
            span: d.span()?,
        })
    })?;
    let locals_count = dec.usize()?;
    let point_len = dec.usize()?;
    let fn_end_rel = dec.usize()?;
    Some(UnitCache {
        diags,
        lowered,
        let_types,
        suspend_edges,
        await_sites,
        borrows,
        accesses,
        dyn_refs,
        dyn_joins,
        trait_insts,
        locals_count,
        point_len,
        fn_end_rel,
    })
}

// ---- 接口指纹：序列化所有声明（丢弃函数体与 span） ---------------------------------

fn interface_hash_u64(prog: &Program) -> u64 {
    let mut enc = Enc::new(None);
    enc.vec(&prog.pkg_deps, |e, s| e.str(s));
    enc.vec(&prog.pkg_prefixes, |e, s| e.str(s));
    enc_items(&mut enc, &prog.items);
    let mut h = Fnv64::new();
    h.feed(&enc.buf);
    h.finish()
}

fn enc_items(enc: &mut Enc<'_>, items: &[Item]) {
    enc.usize(items.len());
    for item in items {
        enc_item(enc, item);
    }
}

fn enc_item(enc: &mut Enc<'_>, item: &Item) {
    match item {
        Item::Fn(f) => {
            enc.u8(0);
            enc_fn_sig(enc, f);
        }
        Item::Struct(s) => {
            enc.u8(1);
            enc_attrs(enc, &s.attrs);
            enc.bool(s.is_pub);
            enc.bool(s.is_copy);
            enc.bool(s.is_unsafe_share);
            enc.str(&s.name);
            enc_generics(enc, &s.generics);
            enc_fields(enc, &s.fields);
            enc.usize(s.methods.len());
            for m in &s.methods {
                enc_fn_sig(enc, m);
            }
        }
        Item::Enum(e) => {
            enc.u8(2);
            enc_attrs(enc, &e.attrs);
            enc.bool(e.is_pub);
            enc.bool(e.is_copy);
            enc.bool(e.is_unsafe_share);
            enc.str(&e.name);
            enc_generics(enc, &e.generics);
            enc.vec(&e.variants, |e, v| {
                e.str(&v.name);
                match &v.fields {
                    VariantFields::Unit => e.u8(0),
                    VariantFields::Tuple(ts) => {
                        e.u8(1);
                        e.vec(ts, |e, t| e.ty(t));
                    }
                    VariantFields::Struct(fs) => {
                        e.u8(2);
                        enc_fields(e, fs);
                    }
                }
            });
        }
        Item::Trait(t) => {
            enc.u8(3);
            enc.bool(t.is_pub);
            enc.str(&t.name);
            enc_generics(enc, &t.generics);
            enc.vec(&t.supers, enc_trait_ref);
            enc.usize(t.methods.len());
            for m in &t.methods {
                let decl = m.clone().into_fn_decl();
                enc_fn_sig(enc, &decl);
                // impl 缺省方法会回落到 trait 默认体，默认体变化也纳入接口指纹。
                enc.opt(&decl.body, |e, b| e.block(b));
            }
            enc.vec(&t.assocs, |e, a| {
                e.str(&a.name);
                e.opt(&a.default, |e, t| e.ty(t));
                e.vec(&a.bounds, enc_trait_ref_ref);
            });
        }
        Item::Impl(b) => {
            enc.u8(4);
            enc.bool(b.derived);
            enc_generics(enc, &b.generics);
            enc.ty(&b.target);
            enc.opt(&b.trait_path, |e, tr| enc_trait_ref_ref(e, tr));
            enc.vec(&b.assocs, |e, a| {
                e.str(&a.name);
                e.ty(&a.ty);
            });
            enc.usize(b.methods.len());
            for m in &b.methods {
                enc_fn_sig(enc, m);
            }
        }
        Item::Mod(m) => {
            enc.u8(5);
            enc.str(&m.name);
            if let Some(items) = &m.items {
                enc.u8(1);
                enc_items(enc, items);
            } else {
                enc.u8(0);
            }
        }
        Item::Use(u) => {
            enc.u8(6);
            enc.path(&u.path);
            enc.opt_str(&u.alias);
        }
        Item::Const(c) => {
            enc.u8(7);
            enc.bool(c.is_pub);
            enc.str(&c.name);
            enc.ty(&c.ty);
            enc.expr(&c.value);
        }
        Item::GlobalLet(g) => {
            enc.u8(8);
            enc.bool(g.is_pub);
            enc.bool(g.is_mut);
            enc.str(&g.name);
            enc.opt(&g.ty, |e, t| e.ty(t));
            enc.expr(&g.value);
        }
        Item::TypeAlias(t) => {
            enc.u8(9);
            enc.bool(t.is_pub);
            enc.str(&t.name);
            enc_generics(enc, &t.generics);
            enc.ty(&t.ty);
        }
        Item::ExternType(t) => {
            enc.u8(10);
            enc.bool(t.is_pub);
            enc.str(&t.name);
            enc_generics(enc, &t.generics);
        }
    }
}

/// `FnSig` 没有函数体要求时借用 `FnDecl` 的编码；trait 方法默认体要纳入接口指纹
/// （impl 缺省方法会回落到它）。
trait FnSigExt {
    fn into_fn_decl(self) -> FnDecl;
}
impl FnSigExt for FnSig {
    fn into_fn_decl(self) -> FnDecl {
        FnDecl {
            span: Span::default(),
            is_pub: false,
            is_async: self.is_async,
            is_blocking: self.is_blocking,
            attrs: Vec::new(),
            name: self.name,
            generics: self.generics,
            params: self.params,
            ret: self.ret,
            is_extern: false,
            is_variadic: false,
            body: self.body,
        }
    }
}

fn enc_attrs(enc: &mut Enc<'_>, attrs: &[Attr]) {
    enc.vec(attrs, |e, a| {
        e.str(&a.name);
        e.vec(&a.args, |e, s| e.str(s));
        e.vec(&a.kv, |e, (k, v)| {
            e.str(k);
            match v {
                FfiVal::Str(s) => {
                    e.u8(0);
                    e.str(s);
                }
                FfiVal::List(xs) => {
                    e.u8(1);
                    e.vec(xs, |e, s| e.str(s));
                }
            }
        });
    });
}

fn enc_generics(enc: &mut Enc<'_>, gs: &[GenericParam]) {
    enc.vec(gs, |e, g| {
        e.str(&g.name);
        e.vec(&g.bounds, enc_trait_ref_ref);
    });
}

fn enc_trait_ref(enc: &mut Enc<'_>, tr: &TraitRef) {
    enc_trait_ref_ref(enc, tr);
}

fn enc_trait_ref_ref(enc: &mut Enc<'_>, tr: &TraitRef) {
    enc.path(&tr.path);
    enc.vec(&tr.args, |e, t| e.ty(t));
}

fn enc_fields(enc: &mut Enc<'_>, fs: &[FieldDecl]) {
    enc.vec(fs, |e, f| {
        e.bool(f.is_pub);
        e.str(&f.name);
        e.ty(&f.ty);
        e.bool(f.label);
        e.opt(&f.default, |e, x| e.expr(x));
    });
}

fn enc_fn_sig(enc: &mut Enc<'_>, f: &FnDecl) {
    enc.bool(f.is_pub);
    enc.bool(f.is_async);
    enc.bool(f.is_blocking);
    enc_attrs(enc, &f.attrs);
    enc.str(&f.name);
    enc_generics(enc, &f.generics);
    enc.vec(&f.params, |e, p| e.param(p));
    enc.opt(&f.ret, |e, t| e.ty(t));
    enc.bool(f.is_extern);
    enc.bool(f.is_variadic);
    // 函数体不进接口指纹：只改实现不使其它模块缓存失效。
}
