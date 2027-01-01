//! 模块路径 → 唯一名字（C13.3）。
//!
//! 语义层已经按 `a::b::f` 建好符号表；代码生成层拿到的还是原始 AST（名字是裸的、
//! 模块靠摊平），跨模块同名会撞车。这里在进 codegen 之前做一次**名字改写**：
//!
//! - 每个项的名字换成它在包内的全路径键，`::` 用 `__` 连接（`a::b::f` → `a__b__f`）；
//!   包根项的键就是裸名字，因此根模块生成的 C 符号保持 `lx_foo` 不变。
//! - 所有引用（值路径、类型、结构体字面量、模式）按同一套规则解析后改写成唯一名字，
//!   摊平成单段（枚举变体保留两段 `枚举名::变体`）。
//! - `use` 语句在改写后删掉（名字已经解析成绝对名字）。
//! - 局部变量、泛型参数、内建类型名不动，靠作用域栈判断。
//!
//! 源码标识符禁用 `__`（LX0275），所以这套编码不会与用户名字撞。

use std::collections::{HashMap, HashSet};

use crate::ast::*;

/// 全路径键 → 唯一名字
pub fn mangle(key: &str) -> String {
    key.replace("::", "__")
}

/// 唯一名字 → 展示名（`a__b__f` → `a::b::f`）
pub fn display_name(name: &str) -> String {
    name.replace("__", "::")
}

const BUILTINS: &[&str] = &[
    "Vec", "Map", "Set", "Iter", "Option", "Result", "Range", "str", "bool", "char", "i32", "i64",
    "usize", "u32", "f32", "f64", "Self",
];

pub struct Renamer {
    fns: HashSet<String>,
    consts: HashSet<String>,
    globals: HashSet<String>,
    structs: HashSet<String>,
    enums: HashSet<String>,
    /// trait 的全路径键（跨模块同名 trait 改名成唯一名）
    traits: HashSet<String>,
    /// 函数类型别名的全路径键（只用于类型位置的书写替换）
    aliases: HashSet<String>,
    /// 别名键 -> (原始目标类型, 泛型参数名, 定义所在模块)
    alias_defs: HashMap<String, (Type, Vec<String>, Vec<String>)>,
    /// 别名键 -> 已展开并改写好的函数类型
    alias_bodies: HashMap<String, Type>,
    /// 正在展开的别名栈（防环；sema 已先报 LX0299，这里只防栈溢出）
    alias_active: HashSet<String>,
    /// 模块前缀（"" = 包根）→ use 绑定：名字 → 绝对键
    uses: HashMap<String, HashMap<String, String>>,
    /// `pub use` 重导出别名键 → 目标规范键（供路径解析穿透 facet 到真实定义）
    reexports: HashMap<String, String>,
    /// 依赖别名：这些名字是别的包的根，`@`/裸名查找在包边界停住
    pkg_deps: Vec<String>,
    /// C15：所有依赖包的键前缀，用来算当前模块的包边界
    pkg_prefixes: Vec<String>,
    /// 顶层 `const` 键 -> (声明所在模块, 初值表达式)，用于解析 JSON 对象模式的常量键
    const_defs: HashMap<String, (Vec<String>, Expr)>,
    /// 能编译期求成字符串的 `const` 键 -> 字符串值
    const_str_vals: HashMap<String, String>,
}

/// 改写整个程序：返回摊平 + 改名后的项列表。
pub fn rename_program(prog: &Program) -> Program {
    let mut r = Renamer {
        fns: HashSet::new(),
        consts: HashSet::new(),
        globals: HashSet::new(),
        structs: HashSet::new(),
        enums: HashSet::new(),
        traits: HashSet::new(),
        aliases: HashSet::new(),
        alias_defs: HashMap::new(),
        alias_bodies: HashMap::new(),
        alias_active: HashSet::new(),
        uses: HashMap::new(),
        reexports: HashMap::new(),
        pkg_deps: prog.pkg_deps.clone(),
        pkg_prefixes: prog.pkg_prefixes.clone(),
        const_defs: HashMap::new(),
        const_str_vals: HashMap::new(),
    };
    let mut base = Vec::new();
    r.collect(&prog.items, &mut base);
    r.collect_reexports(&prog.items, &mut base);
    r.collect_uses(&prog.items, &mut base);
    r.collect_alias_defs(&prog.items, &mut base);
    r.resolve_const_strs();

    let mut out = Vec::new();
    let mut base = Vec::new();
    r.rewrite_items(&prog.items, &mut base, &mut out);
    Program {
        pkg_prefixes: prog.pkg_prefixes.clone(),
        items: out,
        pkg_deps: prog.pkg_deps.clone(),
    }
}

impl Renamer {
    // ---- 收集 -----------------------------------------------------------

    fn collect(&mut self, items: &[Item], base: &mut Vec<String>) {
        for it in items {
            match it {
                Item::Fn(f) => {
                    self.fns.insert(key(base, &f.name));
                }
                Item::Struct(s) => {
                    self.structs.insert(key(base, &s.name));
                }
                Item::Enum(e) => {
                    self.enums.insert(key(base, &e.name));
                }
                Item::Trait(t) => {
                    self.traits.insert(key(base, &t.name));
                }
                Item::TypeAlias(t) => {
                    self.aliases.insert(key(base, &t.name));
                }
                Item::Const(c) => {
                    let k = key(base, &c.name);
                    self.consts.insert(k.clone());
                    self.const_defs.insert(k, (base.clone(), c.value.clone()));
                }
                Item::GlobalLet(g) => {
                    self.globals.insert(key(base, &g.name));
                }
                Item::Mod(m) => {
                    if let Some(inner) = &m.items {
                        base.push(m.name.clone());
                        self.collect(inner, base);
                        base.pop();
                    }
                }
                _ => {}
            }
        }
    }

