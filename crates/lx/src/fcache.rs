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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use crate::ast::*;
use crate::astcodec::{Dec, Enc};
use crate::diagnostics::Span;
use crate::lexer::{Tok, lex};
use crate::lower::Lowered;
use crate::module::SourceMap;

const MAGIC: &[u8; 8] = b"LXFEC012";
const MAGIC_Z: &[u8; 8] = b"LXFEZ012";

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

/// 前端缓存根目录：`LX_FRONTEND_CACHE_DIR` 覆盖，否则 `<cache_root>/frontend/v1`。
/// sema 单元缓存与 parse 缓存分别落在子目录。
pub fn frontend_cache_root() -> PathBuf {
    crate::cachepaths::dir("LX_FRONTEND_CACHE_DIR", "frontend/v1")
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

/// 单元内借用冲突的唯一产物：只存相对单元起点的点号与路径/类型信息，
/// 回放时按当前 `point_base` 重建诊断文案（点号不能跨运行冻结）。
#[derive(Clone, Debug)]
pub struct BorrowConflictData {
    /// 相对该单元起始 `point_base` 的借用开始点。
    pub start: usize,
    pub path: Vec<String>,
    pub mutable: bool,
    /// 0=Read, 1=Write, 2=Move
    pub kind: u8,
    pub span: Span,
}

/// 一个顶层模块的 sema 体检查产物（span 已还原到当前展开坐标）。
#[derive(Clone, Debug, Default)]
pub struct UnitCache {
    pub diags: Vec<CacheDiag>,
    pub lowered: Vec<(crate::lower::LowerKey, Lowered)>,
    pub let_types: Vec<(usize, Type)>,
    pub suspend_edges: Vec<(String, Vec<String>)>,
    pub await_sites: Vec<AwaitSiteData>,
    pub borrow_conflicts: Vec<BorrowConflictData>,
    /// 调用点错误效应（span -> 错误类型），lower 据此插入内部 Result/Try。
    pub raise_sites: Vec<((usize, usize), crate::sema::Ty)>,
    /// async 调用点的完成上抛错误类型（await 处用），同样只在 sema 体内收集。
    pub async_call_effects: Vec<((usize, usize), crate::sema::Ty)>,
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

/// 根文件直接项在缓存里的 span 基准：该项（含前置属性）在根文件内的起始偏移。
/// 与 `Session::new` 切根项文本用同一套起点（属性可能在关键字之前）。
fn root_item_base(sm: &SourceMap, item: &Item) -> usize {
    let mut start = sm.map_span(item_span(item)).1.start;
    let attrs: &[Attr] = match item {
        Item::Fn(f) => &f.attrs,
        Item::Struct(x) => &x.attrs,
        Item::Enum(x) => &x.attrs,
        _ => &[],
    };
    for a in attrs {
        start = start.min(sm.map_span(a.span).1.start);
    }
    start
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

/// 扫描一段源码里出现的指定标识符集合（根声明名依赖用；按词法 token，
/// 不做名字解析——局部同名只会保守多带一个接口，不会漏依赖）。
fn scan_ident_refs(src: &str, candidates: &HashSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if candidates.is_empty() {
        return out;
    }
    let mut diags = Vec::new();
    for t in lex(src, &mut diags) {
        if let Tok::Ident(n) = &t.tok
            && candidates.contains(n)
        {
            out.insert(n.clone());
        }
    }
    out
}

fn type_head_name(t: &Type) -> Option<String> {
    match t {
        Type::Path { path, .. } => path.last().cloned(),
        Type::Ref { inner, .. } => type_head_name(inner),
        _ => None,
    }
}

fn item_decl_name(item: &Item) -> Option<String> {
    match item {
        Item::Fn(f) => Some(f.name.clone()),
        Item::Struct(s) => Some(s.name.clone()),
        Item::Enum(e) => Some(e.name.clone()),
        Item::Trait(t) => Some(t.name.clone()),
        Item::TypeAlias(t) => Some(t.name.clone()),
        Item::ExternType(t) => Some(t.name.clone()),
        Item::Const(c) => Some(c.name.clone()),
        Item::GlobalLet(g) => Some(g.name.clone()),
        Item::Impl(_) | Item::Mod(_) | Item::Use(_) => None,
    }
}

fn hash_enc(enc: &Enc<'_>) -> u64 {
    let mut h = Fnv64::new();
    h.feed(&enc.buf);
    h.finish()
}

fn interface_hash_item(item: &Item) -> u64 {
    let mut enc = Enc::new(None);
    enc_items(&mut enc, std::slice::from_ref(item));
    let mut h = Fnv64::new();
    h.feed(&enc.buf);
    h.finish()
}

fn expand_root_seeds(
    seeds: &BTreeSet<String>,
    root_closures: &HashMap<String, BTreeSet<String>>,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for s in seeds {
        if let Some(c) = root_closures.get(s) {
            out.extend(c.iter().cloned());
        }
    }
    out
}

/// 写入一组根声明的接口闭包 + 这些声明引用到的顶层模块接口/根 use 绑定/局部 impl
/// 组接口，并把模块依赖并入 `mods`（供调用方随后写模块接口）。返回展开后的根声明名集合。
#[allow(clippy::too_many_arguments)]
fn feed_root_deps(
    h: &mut Fnv64,
    seeds: &BTreeSet<String>,
    root_closures: &HashMap<String, BTreeSet<String>>,
    root_ifaces: &HashMap<String, u64>,
    root_dep_mods: &HashMap<String, BTreeSet<String>>,
    root_dep_uses: &HashMap<String, BTreeSet<String>>,
    root_dep_impls: &HashMap<String, BTreeSet<String>>,
    use_bind_ifaces: &HashMap<String, u64>,
    impl_group_ifaces: &HashMap<String, u64>,
    mods: &mut BTreeSet<String>,
) -> BTreeSet<String> {
    let expanded = expand_root_seeds(seeds, root_closures);
    for n in &expanded {
        if let Some(v) = root_ifaces.get(n) {
            h.feed_str("root-decl");
            h.feed_str(n);
            h.feed_str(&format!("{v:016x}"));
        }
        if let Some(us) = root_dep_uses.get(n) {
            for b in us {
                if let Some(v) = use_bind_ifaces.get(b) {
                    h.feed_str("root-use");
                    h.feed_str(b);
                    h.feed_str(&format!("{v:016x}"));
                }
            }
        }
        if let Some(ims) = root_dep_impls.get(n) {
            for im in ims {
                if let Some(v) = impl_group_ifaces.get(im) {
                    h.feed_str("root-impl");
                    h.feed_str(im);
                    h.feed_str(&format!("{v:016x}"));
                }
            }
        }
        if let Some(ms) = root_dep_mods.get(n) {
            mods.extend(ms.iter().cloned());
        }
    }
    expanded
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
            let mut mod_iface: HashMap<String, u64> = HashMap::new();
            for item in &program.items {
                if let Item::Mod(m) = item {
                    mod_iface.insert(m.name.clone(), interface_hash_item(item));
                }
            }
            let core_iface = mod_iface.get("core").copied();
            let feed_iface = |h: &mut Fnv64, name: &str| {
                if let Some(v) = mod_iface.get(name) {
                    h.feed_str(name);
                    h.feed_str(&format!("{v:016x}"));
                }
            };

            // 包级依赖/前缀进每个键（旧版揉在根声明聚合指纹里）。
            let pkg_iface = {
                let mut enc = Enc::new(None);
                enc.vec(&program.pkg_deps, |e, s| e.str(s));
                enc.vec(&program.pkg_prefixes, |e, s| e.str(s));
                hash_enc(&enc)
            };

            // 根文件直接声明按「声明的公开名字」分组：
            // - Fn/Struct/Enum/Trait/TypeAlias/ExternType/Const/GlobalLet 归到自身名字；
            // - Impl 归到目标类型名（以及 trait 名，若它们是根声明）；
            // - 归不到根名字的 Use / Impl 进全局根接口（保守地进每个模块键）。
            let declared_names: HashSet<String> = program
                .items
                .iter()
                .filter(|i| !matches!(i, Item::Mod(_) | Item::Impl(_)))
                .filter_map(item_decl_name)
                .collect();
            let root_idxs: Vec<usize> = program
                .items
                .iter()
                .enumerate()
                .filter(|(_, i)| !matches!(i, Item::Mod(_)))
                .map(|(i, _)| i)
                .collect();
            // 根文件的声明 span 只标到起始关键字（`fn` / `struct` / …），
            // 依赖扫描需要整段声明：按根文件内的起始偏移排序，每项取到下一项
            // 起点（最后一项取到根文件末尾）的原文。属性可能在关键字之前，起点
            // 一并纳入属性 span，避免漏掉 derive/ffi 里的名字。
            let mut root_starts: Vec<(usize, usize)> = root_idxs
                .iter()
                .map(|&i| {
                    let item = &program.items[i];
                    let mut start = sm.map_span(item_span(item)).1.start;
                    let attrs: &[Attr] = match item {
                        Item::Fn(f) => &f.attrs,
                        Item::Struct(x) => &x.attrs,
                        Item::Enum(x) => &x.attrs,
                        _ => &[],
                    };
                    for a in attrs {
                        start = start.min(sm.map_span(a.span).1.start);
                    }
                    (start, i)
                })
                .collect();
            root_starts.sort();
            let root_src = sm.root_source();
            let mut root_texts: HashMap<usize, String> = HashMap::new();
            for pos in 0..root_starts.len() {
                let (start, idx) = root_starts[pos];
                let start = start.min(root_src.len());
                let end = root_starts
                    .get(pos + 1)
                    .map(|&(s, _)| s.min(root_src.len()))
                    .unwrap_or(root_src.len())
                    .max(start);
                root_texts.insert(idx, root_src[start..end].to_string());
            }
            // 根级 `use` 的符号绑定 → 它引用的模块，以及每个绑定对应的 Use 项。
            let mut import_refs: HashMap<String, BTreeSet<String>> = HashMap::new();
            let mut use_bind_idxs: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for &i in &root_idxs {
                if let Item::Use(u) = &program.items[i] {
                    let last = u.path.last().cloned().unwrap_or_default();
                    let bind = u.alias.clone().unwrap_or(last);
                    if !bind.is_empty() {
                        let mods = scan_module_refs(&root_texts[&i], &known);
                        import_refs.entry(bind.clone()).or_default().extend(mods);
                        use_bind_idxs.entry(bind).or_default().push(i);
                    }
                }
            }
            let import_names: HashSet<String> = import_refs.keys().cloned().collect();

            // 根文件直接声明按「声明的公开名字」分组：
            // - Fn/Struct/Enum/Trait/TypeAlias/ExternType/Const/GlobalLet 归到自身名字；
            // - Impl 归到目标类型名（以及 trait 名，若它们是根声明）；
            // - 根 `Use` 按绑定名分组（不再进 global-root，只有用到该绑定的消费者失效）；
            // - 未归属到根声明的 Impl 按目标类型名分组；目标能追到模块来源时只让
            //   引用该模块/目标名的消费者失效，否则（内建/预置类型）保守进 global-root。
            let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            let mut global_idxs: Vec<usize> = Vec::new();
            let mut names_by_idx: HashMap<usize, Vec<String>> = HashMap::new();
            let mut impl_group_idxs: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            let mut impl_group_providers: HashMap<String, BTreeSet<String>> = HashMap::new();
            for &i in &root_idxs {
                if matches!(program.items[i], Item::Use(_)) {
                    continue;
                }
                let mut names: Vec<String> = match &program.items[i] {
                    Item::Impl(b) => {
                        let mut v = Vec::new();
                        if let Some(n) = type_head_name(&b.target)
                            && declared_names.contains(&n)
                        {
                            v.push(n);
                        }
                        if let Some(tr) = &b.trait_path
                            && let Some(n) = tr.path.last()
                            && declared_names.contains(n)
                            && !v.contains(n)
                        {
                            v.push(n.clone());
                        }
                        v
                    }
                    other => item_decl_name(other).into_iter().collect(),
                };
                names.sort();
                names.dedup();
                if names.is_empty() {
                    if let Item::Impl(b) = &program.items[i] {
                        let tname = type_head_name(&b.target);
                        let mut providers = BTreeSet::new();
                        if let Type::Path { path, .. } = &b.target {
                            if let Some(first) = path
                                .iter()
                                .find(|s| s.as_str() != "@" && s.as_str() != "self")
                                && known.contains(first)
                            {
                                providers.insert(first.clone());
                            }
                        }
                        if let Some(n) = &tname
                            && let Some(ms) = import_refs.get(n)
                        {
                            providers.extend(ms.iter().cloned());
                        }
                        if let Some(n) = tname
                            && !providers.is_empty()
                        {
                            impl_group_idxs.entry(n.clone()).or_default().push(i);
                            impl_group_providers.entry(n).or_default().extend(providers);
                        } else {
                            global_idxs.push(i);
                        }
                    } else {
                        global_idxs.push(i);
                    }
                } else {
                    for n in &names {
                        groups.entry(n.clone()).or_default().push(i);
                    }
                    names_by_idx.insert(i, names);
                }
            }

            // 每个根声明组 / 根 `use` 绑定 / 局部 impl 组的接口指纹
            // （只含声明签名/字段/impl 签名，不含函数体）。
            let hash_items = |idxs: &[usize]| -> u64 {
                let mut enc = Enc::new(None);
                enc.usize(idxs.len());
                for &i in idxs {
                    enc_item(&mut enc, &program.items[i]);
                }
                hash_enc(&enc)
            };
            let mut root_ifaces: HashMap<String, u64> = HashMap::new();
            for (name, idxs) in &groups {
                root_ifaces.insert(name.clone(), hash_items(idxs));
            }
            let mut use_bind_ifaces: HashMap<String, u64> = HashMap::new();
            for (bind, idxs) in &use_bind_idxs {
                use_bind_ifaces.insert(bind.clone(), hash_items(idxs));
            }
            let mut impl_group_ifaces: HashMap<String, u64> = HashMap::new();
            for (name, idxs) in &impl_group_idxs {
                impl_group_ifaces.insert(name.clone(), hash_items(idxs));
            }
            let mut global_enc = Enc::new(None);
            global_enc.usize(global_idxs.len());
            for &i in &global_idxs {
                enc_item(&mut global_enc, &program.items[i]);
            }
            let global_iface = hash_enc(&global_enc);
            let impl_group_names: HashSet<String> = impl_group_ifaces.keys().cloned().collect();
            // 模块 → 以该模块类型为目标的根级 impl 组名（用于按模块引用喂接口）。
            let mut impl_groups_by_provider: HashMap<String, BTreeSet<String>> = HashMap::new();
            for (name, mods) in &impl_group_providers {
                for m in mods {
                    impl_groups_by_provider
                        .entry(m.clone())
                        .or_default()
                        .insert(name.clone());
                }
            }

            // 根声明之间的名字依赖（词法扫描，保守但不会漏）。
            let mut root_deps: HashMap<String, BTreeSet<String>> = HashMap::new();
            let mut root_mod_refs: HashMap<String, BTreeSet<String>> = HashMap::new();
            let mut root_use_refs: HashMap<String, BTreeSet<String>> = HashMap::new();
            let mut root_impl_refs: HashMap<String, BTreeSet<String>> = HashMap::new();
            for (name, idxs) in &groups {
                let mut deps = BTreeSet::new();
                let mut mods = BTreeSet::new();
                let mut uses = BTreeSet::new();
                let mut impls = BTreeSet::new();
                for &i in idxs {
                    let text = &root_texts[&i];
                    for r in scan_ident_refs(text, &declared_names) {
                        if &r != name {
                            deps.insert(r);
                        }
                    }
                    mods.extend(scan_module_refs(text, &known));
                    for b in scan_ident_refs(text, &import_names) {
                        uses.insert(b.clone());
                        if let Some(ms) = import_refs.get(&b) {
                            mods.extend(ms.iter().cloned());
                        }
                    }
                    impls.extend(scan_ident_refs(text, &impl_group_names));
                }
                root_deps.insert(name.clone(), deps);
                root_mod_refs.insert(name.clone(), mods);
                root_use_refs.insert(name.clone(), uses);
                root_impl_refs.insert(name.clone(), impls);
            }
            let mut root_closures: HashMap<String, BTreeSet<String>> = HashMap::new();
            for name in groups.keys() {
                let mut seen = BTreeSet::new();
                let mut stack = vec![name.clone()];
                while let Some(n) = stack.pop() {
                    if !seen.insert(n.clone()) {
                        continue;
                    }
                    if let Some(ds) = root_deps.get(&n) {
                        for d in ds {
                            if !seen.contains(d) {
                                stack.push(d.clone());
                            }
                        }
                    }
                }
                root_closures.insert(name.clone(), seen);
            }
            let mut root_dep_mods: HashMap<String, BTreeSet<String>> = HashMap::new();
            let mut root_dep_uses: HashMap<String, BTreeSet<String>> = HashMap::new();
            let mut root_dep_impls: HashMap<String, BTreeSet<String>> = HashMap::new();
            for (name, cl) in &root_closures {
                let mut mods = BTreeSet::new();
                let mut uses = BTreeSet::new();
                let mut impls = BTreeSet::new();
                for n in cl {
                    if let Some(ms) = root_mod_refs.get(n) {
                        mods.extend(ms.iter().cloned());
                    }
                    if let Some(us) = root_use_refs.get(n) {
                        uses.extend(us.iter().cloned());
                    }
                    if let Some(ims) = root_impl_refs.get(n) {
                        impls.extend(ims.iter().cloned());
                    }
                }
                root_dep_mods.insert(name.clone(), mods);
                root_dep_uses.insert(name.clone(), uses);
                root_dep_impls.insert(name.clone(), impls);
            }

            let feed_common = |h: &mut Fnv64| {
                h.feed_str("pkg");
                h.feed_str(&format!("{pkg_iface:016x}"));
                h.feed_str("global-root");
                h.feed_str(&format!("{global_iface:016x}"));
                if let Some(v) = core_iface {
                    h.feed_str("core");
                    h.feed_str(&format!("{v:016x}"));
                }
            };
            let feed_use_bind = |h: &mut Fnv64, bind: &str| {
                if let Some(v) = use_bind_ifaces.get(bind) {
                    h.feed_str("root-use");
                    h.feed_str(bind);
                    h.feed_str(&format!("{v:016x}"));
                }
            };
            let feed_impl_group = |h: &mut Fnv64, name: &str| {
                if let Some(v) = impl_group_ifaces.get(name) {
                    h.feed_str("root-impl");
                    h.feed_str(name);
                    h.feed_str(&format!("{v:016x}"));
                }
            };
            let feed_impl_providers = |h: &mut Fnv64, mods: &BTreeSet<String>| {
                for m in mods {
                    if let Some(names) = impl_groups_by_provider.get(m) {
                        for n in names {
                            feed_impl_group(h, n);
                        }
                    }
                }
            };

            // 模块键：自身源内容 + 自身接口 + 引用到的模块接口 + 引用到的根声明
            // 接口闭包（不再把所有根声明聚合指纹塞进每个模块键）。
            for item in &program.items {
                let Item::Mod(m) = item else { continue };
                let mut h = Fnv64::new();
                h.feed_str("lx-frontend-unit-v8");
                h.feed_str(binary_id);
                h.feed_str(&m.name);
                feed_common(&mut h);
                feed_iface(&mut h, &m.name);
                let mut refs = BTreeSet::new();
                let mut root_seeds = BTreeSet::new();
                let mut use_hits = BTreeSet::new();
                let mut impl_hits = BTreeSet::new();
                let mut chunks = sm.chunks_in_span(m.span);
                chunks.sort_by(|a, b| a.0.cmp(&b.0));
                chunks.dedup_by(|a, b| a.0 == b.0 && a.1.as_ref() == b.1.as_ref());
                // `core` 是预置模块，不依赖用户根声明/根 `use`；否则短别名在
                // core 源码里的同名标识符会让改根 `use` 也拖累 core 失效。
                let is_core = m.name == "core";
                let mut seen = HashSet::new();
                for (path, src) in &chunks {
                    h.feed_str(path);
                    h.feed_str(src);
                    if seen.insert((path.clone(), src.as_ref().to_string())) {
                        refs.extend(scan_module_refs(src, &known));
                        if !is_core {
                            root_seeds.extend(scan_ident_refs(src, &declared_names));
                            for id in scan_ident_refs(src, &import_names) {
                                use_hits.insert(id.clone());
                                if let Some(ms) = import_refs.get(&id) {
                                    refs.extend(ms.iter().cloned());
                                }
                            }
                            impl_hits.extend(scan_ident_refs(src, &impl_group_names));
                        }
                    }
                }
                refs.remove(&m.name);
                for b in &use_hits {
                    feed_use_bind(&mut h, b);
                }
                for n in &impl_hits {
                    feed_impl_group(&mut h, n);
                }
                feed_root_deps(
                    &mut h,
                    &root_seeds,
                    &root_closures,
                    &root_ifaces,
                    &root_dep_mods,
                    &root_dep_uses,
                    &root_dep_impls,
                    &use_bind_ifaces,
                    &impl_group_ifaces,
                    &mut refs,
                );
                for dep in &refs {
                    feed_iface(&mut h, dep);
                }
                feed_impl_providers(&mut h, &refs);
                unit_keys.insert(
                    m.name.clone(),
                    (m.span.start, format!("{:016x}", h.finish())),
                );
            }

            // 根文件直接项：按项文本缓存，各自只依赖该项引用到的根声明接口
            // 闭包、根文件/全局根接口与引用到的顶层模块接口。
            for &idx in &root_idxs {
                let item = &program.items[idx];
                let text = &root_texts[&idx];
                let is_use = matches!(item, Item::Use(_));
                let mut h = Fnv64::new();
                h.feed_str("lx-frontend-root-v10");
                h.feed_str(binary_id);
                // 根文件直接项的缓存产物里保存的是「根文件路径 + 相对该项起点的局部 span」。
                // 两份脚本里逐字相同的根函数（如测试夹具里的 serveOne）必须分开缓存，
                // 否则跨文件命中会把 span 还原到不存在的旧路径，回放出错位的 let 类型表。
                // 相对项起点而不是裸文件偏移：项上方插/删行（加 use、注释）后同 key
                // 仍能命中且 span 不会停在旧位置（见 `root_item_base` / `Enc::with_span_base`）。
                h.feed_str("root-path");
                h.feed_str(sm.map_span(item_span(item)).0);
                feed_common(&mut h);
                let mut refs = scan_module_refs(text, &known);
                let use_hits = scan_ident_refs(text, &import_names);
                for id in &use_hits {
                    if let Some(ms) = import_refs.get(id) {
                        refs.extend(ms.iter().cloned());
                    }
                }
                for b in &use_hits {
                    feed_use_bind(&mut h, b);
                }
                let impl_hits = if is_use {
                    BTreeSet::new()
                } else {
                    scan_ident_refs(text, &impl_group_names)
                };
                for n in &impl_hits {
                    feed_impl_group(&mut h, n);
                }
                let mut root_seeds = scan_ident_refs(text, &declared_names);
                if let Some(ns) = names_by_idx.get(&idx) {
                    root_seeds.extend(ns.iter().cloned());
                }
                feed_root_deps(
                    &mut h,
                    &root_seeds,
                    &root_closures,
                    &root_ifaces,
                    &root_dep_mods,
                    &root_dep_uses,
                    &root_dep_impls,
                    &use_bind_ifaces,
                    &impl_group_ifaces,
                    &mut refs,
                );
                for dep in &refs {
                    feed_iface(&mut h, dep);
                }
                if !is_use {
                    feed_impl_providers(&mut h, &refs);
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
        self.get_with_base(key, None)
    }

    /// 根文件直接项读缓存：span 以该项在根文件内的当前起点为基准还原。
    pub fn get_root(&mut self, key: &str, item: &Item) -> Option<UnitCache> {
        let base = root_item_base(&self.sm, item);
        self.get_with_base(key, Some(base))
    }

    fn get_with_base(&mut self, key: &str, base: Option<usize>) -> Option<UnitCache> {
        if !self.enabled {
            return None;
        }
        let data = crate::cachecodec::read_payload(
            &self.dir.join(format!("{key}.bin")),
            MAGIC,
            MAGIC_Z,
            key,
        )?;
        let unit = {
            let mut dec = Dec::new(&data, &self.sm);
            if let Some(base) = base {
                dec = dec.with_span_base(self.sm.root_path(), base);
            }
            let unit = decode_unit(&mut dec)?;
            if !dec.done() {
                return None;
            }
            unit
        };
        self.hits += 1;
        Some(unit)
    }

    pub fn put(&mut self, key: &str, unit: &UnitCache) {
        self.put_with_base(key, unit, None);
    }

    /// 根文件直接项写缓存：span 相对该项在根文件内的当前起点落盘。
    pub fn put_root(&mut self, key: &str, item: &Item, unit: &UnitCache) {
        let base = root_item_base(&self.sm, item);
        self.put_with_base(key, unit, Some(base));
    }

    fn put_with_base(&mut self, key: &str, unit: &UnitCache, base: Option<usize>) {
        if !self.enabled {
            return;
        }
        self.misses += 1;
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let mut enc = Enc::new(Some(&self.sm));
        if let Some(base) = base {
            enc = enc.with_span_base(self.sm.root_path(), base);
        }
        encode_unit(&mut enc, unit);
        let dst_name = format!("{key}.bin");
        let dst = self.dir.join(&dst_name);
        let tmp = self.dir.join(format!("{key}.{}.tmp", std::process::id()));
        if !crate::cachecodec::write_payload(&dst, &tmp, MAGIC_Z, key, &enc.buf) {
            return;
        }
        crate::cachegc::maybe_prune(
            &self.dir,
            crate::cachegc::DEFAULT_MAX_BYTES_FRONTEND,
            Some(&dst_name),
        );
    }

    pub fn report(&self) {
        if !crate::cache_env_on("LX_FRONTEND_CACHE_STATS") {
            return;
        }
        crate::compile_status::note(format_args!(
            "frontend-cache: {} hit, {} miss",
            self.hits, self.misses
        ));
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
    for ((ks, ke), l) in &u.lowered {
        // key 与 value 内部 span 都通过同一个 Enc 的 SourceMap 转换
        enc.span(Span::new(*ks, *ke));
        enc.lowered(l);
    }
    enc.usize(u.let_types.len());
    for (k, t) in &u.let_types {
        enc.span(Span::new(*k, *k));
        enc.ty(t);
    }
    enc.usize(u.raise_sites.len());
    for ((ks, ke), t) in &u.raise_sites {
        enc.span(Span::new(*ks, *ke));
        enc.tm_ty(t);
    }
    enc.usize(u.async_call_effects.len());
    for ((ks, ke), t) in &u.async_call_effects {
        enc.span(Span::new(*ks, *ke));
        enc.tm_ty(t);
    }
    enc.span_vec(&u.suspend_edges);
    enc.vec(&u.await_sites, |e, a| {
        e.opt_str(&a.callee);
        e.bool(a.stmt_site);
        e.bool(a.nested);
        e.opt(&a.task_kind, |e, k| e.u8(*k));
        e.span(a.span);
    });
    enc.vec(&u.borrow_conflicts, |e, c| {
        e.usize(c.start);
        e.path(&c.path);
        e.bool(c.mutable);
        e.u8(c.kind);
        e.span(c.span);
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
        let sp = dec.span()?;
        let l = dec.lowered()?;
        lowered.push(((sp.start, sp.end), l));
    }
    let mut let_types = Vec::new();
    let n = dec.usize()?;
    for _ in 0..n {
        let k = dec.span()?.start;
        let t = dec.ty()?;
        let_types.push((k, t));
    }
    let mut raise_sites = Vec::new();
    let n = dec.usize()?;
    for _ in 0..n {
        let sp = dec.span()?;
        let t = dec.tm_ty()?;
        raise_sites.push(((sp.start, sp.end), t));
    }
    let mut async_call_effects = Vec::new();
    let n = dec.usize()?;
    for _ in 0..n {
        let sp = dec.span()?;
        let t = dec.tm_ty()?;
        async_call_effects.push(((sp.start, sp.end), t));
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
    let borrow_conflicts = dec.vec(|d| {
        Some(BorrowConflictData {
            start: d.usize()?,
            path: d.path()?,
            mutable: d.bool()?,
            kind: d.u8()?,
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
        borrow_conflicts,
        raise_sites,
        async_call_effects,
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
            enc.bool(u.is_pub);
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
            ret_span: None,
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
