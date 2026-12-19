//! 构建期算一枚「前端规则指纹」，供 `lx check` / `lx build` 的结果缓存做失效判据。
//!
//! 背景（建议 3）：原来 `CheckCache::key` 的 `binary_id` 是**整份 exe 字节**的哈希，
//! 改任意一行代码重建二进制，508 条检查缓存全失效（debug 冷检查 55 s 白跑）。
//! 而检查结论只取决于前端（lexer/parser/sema/lint）与内嵌 core，与 `main.rs` 里的
//! CLI 管道无关。所以这里把 `src/` 下除 `main.rs` 以外的源文件整体哈希进
//! `LX_FRONTEND_HASH`：改 `sema.rs` 让缓存失效（必须的），改 `main.rs` 不再失效。
//!
//! 改 `main.rs` 里影响缓存内容的逻辑（诊断文案/诊断过滤/汇总口径）时，要把
//! `main.rs` 的 `CACHE_RULES_VERSION` 加一——那是唯一不会自动失效的口子。
//! 内嵌 core 源码由运行时内容哈希覆盖（见 `main::compiler_fingerprint`）。

use std::path::{Path, PathBuf};

fn main() {
    // 目录级跟踪：src 下任何文件变动都重跑本脚本（哈希不变则不会触发重编译）
    println!("cargo:rerun-if-changed=src");

    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let mut files: Vec<PathBuf> = Vec::new();
    collect_rs(&root.join("src"), &mut files);
    files.retain(|p| p.file_name().and_then(|n| n.to_str()) != Some("main.rs"));
    files.sort();

    let mut h = FNV_OFFSET;
    for p in &files {
        let rel = p
            .strip_prefix(&root)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/");
        fnv_feed(&mut h, rel.as_bytes());
        let bytes = std::fs::read(p).unwrap_or_else(|e| panic!("读不到 {}: {e}", p.display()));
        // 归一掉 CR：Windows 上 checkout 成 CRLF 时，同一份源码在不同平台哈希一致
        let lf: Vec<u8> = bytes.into_iter().filter(|b| *b != b'\r').collect();
        fnv_feed(&mut h, &lf);
    }
    println!("cargo:rustc-env=LX_FRONTEND_HASH={h:016x}");
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_rs(&p, out);
        } else if p.extension().and_then(|n| n.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv_feed(h: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *h ^= *b as u64;
        *h = h.wrapping_mul(FNV_PRIME);
    }
}
