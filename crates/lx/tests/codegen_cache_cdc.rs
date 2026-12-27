//! 增量编译第二十二批回归：非 split 的 codegen 缓存改用「CDC 分块索引 + 共享块池」。
//!
//! - 首次构建写入 `LXCGEZ03` 索引与 `chunks/` 分块池，命中能原样拼回 C；
//! - 换一个程序只新增极少量程序相关块（运行库/core 块跨键共享）；
//! - 分块缺失时按 miss 回退重算，不返回残缺 C；
//! - 首次写入新格式时清掉旧版占空间大的整份 `.bin`。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-cdc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    dir
}

fn build_cmd(src: &Path, out_c: &Path, cache_root: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_lx"));
    c.arg("build").arg(src).arg("--c").arg(out_c);
    c.env("LX_CACHE_ROOT", cache_root)
        .env("LX_NO_BUILD_CACHE", "1")
        .env("LX_CODEGEN_CACHE_STATS", "1")
        .env_remove("LX_CODEGEN_CACHE_DIR")
        .env_remove("LX_BUILD_CACHE_DIR")
        .env_remove("LX_RT_CACHE_DIR")
        .env_remove("LX_FRONTEND_CACHE_DIR")
        .env_remove("LX_CHECK_CACHE_DIR");
    c
}

fn run_ok(cmd: &mut Command, what: &str) -> Output {
    let out = cmd.output().expect("启动 lx 失败");
    assert!(
        out.status.success(),
        "{what} 失败：\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn codegen_stats(stderr: &[u8]) -> (usize, usize) {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .find(|l| l.starts_with("codegen-cache: "))
        .unwrap_or_else(|| panic!("stderr 里没有 codegen-cache 统计行：\n{text}"));
    let body = line.trim_start_matches("codegen-cache: ");
    let (hits, misses) = body
        .split_once(", ")
        .unwrap_or_else(|| panic!("统计行格式不对：{line}"));
    let hits = hits
        .strip_suffix(" hit")
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("hit 数解析失败：{line}"));
    let misses = misses
        .strip_suffix(" miss")
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("miss 数解析失败：{line}"));
    (hits, misses)
}

fn chunk_files(codegen_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(shards) = std::fs::read_dir(codegen_dir.join("chunks")) else {
        return out;
    };
    for shard in shards.flatten() {
        if let Ok(files) = std::fs::read_dir(shard.path()) {
            for f in files.flatten() {
                if f.path().extension().and_then(|e| e.to_str()) == Some("c") {
                    out.push(f.path());
                }
            }
        }
    }
    out.sort();
    out
}

fn total_bytes(paths: &[PathBuf]) -> u64 {
    paths
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum()
}

#[test]
fn codegen_cdc_reuses_chunks_and_falls_back_on_missing_chunk() {
    let root = temp_root("reuse");
    let cache_root = root.join("cache");
    let src_a = root.join("a.lx");
    let src_b = root.join("b.lx");
    let src_c = root.join("c.lx");
    std::fs::write(&src_a, "fn main() {\n    println(\"cdc-a\")\n}\n").unwrap();
    std::fs::write(&src_b, "fn main() {\n    println(\"cdc-b\")\n}\n").unwrap();
    std::fs::write(&src_c, "fn main() {\n    println(1 + 2)\n}\n").unwrap();
    let out_a = root.join("a.c");
    let out_b = root.join("b.c");

    // 首次构建 A：miss，写入新魔数索引与分块池
    let o1 = run_ok(&mut build_cmd(&src_a, &out_a, &cache_root), "首次构建 A");
    assert_eq!(codegen_stats(&o1.stderr), (0, 1));
    let c_a = std::fs::read_to_string(&out_a).unwrap();
    let cg = cache_root.join("codegen/v1");
    let bins: Vec<_> = std::fs::read_dir(&cg)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("bin"))
        .collect();
    assert_eq!(bins.len(), 1, "首次构建应只有一条 .bin");
    let raw = std::fs::read(bins[0].path()).unwrap();
    assert_eq!(&raw[..8], b"LXCGEZ03", "应写新格式魔数");
    let chunks_a = chunk_files(&cg);
    assert!(chunks_a.len() > 10, "应切出多块，实际 {}", chunks_a.len());
    let bytes_a = total_bytes(&chunks_a);

    // 换程序 B：仍 miss，但只新增程序相关块，运行库/core 块全部复用
    let o2 = run_ok(&mut build_cmd(&src_b, &out_b, &cache_root), "首次构建 B");
    assert_eq!(codegen_stats(&o2.stderr), (0, 1));
    let c_b = std::fs::read_to_string(&out_b).unwrap();
    assert_ne!(c_a, c_b);
    let chunks_b = chunk_files(&cg);
    let added = chunks_b.len() - chunks_a.len();
    assert!(
        added <= 16,
        "换程序不应重存运行库块：A {} 块 -> B {} 块（新增 {added}）",
        chunks_a.len(),
        chunks_b.len()
    );
    let bytes_b = total_bytes(&chunks_b);
    assert!(
        bytes_b - bytes_a < bytes_a,
        "新增块体积应远小于公共池：{bytes_a} -> {bytes_b}"
    );

    // 热构建 A：命中缓存并原样拼回 C（换输出路径不影响键）
    let out_a2 = root.join("a2.c");
    let o3 = run_ok(&mut build_cmd(&src_a, &out_a2, &cache_root), "热构建 A");
    assert_eq!(codegen_stats(&o3.stderr), (1, 0));
    assert_eq!(std::fs::read_to_string(&out_a2).unwrap(), c_a);

    // 删掉分块池：索引还在但块缺失，应按 miss 重算且输出一致
    std::fs::remove_dir_all(cg.join("chunks")).unwrap();
    let out_a3 = root.join("a3.c");
    let o4 = run_ok(&mut build_cmd(&src_a, &out_a3, &cache_root), "缺块回退 A");
    assert_eq!(codegen_stats(&o4.stderr), (0, 1));
    assert_eq!(std::fs::read_to_string(&out_a3).unwrap(), c_a);
    assert!(!chunk_files(&cg).is_empty(), "回退后应重新写入块池");

    // 首次写入新格式清旧版整份 .bin：放一个假旧格式文件，构建新程序后应被清掉
    let fake_legacy = cg.join("0000000000000000.bin");
    let mut legacy = b"LXCGEN01".to_vec();
    legacy.extend_from_slice(b"0000000000000000");
    legacy.extend_from_slice(b"old");
    std::fs::write(&fake_legacy, &legacy).unwrap();
    let out_c = root.join("c.c");
    let _o5 = run_ok(&mut build_cmd(&src_c, &out_c, &cache_root), "构建 C");
    assert!(!fake_legacy.exists(), "旧版整份 .bin 应在写新格式时被清理");

    let _ = std::fs::remove_dir_all(&root);
}
