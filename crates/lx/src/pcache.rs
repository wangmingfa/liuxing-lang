//! 前端 lex/parse 按源文件片段缓存（增量编译第二十一批）。
//!
//! 模块展开文本由各源文件片段按模块树顺序拼成；这里不再对整份展开源做一次
//! `lex` + `parse`，而是对每个源文件片段（`SourceMap` 的 chunk）独立缓存
//! **原始解析结果**（`parse_program_items_raw` 的 Item 列表与语法诊断）：
//!
//! - 键只含编译器指纹、原文件路径与该片段原文，不含它在展开文本里的偏移；
//! - AST 里所有 span 经 `SourceMap::cache_span` 落成（原路径，局部偏移），
//!   命中时 `Dec` 用当前 SourceMap 还原到新的展开坐标；
//! - 所有片段拼回模块树后统一走 `finish_parsed_program`（struct 方法提升、
//!   生命周期归一、DSL、derive），与整份解析出口保持同一套变换；
//! - 根文件片段同样走缓存，因此根文件直接项也享受 lex/parse 复用。

use std::collections::HashMap;
use std::path::PathBuf;

use crate::ast::{Item, ModDecl, Program};
use crate::astcodec::{Dec, Enc};
use crate::diagnostics::Diag;
use crate::dslcfg::{DslConfig, DslScopes};
use crate::fcache::frontend_cache_root;
use crate::lexer;
use crate::module::SourceMap;
use crate::parser;

const MAGIC: &[u8; 8] = b"LXFEP002";
const MAGIC_Z: &[u8; 8] = b"LXFEZ002";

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

pub struct Session {
    dir: PathBuf,
    enabled: bool,
    binary_id: String,
    sm: SourceMap,
    pub hits: usize,
    pub misses: usize,
    /// 最近一次 `parse` 展开后所有源文件片段的总记号数（check 路径的
    /// `--verbose` 输出复用；缓存命中时直接读缓存里的计数）。
    pub last_token_count: usize,
}

impl Session {
    pub fn new(sm: &SourceMap, binary_id: &str, enabled: bool) -> Self {
        Session {
            dir: frontend_cache_root().join("parse"),
            enabled,
            binary_id: binary_id.to_string(),
            sm: sm.clone(),
            hits: 0,
            misses: 0,
            last_token_count: 0,
        }
    }

    fn file_key(&self, path: &str, src: &str) -> String {
        let mut h = Fnv64::new();
        // v2: `ExprKind::Dsl.content_start` 从绝对偏移改为相对表达式起点的位移。
        // v3: `ExprKind::Dsl` 新增 `raw_fence`（code 原始围栏）。
        h.feed_str("lx-frontend-parse-v4");
        h.feed_str(&self.binary_id);
        h.feed_str(path);
        h.feed_str(src);
        format!("{:016x}", h.finish())
    }

    fn get_file(&mut self, key: &str) -> Option<(Vec<Item>, Vec<Diag>, usize)> {
        if !self.enabled {
            return None;
        }
        let data = crate::cachecodec::read_payload(
            &self.dir.join(format!("{key}.bin")),
            MAGIC,
            MAGIC_Z,
            key,
        )?;
        let mut dec = Dec::new(&data, &self.sm);
        let items = dec.items()?;
        let token_count = dec.usize()?;
        let nd = dec.usize()?;
        let mut diags = Vec::with_capacity(nd.min(1 << 16));
        for _ in 0..nd {
            let code = dec.str()?;
            let msg = dec.str()?;
            let span = dec.span()?;
            let code: &'static str = Box::leak(code.into_boxed_str());
            diags.push(Diag::new(code, msg, span));
        }
        if !dec.done() {
            return None;
        }
        self.hits += 1;
        Some((items, diags, token_count))
    }

