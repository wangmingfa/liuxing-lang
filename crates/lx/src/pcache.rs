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
use crate::dslcfg::DslScopes;
use crate::fcache::frontend_cache_root;
use crate::lexer;
use crate::module::SourceMap;
use crate::parser;

const MAGIC: &[u8; 8] = b"LXFEP001";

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
        }
    }

    fn file_key(&self, path: &str, src: &str) -> String {
        let mut h = Fnv64::new();
        h.feed_str("lx-frontend-parse-v1");
        h.feed_str(&self.binary_id);
        h.feed_str(path);
        h.feed_str(src);
        format!("{:016x}", h.finish())
    }

    fn get_file(&mut self, key: &str) -> Option<(Vec<Item>, Vec<Diag>)> {
        if !self.enabled {
            return None;
        }
        let data = std::fs::read(self.dir.join(format!("{key}.bin"))).ok()?;
        if data.len() < 24 || &data[..8] != MAGIC || &data[8..24] != key.as_bytes() {
            return None;
        }
        let mut dec = Dec::new(&data[24..], &self.sm);
        let items = dec.items()?;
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
        Some((items, diags))
    }

    fn put_file(&mut self, key: &str, items: &[Item], diags: &[Diag]) {
        if !self.enabled {
            return;
        }
        self.misses += 1;
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let mut enc = Enc::new(Some(&self.sm));
        enc.items(items);
        enc.vec(diags, |e, d| {
            e.str(d.code);
            e.str(&d.msg);
            e.span(d.span);
        });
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

    /// 按源文件片段缓存拼出原始 Item，再统一跑语法变换链。
    pub fn parse(
        &mut self,
        scopes: &DslScopes,
        pkg_prefixes: Vec<String>,
        diags: &mut Vec<Diag>,
    ) -> Program {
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
        for (module, path, src, exp_start, _exp_end) in &chunks {
            ensure_path(module, &mut children);
            let key = self.file_key(path, src);
            let (items, file_diags) = if let Some(v) = self.get_file(&key) {
                v
            } else {
                let mut local = Vec::new();
                let tokens = lexer::lex_at(src, *exp_start, &mut local);
                let items = parser::parse_program_items_raw(&tokens, &mut local);
                self.put_file(&key, &items, &local);
                (items, local)
            };
            diags.extend(file_diags);
            own.entry(module.clone()).or_default().extend(items);
        }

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
            let mut out = Vec::new();
            // 展开文本拓扑：core 包裹块在最前，随后是根文件原文，再随后才是
            // 用户顶层模块包裹块（模块内部则是自身原文在前、子模块在后）。
            if is_root {
                if let Some(cs) = children.get(parent) {
                    for child in cs {
                        if is_core(child) {
                            out.push(build_child(child, own, children, sm));
                        }
                    }
                }
            }
            out.extend(own.remove(parent).unwrap_or_default());
            if let Some(cs) = children.get(parent) {
                for child in cs {
                    if is_root && is_core(child) {
                        continue;
                    }
                    out.push(build_child(child, own, children, sm));
                }
            }
            out
        }
        let raw = Program {
            items: build_items(&[], &mut own, &children, &self.sm),
            pkg_deps: Vec::new(),
            pkg_prefixes: Vec::new(),
        };
        parser::finish_parsed_program(raw, diags, scopes, &self.sm, pkg_prefixes)
    }

    pub fn report(&self) {
        if !self.enabled || !crate::cache_env_on("LX_FRONTEND_CACHE_STATS") {
            return;
        }
        eprintln!(
            "frontend-parse-cache: {} hit, {} miss",
            self.hits, self.misses
        );
    }
}