    fn collect_reexports(&mut self, items: &[Item], base: &mut Vec<String>) {
        fn gather(
            items: &[Item],
            base: &mut Vec<String>,
            out: &mut Vec<(Vec<String>, String, Path)>,
        ) {
            for it in items {
                match it {
                    Item::Use(u) if u.is_pub => {
                        let Some(last) = u.path.last().cloned() else {
                            continue;
                        };
                        let bind = u.alias.clone().unwrap_or(last);
                        out.push((base.clone(), bind, u.path.clone()));
                    }
                    Item::Mod(m) => {
                        if let Some(inner) = &m.items {
                            base.push(m.name.clone());
                            gather(inner, base, out);
                            base.pop();
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut pending = Vec::new();
        gather(items, base, &mut pending);
        loop {
            let mut progress = false;
            let mut next = Vec::new();
            for (b, bind, path) in pending {
                if let Some(target) = self.resolve(&b, &path) {
                    let alias = key(&b, &bind);
                    self.reexports.insert(alias, target);
                    progress = true;
                } else {
                    next.push((b, bind, path));
                }
            }
            pending = next;
            if pending.is_empty() || !progress {
                break;
            }
        }
    }

    fn collect_uses(&mut self, items: &[Item], base: &mut Vec<String>) {
        for it in items {
            match it {
                Item::Use(u) => {
                    let Some(last) = u.path.last().cloned() else {
                        continue;
                    };
                    let name = u.alias.clone().unwrap_or(last);
                    if let Some(k) = self.resolve(base, &u.path) {
                        self.uses
                            .entry(base.join("::"))
                            .or_default()
                            .insert(name, k);
                    }
                }
                Item::Mod(m) => {
                    if let Some(inner) = &m.items {
                        base.push(m.name.clone());
                        self.collect_uses(inner, base);
                        base.pop();
                    }
                }
                _ => {}
            }
        }
    }

    /// 收集每个函数类型别名的定义体与所在模块：改写引用前要能按定义处解析体内类型名。
    fn collect_alias_defs(&mut self, items: &[Item], base: &mut Vec<String>) {
        for it in items {
            match it {
                Item::TypeAlias(t) => {
                    let gens: Vec<String> = t.generics.iter().map(|g| g.name.clone()).collect();
                    self.alias_defs
                        .insert(key(base, &t.name), (t.ty.clone(), gens, base.clone()));
                }
                Item::Mod(m) => {
                    if let Some(inner) = &m.items {
                        base.push(m.name.clone());
                        self.collect_alias_defs(inner, base);
                        base.pop();
                    }
                }
                _ => {}
            }
        }
    }

    /// 懒展开一个别名（非泛型）：递归处理体内别名引用并改写类型名，结果缓存。
    fn alias_body(&mut self, k: &str) -> Option<Type> {
        if let Some(t) = self.alias_bodies.get(k) {
            return Some(t.clone());
        }
        let (raw, gens, base) = self.alias_defs.get(k)?.clone();
        if !gens.is_empty() {
            // 泛型别名按使用点实参展开（alias_body_generic），不预展开
            return None;
        }
        if !self.alias_active.insert(k.to_string()) {
            return None;
        }
        let mut t = raw;
        self.rewrite_ty(&mut t, &base, &HashSet::new());
        self.alias_active.remove(k);
        self.alias_bodies.insert(k.to_string(), t.clone());
        Some(t)
    }

    /// 泛型别名的使用点展开：args 与参数名一一对应时替换成目标类型。
    /// 实参个数不符返回 None——sema 已报 LX0238，codegen 侧跳过展开。
    fn alias_body_generic(&mut self, k: &str, args: &[Type], base: &[String]) -> Option<Type> {
        let (raw, gens, def_base) = self.alias_defs.get(k)?.clone();
        if args.len() != gens.len() {
            return None;
        }
        // 先把实参自身改写掉（别名嵌套别名、模块名唯一化）
        let mut bound = Vec::new();
        for (g, a) in gens.iter().zip(args) {
            let mut at = a.clone();
            self.rewrite_ty(&mut at, base, &HashSet::new());
            bound.push((g.clone(), at));
        }
        let mut t = raw;
        self.subst_and_rewrite(&mut t, &bound, &def_base);
        Some(t)
    }

    /// 替换参数引用（单段裸名）并继续改写：目标类型路径唯一化、嵌套别名
    /// 展开都在这一步完成。
    fn subst_and_rewrite(&mut self, t: &mut Type, bound: &[(String, Type)], base: &[String]) {
        let gs: HashSet<String> = bound.iter().map(|(g, _)| g.clone()).collect();
        self.rewrite_ty(t, base, &gs);
        match t {
            Type::Path { path, args } => {
                if path.len() == 1 && args.is_empty() {
                    if let Some((_, rep)) = bound.iter().find(|(g, _)| g == &path[0]) {
                        let mut new = rep.clone();
                        self.rewrite_ty(&mut new, base, &gs);
                        *t = new;
                        return;
                    }
                }
                for a in args.iter_mut() {
                    self.subst_and_rewrite(a, bound, base);
                }
            }
            Type::Ref { inner, .. } => self.subst_and_rewrite(inner, bound, base),
            Type::Array { elem, .. } => self.subst_and_rewrite(elem, bound, base),
            Type::Slice(inner) => self.subst_and_rewrite(inner, bound, base),
            Type::Tuple(ts) => {
                for x in ts {
                    self.subst_and_rewrite(x, bound, base);
                }
            }
            Type::Fn {
                is_mut: _,
                params,
                ret,
            } => {
                for p in params {
                    self.subst_and_rewrite(p, bound, base);
                }
                if let Some(r) = ret {
                    self.subst_and_rewrite(r, bound, base);
                }
            }
            Type::Dyn(parts) => {
                for part in parts {
                    for a in &mut part.args {
                        self.subst_and_rewrite(a, bound, base);
                    }
                    for (_, bt) in &mut part.bindings {
                        self.subst_and_rewrite(bt, bound, base);
                    }
                }
            }
            Type::Raise { base: success, err } => {
                self.subst_and_rewrite(success, bound, base);
                if let RaiseAnn::Concrete(e) = err {
                    self.subst_and_rewrite(e, bound, base);
                }
            }
            Type::Never => {}
        }
    }

    fn resolve_const_strs(&mut self) {
        let keys: Vec<String> = self.const_defs.keys().cloned().collect();
        let mut changed = true;
        while changed {
            changed = false;
            for k in &keys {
                if self.const_str_vals.contains_key(k) {
                    continue;
                }
                let Some((ctx, e)) = self.const_defs.get(k).cloned() else {
                    continue;
                };
                let mut stack = vec![k.clone()];
                if let Some(v) = self.eval_const_str(&e, &ctx, &mut stack) {
                    self.const_str_vals.insert(k.clone(), v);
                    changed = true;
                }
            }
        }
    }

    fn eval_const_str(&self, e: &Expr, ctx: &[String], stack: &mut Vec<String>) -> Option<String> {
        match &e.kind {
            ExprKind::Str(s) => Some(s.clone()),
            ExprKind::Group(inner) => self.eval_const_str(inner, ctx, stack),
            ExprKind::Binary {
                op: BinOp::Add,
                lhs,
                rhs,
            } => {
                let a = self.eval_const_str(lhs, ctx, stack)?;
                let b = self.eval_const_str(rhs, ctx, stack)?;
                Some(a + &b)
            }
            ExprKind::Path(p) => {
                let k = self.resolve(ctx, p)?;
                if stack.iter().any(|x| x == &k) {
                    return None;
                }
                if let Some(v) = self.const_str_vals.get(&k) {
                    return Some(v.clone());
                }
                let (dctx, de) = self.const_defs.get(&k)?.clone();
                stack.push(k);
                let r = self.eval_const_str(&de, &dctx, stack);
                stack.pop();
                r
            }
            _ => None,
        }
    }

    // ---- 解析 -----------------------------------------------------------

    /// 源码路径 → 候选绝对键（与 sema::path_keys 同一套规则）
    /// 当前包的根在模块路径里的长度（入口包 0，依赖包是前缀段数）
    fn pkg_root_len(&self, base: &[String]) -> usize {
        let mut best = 0;
        for p in &self.pkg_prefixes {
            let n = p.split("::").count();
            if n > best && n <= base.len() && p.split("::").zip(base).all(|(a, b)| a == b) {
                best = n;
            }
        }
        best
    }

    fn candidates(&self, base: &[String], segs: &[String]) -> Vec<String> {
        let Some(head) = segs.first() else {
            return Vec::new();
        };
        let floor = self.pkg_root_len(base);
        match head.as_str() {
            "@" => {
                let mut v = base[..floor].to_vec();
                v.extend_from_slice(&segs[1..]);
                vec![v.join("::")]
            }
            "self" => {
                let mut v = base.to_vec();
                v.extend_from_slice(&segs[1..]);
                vec![v.join("::")]
            }
            "super" => {
                let n = segs.iter().take_while(|s| s.as_str() == "super").count();
                let mut v = base.to_vec();
                for _ in 0..n {
                    if v.len() > floor {
                        v.pop();
                    }
                }
                v.extend_from_slice(&segs[n..]);
                vec![v.join("::")]
            }
            _ => {
                let mut out = Vec::new();
                for i in (floor..=base.len()).rev() {
                    let mut v = base[..i].to_vec();
                    v.extend_from_slice(segs);
                    out.push(v.join("::"));
                }
                if floor > 0 && matches!(head.as_str(), "core" | "lx" | "Result" | "Option") {
                    out.push(segs.join("::"));
                }
                out
            }
        }
    }

    fn canonical_key(&self, key: &str) -> Option<String> {
        let mut cur = key.to_string();
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(cur.clone()) {
                return None;
            }
            match self.reexports.get(&cur) {
                Some(t) => cur = t.clone(),
                None => return Some(cur),
            }
        }
    }

    fn item_key(&self, raw: &str) -> Option<String> {
        let c = self.canonical_key(raw)?;
        if self.is_item(&c) { Some(c) } else { None }
    }

    fn resolve(&self, base: &[String], segs: &[String]) -> Option<String> {
        self.candidates(base, segs)
            .into_iter()
            .find_map(|k| self.item_key(&k))
            .or_else(|| self.resolve_alias_path(base, segs))
    }

    /// 多段路径的首段若是 `use` 别名（`use @a::m as M; M::Foo`），
    /// 把别名展开成真实模块键后再解析。类型位置与值位置都走这条补链。
    fn resolve_alias_path(&self, base: &[String], segs: &[String]) -> Option<String> {
        let head = segs.first()?;
        let floor = self.pkg_root_len(base);
        for i in (floor..=base.len()).rev() {
            if let Some(m) = self.uses.get(&base[..i].join("::")) {
                if let Some(prefix) = m.get(head) {
                    let mut k = prefix.clone();
                    for s in &segs[1..] {
                        k.push_str("::");
                        k.push_str(s);
                    }
                    if let Some(c) = self.item_key(&k) {
                        return Some(c);
                    }
                }
            }
        }
        None
    }

    /// 类型位置解析：模块链/`use`/别名路径优先；仍解析不到且是裸名时，
    /// 与 sema 的 `struct_key_of`/`enum_key_of` 对齐，按「类型后缀唯一」兜底
    /// （同包未显式 import 的公开类型）。有歧义则不猜，留待 codegen 前报错。
    fn resolve_type_path(&self, base: &[String], segs: &[String]) -> Option<String> {
        if let Some(k) = self.resolve(base, segs) {
            return Some(k);
        }
        if segs.len() != 1 {
            return None;
        }
        let k = self.unique_suffix(self.structs.iter().chain(self.enums.iter()), &segs[0])?;
        self.item_key(&k)
    }

    fn is_item(&self, k: &str) -> bool {
        self.fns.contains(k)
            || self.consts.contains(k)
            || self.globals.contains(k)
            || self.structs.contains(k)
            || self.enums.contains(k)
            || self.traits.contains(k)
            || self.aliases.contains(k)
    }

    /// 裸名字：模块链 → use 绑定
    fn resolve_bare(&self, base: &[String], name: &str) -> Option<String> {
        let floor = self.pkg_root_len(base);
        for i in (floor..=base.len()).rev() {
            let mut v = base[..i].to_vec();
            v.push(name.to_string());
            let k = v.join("::");
            if let Some(c) = self.item_key(&k) {
                return Some(c);
            }
        }
        for i in (floor..=base.len()).rev() {
            if let Some(m) = self.uses.get(&base[..i].join("::")) {
                if let Some(k) = m.get(name) {
                    if let Some(c) = self.item_key(k) {
                        return Some(c);
                    }
                }
            }
        }
        if floor > 0 && matches!(name, "Result" | "Option") && self.is_item(name) {
            return Some(name.to_string());
        }
        None
    }

    fn enum_of(&self, base: &[String], segs: &[String]) -> Option<String> {
        if segs.len() == 1 {
            if let Some(k) = self.resolve_bare(base, &segs[0]) {
                if self.enums.contains(&k) {
                    return Some(k);
                }
            }
        }
        self.candidates(base, segs)
            .into_iter()
            .find_map(|k| self.item_key(&k))
            .filter(|k| self.enums.contains(k))
            .or_else(|| {
                self.resolve_alias_path(base, segs)
                    .filter(|k| self.enums.contains(k))
            })
            .or_else(|| {
                if segs.len() == 1 {
                    self.unique_suffix(self.enums.iter(), &segs[0])
                } else {
                    None
                }
            })
    }

    fn struct_of(&self, base: &[String], segs: &[String]) -> Option<String> {
        if segs.len() == 1 {
            if let Some(k) = self.resolve_bare(base, &segs[0]) {
                if self.structs.contains(&k) {
                    return Some(k);
                }
            }
        }
        self.candidates(base, segs)
            .into_iter()
            .find_map(|k| self.item_key(&k))
            .filter(|k| self.structs.contains(k))
            .or_else(|| {
                self.resolve_alias_path(base, segs)
                    .filter(|k| self.structs.contains(k))
            })
            .or_else(|| {
                if segs.len() == 1 {
                    self.unique_suffix(self.structs.iter(), &segs[0])
                } else {
                    None
                }
            })
    }

    /// 按「类型后缀唯一」匹配（与 sema 的 `struct_key_of`/`enum_key_of` 兜底一致）。
    fn unique_suffix<'a>(
        &self,
        keys: impl Iterator<Item = &'a String>,
        name: &str,
    ) -> Option<String> {
        let suffix = format!("::{name}");
        let mut hits = keys.filter(|k| k.ends_with(&suffix));
        let first = hits.next()?.clone();
        if hits.next().is_some() {
            None
        } else {
            Some(first)
        }
    }

    fn trait_of(&self, base: &[String], segs: &[String]) -> Option<String> {
        if segs.len() == 1 {
            if let Some(k) = self.resolve_bare(base, &segs[0]) {
                if self.traits.contains(&k) {
                    return Some(k);
                }
            }
        }
        self.candidates(base, segs)
            .into_iter()
            .find_map(|k| self.item_key(&k))
            .filter(|k| self.traits.contains(k))
            .or_else(|| {
                self.resolve_alias_path(base, segs)
                    .filter(|k| self.traits.contains(k))
            })
    }

    fn rewrite_trait_path(&self, path: &mut Path, base: &[String]) {
        if let Some(k) = self.trait_of(base, path) {
            *path = vec![unique_name(&k)];
        }
    }

    fn rewrite_trait_ref(&mut self, tr: &mut TraitRef, base: &[String], gs: &HashSet<String>) {
        self.rewrite_trait_path(&mut tr.path, base);
        for a in &mut tr.args {
            self.rewrite_ty(a, base, gs);
        }
    }

    // ---- 改写 -----------------------------------------------------------

    fn rewrite_items(&mut self, items: &[Item], base: &mut Vec<String>, out: &mut Vec<Item>) {
        for it in items {
            match it {
                Item::Mod(m) => {
                    if let Some(inner) = &m.items {
                        base.push(m.name.clone());
                        self.rewrite_items(inner, base, out);
                        base.pop();
                    }
                }
                Item::Use(_) => {}
                // 别名已在所有类型位置展开完毕，别名声明本身不进 codegen
                Item::TypeAlias(_) => {}
                Item::Fn(f) => {
                    let mut f = f.clone();
                    f.name = unique_name(&key(base, &f.name));
                    let gs = self.generics_of(&f.generics);
                    self.rewrite_fn(&mut f, base, &gs);
                    out.push(Item::Fn(f));
                }
                Item::Struct(s) => {
                    let mut s = s.clone();
                    s.name = unique_name(&key(base, &s.name));
                    self.rewrite_struct(&mut s, base);
                    out.push(Item::Struct(s));
                }
                Item::Enum(e) => {
                    let mut e = e.clone();
                    let key = key(base, &e.name);
                    e.name = unique_name(&key);
                    self.rewrite_enum(&mut e, base);
                    out.push(Item::Enum(e));
                }
                Item::Impl(b) => {
                    let mut b = b.clone();
                    let mut gs = impl_generics(&b.target);
                    for g in &b.generics {
                        gs.insert(g.name.clone());
                    }
                    for g in &mut b.generics {
                        for bd in &mut g.bounds {
                            self.rewrite_trait_ref(bd, base, &gs);
                        }
                    }
                    if let Some(tp) = &mut b.trait_path {
                        self.rewrite_trait_ref(tp, base, &gs);
                    }
                    self.rewrite_ty(&mut b.target, base, &gs);
                    for ab in &mut b.assocs {
                        self.rewrite_ty(&mut ab.ty, base, &gs);
                    }
                    for m in &mut b.methods {
                        let mut mgs = self.generics_of(&m.generics);
                        mgs.extend(gs.iter().cloned());
                        self.rewrite_fn(m, base, &mgs);
                    }
                    out.push(Item::Impl(b));
                }
                Item::Const(c) => {
                    let mut c = c.clone();
                    c.name = unique_name(&key(base, &c.name));
                    self.rewrite_ty(&mut c.ty, base, &HashSet::new());
                    self.rewrite_expr(&mut c.value, base, &mut vec![HashSet::new()]);
                    out.push(Item::Const(c));
                }
                Item::GlobalLet(g) => {
                    let mut g = g.clone();
                    g.name = unique_name(&key(base, &g.name));
                    if let Some(t) = &mut g.ty {
                        self.rewrite_ty(t, base, &HashSet::new());
                    }
                    self.rewrite_expr(&mut g.value, base, &mut vec![HashSet::new()]);
                    out.push(Item::GlobalLet(g));
                }
                Item::Trait(t) => {
                    let mut t = t.clone();
                    let key = key(base, &t.name);
                    t.name = unique_name(&key);
                    let gs = self.generics_of(&t.generics);
                    for g in &mut t.generics {
                        for bd in &mut g.bounds {
                            self.rewrite_trait_ref(bd, base, &gs);
                        }
                    }
                    for p in &mut t.supers {
                        self.rewrite_trait_ref(p, base, &gs);
                    }
                    for a in &mut t.assocs {
                        for bd in &mut a.bounds {
                            self.rewrite_trait_ref(bd, base, &gs);
                        }
                        if let Some(d) = &mut a.default {
                            self.rewrite_ty(d, base, &gs);
                        }
                    }
                    for m in &mut t.methods {
                        self.rewrite_fnsig(m, base, &gs);
                    }
                    out.push(Item::Trait(t));
                }
                Item::ExternType(t) => out.push(Item::ExternType(t.clone())),
            }
        }
    }

    fn generics_of(&self, gs: &[GenericParam]) -> HashSet<String> {
        gs.iter().map(|g| g.name.clone()).collect()
    }

    fn rewrite_struct(&mut self, s: &mut StructDecl, base: &[String]) {
        let gs = self.generics_of(&s.generics);
        for g in &mut s.generics {
            for bd in &mut g.bounds {
                self.rewrite_trait_ref(bd, base, &gs);
            }
        }
        for f in &mut s.fields {
            self.rewrite_ty(&mut f.ty, base, &gs);
        }
    }

    fn rewrite_enum(&mut self, e: &mut EnumDecl, base: &[String]) {
        let gs = self.generics_of(&e.generics);
        for g in &mut e.generics {
            for bd in &mut g.bounds {
                self.rewrite_trait_ref(bd, base, &gs);
            }
        }
        for v in &mut e.variants {
            match &mut v.fields {
                VariantFields::Unit => {}
                VariantFields::Tuple(ts) => {
                    for t in ts {
                        self.rewrite_ty(t, base, &gs);
                    }
                }
                VariantFields::Struct(fs) => {
                    for f in fs {
                        self.rewrite_ty(&mut f.ty, base, &gs);
                    }
                }
            }
        }
    }

    fn rewrite_fn(&mut self, f: &mut FnDecl, base: &[String], gs: &HashSet<String>) {
        for g in &mut f.generics {
            for bd in &mut g.bounds {
                self.rewrite_trait_ref(bd, base, gs);
            }
        }
        for p in &mut f.params {
            if let Some(t) = &mut p.ty {
                self.rewrite_ty(t, base, gs);
            }
        }
        if let Some(r) = &mut f.ret {
            self.rewrite_ty(r, base, gs);
        }
        let mut scopes = vec![HashSet::new()];
        for p in &f.params {
            if let Some(n) = &p.name {
                scopes[0].insert(n.clone());
            }
        }
        if let Some(b) = &mut f.body {
            self.rewrite_block(b, base, &mut scopes);
        }
    }

    fn rewrite_fnsig(&mut self, m: &mut FnSig, base: &[String], trait_gs: &HashSet<String>) {
        let mut gs = trait_gs.clone();
        gs.extend(self.generics_of(&m.generics));
        for g in &mut m.generics {
            for bd in &mut g.bounds {
                self.rewrite_trait_ref(bd, base, &gs);
            }
        }
        for p in &mut m.params {
            if let Some(t) = &mut p.ty {
                self.rewrite_ty(t, base, &gs);
            }
        }
        if let Some(r) = &mut m.ret {
            self.rewrite_ty(r, base, &gs);
        }
        let mut scopes = vec![gs];
        for p in &m.params {
            if let Some(n) = &p.name {
                scopes[0].insert(n.clone());
            }
        }
        if let Some(b) = &mut m.body {
            self.rewrite_block(b, base, &mut scopes);
        }
    }

    fn rewrite_ty(&mut self, t: &mut Type, base: &[String], gs: &HashSet<String>) {
        // 函数类型别名是纯书写别名：在类型位置直接替换成展开后的 `fn(...)`，
        // 后续 codegen 不必感知别名（与 sema 的展开保持同一口径）。
        if let Type::Path { path, args } = t {
            let protected = path.len() == 1 && (gs.contains(&path[0]) || is_builtin(&path[0]));
            if !protected {
                if let Some(k) = self.resolve_type_path(base, path) {
                    if self.aliases.contains(&k) {
                        if args.is_empty() {
                            if let Some(body) = self.alias_body(&k) {
                                *t = body;
                                return;
                            }
                        } else if let Some(body) = self.alias_body_generic(&k, args, base) {
                            *t = body;
                            return;
                        }
                    }
                }
            }
        }
        match t {
            Type::Path { path, args } => {
                for a in args.iter_mut() {
                    self.rewrite_ty(a, base, gs);
                }
                if path.len() == 1 && (gs.contains(&path[0]) || is_builtin(&path[0])) {
                    return;
                }
                if let Some(k) = self.resolve_type_path(base, path) {
                    if self.structs.contains(&k) || self.enums.contains(&k) {
                        *path = vec![unique_name(&k)];
                    }
                }
            }
            Type::Ref { inner, .. } | Type::Slice(inner) => self.rewrite_ty(inner, base, gs),
            Type::Array { elem, len } => {
                self.rewrite_ty(elem, base, gs);
                self.rewrite_expr(len, base, &mut vec![HashSet::new()]);
            }
            Type::Tuple(ts) => {
                for x in ts {
                    self.rewrite_ty(x, base, gs);
                }
            }
            Type::Fn { params, ret, .. } => {
                for p in params {
                    self.rewrite_ty(p, base, gs);
                }
                if let Some(r) = ret {
                    self.rewrite_ty(r, base, gs);
                }
            }
            Type::Dyn(parts) => {
                for part in parts {
                    self.rewrite_trait_path(&mut part.path, base);
                    for a in &mut part.args {
                        self.rewrite_ty(a, base, gs);
                    }
                    for (_, bt) in &mut part.bindings {
                        self.rewrite_ty(bt, base, gs);
                    }
                }
            }
            Type::Raise { base: success, err } => {
                self.rewrite_ty(success, base, gs);
                if let RaiseAnn::Concrete(e) = err {
                    self.rewrite_ty(e, base, gs);
                }
            }
            Type::Never => {}
        }
    }

    fn rewrite_block(&mut self, b: &mut Block, base: &[String], scopes: &mut Vec<HashSet<String>>) {
        scopes.push(HashSet::new());
        for s in &mut b.stmts {
            self.rewrite_stmt(s, base, scopes);
        }
        scopes.pop();
    }

    fn rewrite_stmt(&mut self, s: &mut Stmt, base: &[String], scopes: &mut Vec<HashSet<String>>) {
        match &mut s.kind {
            StmtKind::Let { pat, ty, init, .. } => {
                self.rewrite_expr(init, base, scopes);
                if let Some(t) = ty {
                    self.rewrite_ty(t, base, &HashSet::new());
                }
                self.rewrite_pat(pat, base, scopes);
                let mut names = HashSet::new();
                pat_bindings(pat, &mut names);
                if let Some(top) = scopes.last_mut() {
                    top.extend(names);
                }
            }
            StmtKind::Defer(e)
            | StmtKind::ErrDefer(e)
            | StmtKind::Return(Some(e))
            | StmtKind::Break { value: Some(e), .. } => self.rewrite_expr(e, base, scopes),
            StmtKind::Return(None)
            | StmtKind::Break { value: None, .. }
            | StmtKind::Continue { label: _ } => {}
            StmtKind::Assign { place, value, .. } => {
                self.rewrite_expr(place, base, scopes);
                self.rewrite_expr(value, base, scopes);
            }
            StmtKind::While { cond, body, .. } => {
                self.rewrite_expr(cond, base, scopes);
                self.rewrite_block(body, base, scopes);
            }
            StmtKind::Loop { body, .. } => self.rewrite_block(body, base, scopes),
            StmtKind::For {
                pat,
                index_pat,
                iter,
                body,
                label: _,
            } => {
                self.rewrite_expr(iter, base, scopes);
                self.rewrite_pat(pat, base, scopes);
                if let Some(ip) = index_pat {
                    self.rewrite_pat(ip, base, scopes);
                }
                scopes.push(HashSet::new());
                let mut names = HashSet::new();
                pat_bindings(pat, &mut names);
                if let Some(ip) = index_pat {
                    pat_bindings(ip, &mut names);
                }
                if let Some(top) = scopes.last_mut() {
                    top.extend(names);
                }
                for st in &mut body.stmts {
                    self.rewrite_stmt(st, base, scopes);
                }
                scopes.pop();
            }
            StmtKind::Expr { expr, .. } => self.rewrite_expr(expr, base, scopes),
        }
    }

    fn rewrite_pat(&mut self, p: &mut Pat, base: &[String], scopes: &mut Vec<HashSet<String>>) {
        match p {
            Pat::Wild | Pat::Binding(..) => {}
            Pat::Literal(e) => self.rewrite_expr(e, base, scopes),
            Pat::Range { lo, hi, .. } => {
                if let Some(x) = lo {
                    self.rewrite_expr(x, base, scopes);
                }
                if let Some(x) = hi {
                    self.rewrite_expr(x, base, scopes);
                }
            }
            Pat::Tuple(ps) | Pat::Or(ps) => {
                for x in ps {
                    self.rewrite_pat(x, base, scopes);
                }
            }
            Pat::Array { items, .. } => {
                for x in items {
                    self.rewrite_pat(x, base, scopes);
                }
            }
            Pat::Struct { path, fields, .. } => {
                if let Some(k) = self.struct_of(base, path) {
                    *path = vec![unique_name(&k)];
                }
                for (_, x) in fields {
                    self.rewrite_pat(x, base, scopes);
                }
            }
            Pat::Variant { path, fields, .. } => {
                self.rewrite_variant_path(path, base);
                if let Some(fs) = fields {
                    for x in fs {
                        self.rewrite_pat(x, base, scopes);
                    }
                }
            }
            Pat::JsonObject { fields, .. } => {
                for (key, _, x) in fields.iter_mut() {
                    if let JsonPatKey::Path(path, _) = key {
                        if let Some(k) = self.resolve(base, path) {
                            if let Some(v) = self.const_str_vals.get(&k) {
                                *key = JsonPatKey::Str(v.clone());
                            }
                        }
                    }
                    self.rewrite_pat(x, base, scopes);
                }
            }
            Pat::As { pat, .. } => self.rewrite_pat(pat, base, scopes),
            Pat::With { pat, defaults } => {
                self.rewrite_pat(pat, base, scopes);
                for (_, e, _) in defaults {
                    self.rewrite_expr(e, base, scopes);
                }
            }
        }
    }

    /// 枚举变体路径：`C::Red` / `@m::C::Red` → `枚举唯一名::Red`
    fn rewrite_variant_path(&mut self, path: &mut Path, base: &[String]) {
        if path.len() < 2 {
            return;
        }
        let prefix = &path[..path.len() - 1];
        // 作用域内的确切类型优先于「后缀唯一」兜底：`Node::make` 里的 `Node` 若已
        // 解析到根 struct，就不能被 core::regex 里同短名的 enum `Node` 抢走当变体路径。
        if prefix.len() == 1 {
            if let Some(k) = self.resolve_bare(base, &prefix[0]) {
                let v = path.last().cloned().unwrap_or_default();
                if self.enums.contains(&k) || self.structs.contains(&k) {
                    *path = vec![unique_name(&k), v];
                    return;
                }
            }
        }
        if let Some(k) = self.enum_of(base, prefix) {
            let v = path.last().cloned().unwrap_or_default();
            *path = vec![unique_name(&k), v];
            return;
        }
        // `T::func` 关联函数：前缀是结构体 / 枚举（模块内或 `@mod::T` / use 导入）
        if let Some(k) = self.struct_of(base, prefix) {
            let v = path.last().cloned().unwrap_or_default();
            *path = vec![unique_name(&k), v];
            return;
        }
        // `C::Red` 这种：末段的前缀本身就是包根里的枚举
        let last_prefix = vec![path[path.len() - 2].clone()];
        if let Some(k) = self.enum_of(base, &last_prefix) {
            let v = path.last().cloned().unwrap_or_default();
            *path = vec![unique_name(&k), v];
            return;
        }
        if let Some(k) = self.struct_of(base, &last_prefix) {
            let v = path.last().cloned().unwrap_or_default();
            *path = vec![unique_name(&k), v];
        }
    }

    fn rewrite_expr(&mut self, e: &mut Expr, base: &[String], scopes: &mut Vec<HashSet<String>>) {
        match &mut e.kind {
            ExprKind::Int { .. }
            | ExprKind::Float { .. }
            | ExprKind::Str(_)
            | ExprKind::Char(_)
            | ExprKind::Byte(_)
            | ExprKind::Bool(_)
            | ExprKind::SelfExpr
            | ExprKind::Dsl { .. } => {}
            ExprKind::GenericPath { path, args } => {
                self.rewrite_value_path(path, base, scopes);
                for a in args.iter_mut() {
                    self.rewrite_ty(a, base, &HashSet::new());
                }
            }
            ExprKind::Path(p) => self.rewrite_value_path(p, base, scopes),
            ExprKind::Unary { expr, .. }
            | ExprKind::Try(expr)
            | ExprKind::Group(expr)
            | ExprKind::Raise(expr) => self.rewrite_expr(expr, base, scopes),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.rewrite_expr(lhs, base, scopes);
                self.rewrite_expr(rhs, base, scopes);
            }
            ExprKind::Call { callee, args, .. } => {
                self.rewrite_expr(callee, base, scopes);
                for a in args {
                    self.rewrite_expr(a, base, scopes);
                }
            }
            ExprKind::Index { base: b, index } => {
                self.rewrite_expr(b, base, scopes);
                self.rewrite_expr(index, base, scopes);
            }
            ExprKind::Slice {
                base: b, lo, hi, ..
            } => {
                self.rewrite_expr(b, base, scopes);
                if let Some(x) = lo {
                    self.rewrite_expr(x, base, scopes);
                }
                if let Some(x) = hi {
                    self.rewrite_expr(x, base, scopes);
                }
            }
            ExprKind::Field { base: b, .. } => self.rewrite_expr(b, base, scopes),
            ExprKind::Cast { expr, ty } => {
                self.rewrite_expr(expr, base, scopes);
                self.rewrite_ty(ty, base, &HashSet::new());
            }
            ExprKind::Tuple(xs) | ExprKind::Array(xs) => {
                for x in xs {
                    self.rewrite_expr(x, base, scopes);
                }
            }
            ExprKind::JsonObject(fields) => {
                for (_, v) in fields {
                    self.rewrite_expr(v, base, scopes);
                }
            }
            ExprKind::ArrayRepeat { elem, count } => {
                self.rewrite_expr(elem, base, scopes);
                self.rewrite_expr(count, base, scopes);
            }
            ExprKind::Block(b) | ExprKind::Loop { body: b, .. } => {
                self.rewrite_block(b, base, scopes)
            }
            ExprKind::OrElse { operand, block, .. } => {
                self.rewrite_expr(operand, base, scopes);
                self.rewrite_block(block, base, scopes);
            }
            ExprKind::Catch {
                operand,
                bind,
                block,
            } => {
                self.rewrite_expr(operand, base, scopes);
                // 绑定是本地的：进块前把名字登记成一个新作用域，避免块内的
                // `e` 被误当成模块路径改写
                let mut inner = scopes.clone();
                inner.push(HashSet::from_iter(bind.iter().cloned()));
                self.rewrite_block(block, base, &mut inner);
            }
            ExprKind::If {
                cond,
                then_block,
                else_,
            } => {
                self.rewrite_expr(cond, base, scopes);
                self.rewrite_block(then_block, base, scopes);
                if let Some(x) = else_ {
                    self.rewrite_expr(x, base, scopes);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.rewrite_expr(scrutinee, base, scopes);
                for arm in arms {
                    scopes.push(HashSet::new());
                    self.rewrite_pat(&mut arm.pat, base, scopes);
                    let mut names = HashSet::new();
                    pat_bindings(&arm.pat, &mut names);
                    if let Some(top) = scopes.last_mut() {
                        top.extend(names);
                    }
                    if let Some(g) = &mut arm.guard {
                        self.rewrite_expr(g, base, scopes);
                    }
                    self.rewrite_expr(&mut arm.body, base, scopes);
                    scopes.pop();
                }
            }
            ExprKind::Closure { params, ret, body } => {
                for p in params.iter_mut() {
                    if let Some(t) = &mut p.ty {
                        self.rewrite_ty(t, base, &HashSet::new());
                    }
                }
                if let Some(r) = ret {
                    self.rewrite_ty(r, base, &HashSet::new());
                }
                scopes.push(HashSet::new());
                for p in params.iter() {
                    if let Some(n) = &p.name {
                        if let Some(top) = scopes.last_mut() {
                            top.insert(n.clone());
                        }
                    }
                }
                match body {
                    ClosureBody::Expr(x) => self.rewrite_expr(x, base, scopes),
                    ClosureBody::Block(b) => {
                        for st in &mut b.stmts {
                            self.rewrite_stmt(st, base, scopes);
                        }
                    }
                }
                scopes.pop();
            }
            ExprKind::SpawnThread { body } => self.rewrite_expr(body, base, scopes),
            // §17.3：spawn 的 body 也是 0 参闭包，走同一条捕获改名管线
            ExprKind::Spawn { body } => self.rewrite_expr(body, base, scopes),
            ExprKind::SpawnBlocking { body } => self.rewrite_expr(body, base, scopes),
            // §16.6：task_group 块内的 spawn 捕获同样要跟着改名
            ExprKind::TaskGroup { body } => self.rewrite_block(body, base, scopes),
            ExprKind::Await { base: inner } => self.rewrite_expr(inner, base, scopes),
            ExprKind::StructLit { path, fields, rest } => {
                // `@m::P { }` 整条是结构体；否则末段当变体
                if let Some(k) = self.struct_of(base, path) {
                    *path = vec![unique_name(&k)];
                } else {
                    self.rewrite_variant_path(path, base);
                }
                for f in fields {
                    if let Some(v) = &mut f.value {
                        self.rewrite_expr(v, base, scopes);
                    }
                }
                // 函数式更新的基值也是普通表达式，里面的路径同样要摊平
                if let Some(r) = rest {
                    self.rewrite_expr(r, base, scopes);
                }
            }
            ExprKind::Range { lo, hi, .. } => {
                if let Some(x) = lo {
                    self.rewrite_expr(x, base, scopes);
                }
                if let Some(x) = hi {
                    self.rewrite_expr(x, base, scopes);
                }
            }
        }
    }

    fn rewrite_value_path(&mut self, path: &mut Path, base: &[String], scopes: &[HashSet<String>]) {
        if path.len() == 1 {
            let name = path[0].clone();
            if scopes.iter().any(|s| s.contains(&name)) {
                return;
            }
            if let Some(k) = self.resolve_bare(base, &name) {
                *path = vec![unique_name(&k)];
            }
            return;
        }
        // 多段：先按项解析，再按「枚举::变体」解析
        if let Some(k) = self.resolve(base, path) {
            *path = vec![unique_name(&k)];
            return;
        }
        self.rewrite_variant_path(path, base);
    }
}

fn key(base: &[String], name: &str) -> String {
    if base.is_empty() {
        name.to_string()
    } else {
        format!("{}::{}", base.join("::"), name)
    }
}

fn unique_name(key: &str) -> String {
    mangle(key)
}

fn is_builtin(name: &str) -> bool {
    BUILTINS.contains(&name)
}

fn impl_generics(t: &Type) -> HashSet<String> {
    match t {
        Type::Path { args, .. } => args.iter().flat_map(type_params).collect(),
        _ => HashSet::new(),
    }
}

/// 类型里出现的单段大写字面名（当作 impl 的泛型参数）
fn type_params(t: &Type) -> Vec<String> {
    match t {
        Type::Path { path, .. } if path.len() == 1 => vec![path[0].clone()],
        _ => Vec::new(),
    }
}

fn pat_bindings(p: &Pat, out: &mut HashSet<String>) {
    match p {
        Pat::Binding(n, _) => {
            out.insert(n.clone());
        }
        Pat::Range { .. } => {}
        Pat::Tuple(ps) | Pat::Or(ps) => {
            for x in ps {
                pat_bindings(x, out);
            }
        }
        Pat::Array {
            items, rest_name, ..
        } => {
            if let Some((name, _)) = rest_name {
                out.insert(name.clone());
            }
            for x in items {
                pat_bindings(x, out);
            }
        }
        Pat::Variant {
            fields: Some(fs), ..
        } => {
            for x in fs {
                pat_bindings(x, out);
            }
        }
        Pat::Struct { fields, .. } => {
            for (_, x) in fields {
                pat_bindings(x, out);
            }
        }
        Pat::JsonObject { fields, .. } => {
            for (_, _, x) in fields {
                pat_bindings(x, out);
            }
        }
        Pat::As { pat, name, .. } => {
            out.insert(name.clone());
            pat_bindings(pat, out);
        }
        Pat::With { pat, defaults } => {
            for (name, _, _) in defaults {
                out.insert(name.clone());
            }
            pat_bindings(pat, out);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renamed(src: &str) -> Program {
        let mut diags = Vec::new();
        let toks = crate::lexer::lex(src, &mut diags);
        let prog = crate::parser::parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "{diags:?}");
        rename_program(&prog)
    }

    fn fn_names(p: &Program) -> Vec<String> {
        p.items
            .iter()
            .filter_map(|it| match it {
                Item::Fn(f) => Some(f.name.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn mangle_roundtrip() {
        assert_eq!(mangle("a::b::f"), "a__b__f");
        assert_eq!(display_name("a__b__f"), "a::b::f");
        assert_eq!(mangle("main"), "main");
    }

    #[test]
    fn dep_package_prefix_kept_in_mangled_names() {
        // 依赖 `json` 的根模块和子模块都带上别名段
        let mut diags = Vec::new();
        let toks = crate::lexer::lex(
            "mod json {\n  pub fn parse(): i32 { @util::twice() }\n  mod util {\n    pub fn twice(): i32 { 2 }\n  }\n}\nfn main() { println(json::parse()) }",
            &mut diags,
        );
        let mut prog = crate::parser::parse_program(&toks, &mut diags);
        prog.pkg_deps = vec!["json".to_string()];
        let p = rename_program(&prog);
        assert_eq!(
            fn_names(&p),
            vec!["json__parse", "json__util__twice", "main"]
        );
    }

    #[test]
    fn flattens_mods_and_mangles_names() {
        let p = renamed("mod a {\n  pub fn f() {}\n}\nmod b {\n  pub fn f() {}\n}\nfn main() {}\n");
        assert_eq!(fn_names(&p), vec!["a__f", "b__f", "main"]);
        assert!(p.items.iter().all(|it| !matches!(it, Item::Mod(_))));
    }

    #[test]
    fn use_imported_type_is_rewritten_to_unique_name() {
        let src = "mod scroll {\n  pub struct Geom { pub h: i32 }\n}\nmod log {\n  use @scroll::Geom\n  pub fn f(g: &Geom): Geom { return g }\n}\nfn main() {\n}\n";
        let mut diags = Vec::new();
        let toks = crate::lexer::lex(src, &mut diags);
        let prog = crate::parser::parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "{diags:?}");
        let p = rename_program(&prog);
        let f = p
            .items
            .iter()
            .find_map(|it| match it {
                Item::Fn(f) if f.name == "log__f" => Some(f),
                _ => None,
            })
            .expect("缺少 log__f");
        match &f.params[0].ty {
            Some(Type::Ref { inner, .. }) => match inner.as_ref() {
                Type::Path { path, .. } => assert_eq!(path, &vec!["scroll__Geom".to_string()]),
                other => panic!("参数类型不是 Path：{other:?}"),
            },
            other => panic!("参数类型异常：{other:?}"),
        }
        match &f.ret {
            Some(Type::Path { path, .. }) => assert_eq!(path, &vec!["scroll__Geom".to_string()]),
            other => panic!("返回类型异常：{other:?}"),
        }
    }

    #[test]
    fn unimported_sibling_type_uses_unique_suffix_in_signatures_and_literals() {
        let src = "mod widget {\n  pub struct TextSpan { pub text: str }\n}\nmod paint {\n  pub fn f(spans: &Vec<TextSpan>): TextSpan { return TextSpan { text: \"x\" } }\n}\nfn main() {}\n";
        let p = renamed(src);
        let f = p
            .items
            .iter()
            .find_map(|it| match it {
                Item::Fn(f) if f.name == "paint__f" => Some(f),
                _ => None,
            })
            .expect("缺少 paint__f");
        match &f.params[0].ty {
            Some(Type::Ref { inner, .. }) => match inner.as_ref() {
                Type::Path { args, .. } => match &args[0] {
                    Type::Path { path, .. } => {
                        assert_eq!(path, &vec!["widget__TextSpan".to_string()])
                    }
                    other => panic!("泛型实参不是 Path：{other:?}"),
                },
                other => panic!("参数类型不是 Path：{other:?}"),
            },
            other => panic!("参数类型异常：{other:?}"),
        }
        match &f.ret {
            Some(Type::Path { path, .. }) => {
                assert_eq!(path, &vec!["widget__TextSpan".to_string()])
            }
            other => panic!("返回类型异常：{other:?}"),
        }
        match &f.body.as_ref().unwrap().stmts[0].kind {
            StmtKind::Return(Some(crate::ast::Expr {
                kind: ExprKind::StructLit { path, .. },
                ..
            })) => assert_eq!(path, &vec!["widget__TextSpan".to_string()]),
            other => panic!("返回语句异常：{other:?}"),
        }
    }

    #[test]
    fn ambiguous_short_type_is_not_rewritten() {
        let src = "mod a { pub struct Dup {} }\nmod b { pub struct Dup {} }\nmod c { pub fn f(v: &Dup) {} }\nfn main() {}\n";
        let p = renamed(src);
        let f = p
            .items
            .iter()
            .find_map(|it| match it {
                Item::Fn(f) if f.name == "c__f" => Some(f),
                _ => None,
            })
            .expect("缺少 c__f");
        match &f.params[0].ty {
            Some(Type::Ref { inner, .. }) => match inner.as_ref() {
                Type::Path { path, .. } => assert_eq!(path, &vec!["Dup".to_string()]),
                other => panic!("参数类型不是 Path：{other:?}"),
            },
            other => panic!("参数类型异常：{other:?}"),
        }
    }

    #[test]
    fn dep_package_resolves_lx_hot_static_assoc_path() {
        let src = "mod lx { mod hot { struct Encoder {} impl Encoder { fn object(): i32 { return 1 } } } }\nmod dep { pub fn f(): i32 { return lx::hot::Encoder::object() } }\n";
        let mut diags = Vec::new();
        let toks = crate::lexer::lex(src, &mut diags);
        let mut prog = crate::parser::parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "{diags:?}");
        prog.pkg_prefixes = vec!["dep".to_string()];
        let p = rename_program(&prog);
        let dep = p
            .items
            .iter()
            .find_map(|it| match it {
                Item::Fn(f) if f.name == "dep__f" => Some(f),
                _ => None,
            })
            .expect("缺少 dep__f");
        let Some(crate::ast::StmtKind::Return(Some(Expr {
            kind: ExprKind::Call { callee, .. },
            ..
        }))) = dep
            .body
            .as_ref()
            .and_then(|b| b.stmts.first().map(|s| &s.kind))
        else {
            panic!("dep__f 体结构异常");
        };
        match &callee.kind {
            ExprKind::Path(p) => assert_eq!(
                p,
                &vec!["lx__hot__Encoder".to_string(), "object".to_string()]
            ),
            other => panic!("callee 不是路径：{other:?}"),
        }
    }
}