    fn put_file(&mut self, key: &str, items: &[Item], diags: &[Diag], token_count: usize) {
        if !self.enabled {
            return;
        }
        self.misses += 1;
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let mut enc = Enc::new(Some(&self.sm));
        enc.items(items);
        enc.usize(token_count);
        enc.vec(diags, |e, d| {
            e.str(d.code);
            e.str(&d.msg);
            e.span(d.span);
        });
        static TMP_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dst_name = format!("{key}.bin");
        let dst = self.dir.join(&dst_name);
        let tmp = self
            .dir
            .join(format!("{key}.{}.{}.tmp", std::process::id(), seq));
        if !crate::cachecodec::write_payload(&dst, &tmp, MAGIC_Z, key, &enc.buf) {
            return;
        }
        crate::cachegc::maybe_prune(
            &self.dir,
            crate::cachegc::DEFAULT_MAX_BYTES_FRONTEND_PARSE,
            Some(&dst_name),
        );
    }

    /// 按源文件片段缓存拼出原始 Item（未跑 finish 变换），供多作用域与单配置
    /// 两种解析出口共用。
    fn parse_raw(&mut self, diags: &mut Vec<Diag>) -> Program {
        let chunks = self.sm.parse_chunks();
        // module path -> 自己的原始项；children 按首次出现顺序（与展开文件 DFS
        // 顺序一致：core 在前，用户模块按字典序）保留。
        let mut own: HashMap<Vec<String>, Vec<Item>> = HashMap::new();
        let mut children: HashMap<Vec<String>, Vec<Vec<String>>> = HashMap::new();
        fn ensure_path(path: &[String], children: &mut HashMap<Vec<String>, Vec<Vec<String>>>) {
            for depth in 1..=path.len() {
                let parent = path[..depth - 1].to_vec();
                let child = path[..depth].to_vec();
                let entry = children.entry(parent).or_default();
                if !entry.iter().any(|c| *c == child) {
                    entry.push(child);
                }
            }
        }
        children.entry(Vec::new()).or_default();
        let mut token_count = 0usize;
        for (module, path, src, exp_start, _exp_end) in &chunks {
            ensure_path(module, &mut children);
            let key = self.file_key(path, src);
            let (items, file_diags) = if let Some((items, file_diags, tc)) = self.get_file(&key) {
                token_count += tc;
                (items, file_diags)
            } else {
                let mut local = Vec::new();
                let tokens = lexer::lex_at(src, *exp_start, &mut local);
                let tc = tokens.len();
                token_count += tc;
                let items = parser::parse_program_items_raw(&tokens, &mut local);
                self.put_file(&key, &items, &local, tc);
                (items, local)
            };
            diags.extend(file_diags);
            own.entry(module.clone()).or_default().extend(items);
        }
        // 展开文本比各源文件片段多了合成的 `mod NAME {` 包裹、模块文件注释行与
        // 白盒追加段注释：按同一结构生成一份不含源码的「骨架」再词法计数，
        // 让 check --verbose 的记号数与全量 lex 路径逐字一致。
        let mut by_mod: HashMap<Vec<String>, Vec<String>> = HashMap::new();
        for (module, path, _src, _s, _e) in &chunks {
            by_mod.entry(module.clone()).or_default().push(path.clone());
        }
        let mut skeleton = String::new();
        let mut seen_mods: std::collections::HashSet<Vec<String>> =
            std::collections::HashSet::new();
        for cs in children.values() {
            for c in cs {
                if c.is_empty() || !seen_mods.insert(c.clone()) {
                    continue;
                }
                skeleton.push_str("mod x {\n");
                if let Some(paths) = by_mod.get(c)
                    && let Some(p) = paths.first()
                    && !p.is_empty()
                {
                    skeleton.push_str(&format!("// # {p}\n"));
                }
                skeleton.push_str("\n}\n");
            }
        }
        for paths in by_mod.values() {
            // 每个模块的首块是模块文件本体（非根模块的注释已在包裹里计过）；
            // 其后的白盒追加段才各带一段 `\n// # path\n` 注释（两个换行记号）。
            for p in paths.iter().skip(1) {
                skeleton.push_str(&format!("\n// # {p}\n"));
            }
        }
        let mut sk_diags = Vec::new();
        let skel_tokens = lexer::lex(&skeleton, &mut sk_diags).len();
        let expanded_tokens = token_count + skel_tokens - chunks.len();
        self.last_token_count = expanded_tokens;

        fn build_child(
            child: &[String],
            own: &mut HashMap<Vec<String>, Vec<Item>>,
            children: &HashMap<Vec<String>, Vec<Vec<String>>>,
            sm: &SourceMap,
        ) -> Item {
            let name = child.last().cloned().unwrap_or_default();
            let items = build_items(child, own, children, sm);
            Item::Mod(ModDecl {
                span: sm.mod_span(child),
                name,
                items: Some(items),
            })
        }
        fn build_items(
            parent: &[String],
            own: &mut HashMap<Vec<String>, Vec<Item>>,
            children: &HashMap<Vec<String>, Vec<Vec<String>>>,
            sm: &SourceMap,
        ) -> Vec<Item> {
            let is_root = parent.is_empty();
            let is_core = |c: &Vec<String>| c.len() == 1 && c[0] == "core";
            // `lx::hot` 与 core 一样由 module::expand_file_at 排在根文件原文之前，
            // parse 缓存重建 Program 时也必须保持同一拓扑，否则缓存命中的 C 产物
            // 中根函数与 hot 模块里空函数体的相对顺序会漂移（逐字节对拍失败）。
            let is_hot = |c: &Vec<String>| c.len() == 1 && c[0] == "lx";
            let mut out = Vec::new();
            // 展开文本拓扑：core / lx 包裹块在最前，随后是根文件原文，再随后才是
            // 用户顶层模块包裹块（模块内部则是自身原文在前、子模块在后）。
            if is_root {
                if let Some(cs) = children.get(parent) {
                    for child in cs {
                        if is_core(child) || is_hot(child) {
                            out.push(build_child(child, own, children, sm));
                        }
                    }
                }
            }
            out.extend(own.remove(parent).unwrap_or_default());
            if let Some(cs) = children.get(parent) {
                for child in cs {
                    if is_root && (is_core(child) || is_hot(child)) {
                        continue;
                    }
                    out.push(build_child(child, own, children, sm));
                }
            }
            out
        }
        Program {
            items: build_items(&[], &mut own, &children, &self.sm),
            pkg_deps: Vec::new(),
            pkg_prefixes: Vec::new(),
        }
    }

    /// 按源文件片段缓存拼出原始 Item，再统一跑语法变换链。
    pub fn parse(
        &mut self,
        scopes: &DslScopes,
        pkg_prefixes: Vec<String>,
        diags: &mut Vec<Diag>,
    ) -> Program {
        let raw = self.parse_raw(diags);
        parser::finish_parsed_program(raw, diags, scopes, &self.sm, pkg_prefixes)
    }

    /// 单配置解析出口（文档块用）：与 `parse_program_with_dsl` 同一条语法变换链，
    /// 但 raw items 经按文件 chunk 的 parse 缓存复用。
    pub fn parse_cfg(&mut self, cfg: &DslConfig, diags: &mut Vec<Diag>) -> Program {
        let raw = self.parse_raw(diags);
        let p = crate::ast::lower_struct_methods(raw);
        let p = crate::ast::normalize_lifecycle_methods(p);
        let p = crate::dsl::expand_with_cfg_map(p, diags, cfg, &self.sm);
        crate::derive::expand(p, diags)
    }

    pub fn report(&self) {
        if !self.enabled || !crate::cache_env_on("LX_FRONTEND_CACHE_STATS") {
            return;
        }
        crate::compile_status::note(format_args!(
            "frontend-parse-cache: {} hit, {} miss",
            self.hits, self.misses
        ));
    }
}

/// 文档块解析入口：单文件 SourceMap + 配置进缓存键，复用按文件 chunk 的 raw
/// items 缓存；关闭开关与 build/check 一致（`LX_NO_FRONTEND_CACHE=1`）。
pub fn parse_block_cached(src: &str, cfg: &DslConfig, diags: &mut Vec<Diag>) -> Program {
    let sm = SourceMap::single("<doc-block>", src);
    let enabled = !crate::cache_env_on("LX_NO_FRONTEND_CACHE");
    let id = format!("{}|doc-block|{:?}", crate::compiler_fingerprint(), cfg);
    let mut session = Session::new(&sm, &id, enabled);
    let program = session.parse_cfg(cfg, diags);
    session.report();
    program
}
