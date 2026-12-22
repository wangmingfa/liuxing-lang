//! `lx check` 的持久化结果缓存：重复命中、源文件/依赖文件失效、输出与无缓存一致。

use std::path::PathBuf;
use std::process::{Command, Output};

const OK: &str = "fn main() { println(1) }\n";
const WARN: &str = "struct Res { id: i32 }\n\
impl Res {\n\
    fn drop() { println(self.id) }\n\
}\n\
fn main() {\n\
    let r = Res { id: 1 }\n\
    let g = () => r.id\n\
    println(g())\n\
}\n";
const BAD: &str = "fn main() {\n    let x: i32 = \"a\"\n}\n";
const MAIN_USES_HELPER: &str = "use @helper::value;\nfn main() { println(value()) }\n";
const HELPER_OK: &str = "pub fn value(): i32 { 1 }\n";
const HELPER_BAD: &str = "pub fn value(): i32 { nope() }\n";

fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-checkcache-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, body) in files {
        let path = dir.join(file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, body).unwrap();
    }
    dir
}

fn check(cache: &PathBuf, extra: &[&str], files: &[&PathBuf]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_lx"));
    c.arg("check");
    c.args(extra);
    c.args(files);
    c.env("LX_CHECK_CACHE_DIR", cache);
    c.env("LX_CHECK_CACHE_STATS", "1");
    c.output().expect("启动 lx 失败")
}

fn stats(out: &Output) -> (usize, usize) {
    let s = String::from_utf8_lossy(&out.stderr);
    let line = s
        .lines()
        .find(|l| l.starts_with("check-cache:"))
        .unwrap_or_else(|| panic!("缺少缓存统计：{s}"));
    let mut it = line.split_whitespace();
    let hits = it.nth(1).unwrap().parse().unwrap();
    let misses = it.nth(1).unwrap().parse().unwrap();
    (hits, misses)
}

fn stderr_without_stats(out: &Output) -> Vec<u8> {
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|l| !l.starts_with("check-cache:"))
        .map(|l| format!("{l}\n"))
        .collect::<String>()
        .into_bytes()
}

#[test]
fn repeated_check_hits_cache_and_matches_no_cache_output() {
    let dir = fixture("roundtrip", &[("a.lx", OK), ("b.lx", WARN)]);
    let cache = dir.join("cache");
    let files = [dir.join("a.lx"), dir.join("b.lx")];
    let refs: Vec<&PathBuf> = files.iter().collect();

    let no_cache = check(&cache, &["--no-cache"], &refs);
    let first = check(&cache, &[], &refs);
    let second = check(&cache, &[], &refs);

    assert_eq!(no_cache.status.code(), first.status.code());
    assert_eq!(no_cache.stdout, first.stdout);
    assert_eq!(
        stderr_without_stats(&no_cache),
        stderr_without_stats(&first)
    );
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(stderr_without_stats(&first), stderr_without_stats(&second));
    assert_eq!(stats(&first), (0, 2), "首次应全 miss");
    assert_eq!(stats(&second), (2, 0), "重复应全 hit");
}

#[test]
fn source_change_invalidates_only_that_file() {
    let dir = fixture("source-edit", &[("a.lx", OK), ("b.lx", OK)]);
    let cache = dir.join("cache");
    let files = [dir.join("a.lx"), dir.join("b.lx")];
    let refs: Vec<&PathBuf> = files.iter().collect();

    assert_eq!(stats(&check(&cache, &[], &refs)), (0, 2));
    assert_eq!(stats(&check(&cache, &[], &refs)), (2, 0));

    std::fs::write(&files[1], BAD).unwrap();
    let edited = check(&cache, &[], &refs);
    assert_eq!(stats(&edited), (1, 1), "只有改过的文件该重查");
    assert!(String::from_utf8_lossy(&edited.stderr).contains("error[LX0211]"));
    assert_ne!(edited.status.code(), Some(0));
}

#[test]
fn dependency_change_invalidates_the_importer() {
    let dir = fixture(
        "dep-edit",
        &[("main.lx", MAIN_USES_HELPER), ("helper.lx", HELPER_OK)],
    );
    let cache = dir.join("cache");
    let main = dir.join("main.lx");
    let refs = [&main];

    assert_eq!(stats(&check(&cache, &[], &refs)), (0, 1));
    assert_eq!(stats(&check(&cache, &[], &refs)), (1, 0));

    // 只改被 @helper 引用的文件：入口自己没变，也必须重新检查。
    std::fs::write(dir.join("helper.lx"), HELPER_BAD).unwrap();
    let edited = check(&cache, &[], &refs);
    assert_eq!(stats(&edited), (0, 1), "依赖变了必须 miss");
    assert!(String::from_utf8_lossy(&edited.stderr).contains("helper.lx"));
    assert_ne!(edited.status.code(), Some(0));
}

#[test]
fn syntax_only_and_full_check_have_separate_cache_entries() {
    let dir = fixture("flags", &[("main.lx", OK)]);
    let cache = dir.join("cache");
    let main = dir.join("main.lx");
    let refs = [&main];

    assert_eq!(stats(&check(&cache, &[], &refs)), (0, 1));
    assert_eq!(stats(&check(&cache, &["--syntax-only"], &refs)), (0, 1));
    assert_eq!(stats(&check(&cache, &["--syntax-only"], &refs)), (1, 0));
    assert_eq!(stats(&check(&cache, &[], &refs)), (1, 0));
}

// ---- 文档（.md）代码块：一次 `check docs/*.md` 的每个块都要重跑一遍 core 前端，
// 没改动时不该重做；键要覆盖文档原文、生效的 lx.dsl.toml 与选项。----

const MD_OK: &str = "# 标题\n\n```lx\nlet a = 1 + 1\nprintln(a)   // 输出 2\n```\n";
const MD_BAD: &str = "# 标题\n\n```lx\nlet x: i32 = \"s\"\n```\n";

#[test]
fn markdown_blocks_hit_cache_and_match_no_cache_output() {
    let dir = fixture("md", &[("t.md", MD_OK)]);
    let cache = dir.join("cache");
    let md = dir.join("t.md");
    let refs = [&md];

    let no_cache = check(&cache, &["--no-cache"], &refs);
    let first = check(&cache, &[], &refs);
    let second = check(&cache, &[], &refs);

    assert_eq!(no_cache.status.code(), Some(0));
    assert_eq!(stats(&first), (0, 1));
    assert_eq!(stats(&second), (1, 0), "同一份文档重查必须命中");
    assert_eq!(no_cache.stdout, second.stdout);
    assert_eq!(
        stderr_without_stats(&no_cache),
        stderr_without_stats(&second)
    );
    // 回放的汇总行必须还是文档口径（Blocks），不能退化成普通文件口径。
    let stdout = String::from_utf8_lossy(&second.stdout);
    assert!(stdout.contains("Blocks  1 passed"), "stdout = {stdout}");
}

#[test]
fn markdown_failures_are_cached_with_same_exit_code() {
    let dir = fixture("md-bad", &[("t.md", MD_BAD)]);
    let cache = dir.join("cache");
    let md = dir.join("t.md");
    let refs = [&md];

    let first = check(&cache, &[], &refs);
    let second = check(&cache, &[], &refs);

    assert_eq!(first.status.code(), Some(1));
    assert_eq!(stats(&first), (0, 1));
    assert_eq!(stats(&second), (1, 0));
    assert_eq!(second.status.code(), Some(1), "命中缓存也要保持失败退出码");
    assert_eq!(
        stderr_without_stats(&first),
        stderr_without_stats(&second),
        "回放的诊断必须与首查一致"
    );
}

#[test]
fn markdown_cache_key_covers_dsl_config() {
    let dir = fixture(
        "md-dsl",
        &[
            ("t.md", "```lx\nlet e = ui { }\n```\n"),
            ("lx.dsl.toml", "[[dsl]]\nprefix = \"ui\"\n"),
        ],
    );
    let cache = dir.join("cache");
    let md = dir.join("t.md");
    let refs = [&md];

    let first = check(&cache, &[], &refs);
    assert_eq!(stats(&first), (0, 1));
    assert_eq!(check(&cache, &[], &refs).stdout, first.stdout);

    // 配置改坏：同一份文档必须因键变化重查，并报配置诊断（LX0366）。
    std::fs::write(dir.join("lx.dsl.toml"), "[[dsl]]\nprefix = \"\"\n").unwrap();
    let after = check(&cache, &[], &refs);
    assert_eq!(stats(&after), (0, 1), "配置变了必须 miss");
    assert_ne!(after.status.code(), Some(0));
}

#[test]
fn markdown_verify_output_is_cached_and_keeps_output_checks() {
    let dir = fixture(
        "md-verify",
        &[(
            "t.md",
            "```lx\nfn main() {\n    println(\"hi\")   // 输出 hi\n}\n```\n",
        )],
    );
    let cache = dir.join("cache");
    let md = dir.join("t.md");
    let refs = [&md];

    let first = check(&cache, &["--verify-output"], &refs);
    let second = check(&cache, &["--verify-output"], &refs);

    assert_eq!(
        first.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert_eq!(stats(&first), (0, 1));
    assert_eq!(stats(&second), (1, 0), "--verify-output 结果也要能命中");
    assert_eq!(first.stdout, second.stdout);
    // 不带 --verify-output 是另一把键：不能拿「只检查」的结果冒充「执行过」。
    assert_eq!(stats(&check(&cache, &[], &refs)), (0, 1));
}

fn check_with_fe(cache: &PathBuf, fe: &PathBuf, extra: &[&str], files: &[&PathBuf]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_lx"));
    c.arg("check");
    c.args(extra);
    c.args(files);
    c.env("LX_CHECK_CACHE_DIR", cache)
        .env("LX_CHECK_CACHE_STATS", "1")
        .env("LX_FRONTEND_CACHE_DIR", fe)
        .env("LX_FRONTEND_CACHE_STATS", "1");
    c.output().expect("启动 lx 失败")
}

fn parse_stats(out: &Output) -> Option<(usize, usize)> {
    let s = String::from_utf8_lossy(&out.stderr);
    let mut total: Option<(usize, usize)> = None;
    for line in s
        .lines()
        .filter(|l| l.starts_with("frontend-parse-cache: "))
    {
        let body = line.trim_start_matches("frontend-parse-cache: ");
        let (hits, misses) = body.split_once(", ")?;
        let h: usize = hits.strip_suffix(" hit")?.parse().ok()?;
        let m: usize = misses.strip_suffix(" miss")?.parse().ok()?;
        let acc = total.get_or_insert((0, 0));
        acc.0 += h;
        acc.1 += m;
    }
    total
}

fn parse_cache_files(fe: &PathBuf) -> Vec<String> {
    let dir = fe.join("parse");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".bin"))
        .collect();
    names.sort();
    names
}

#[test]
fn check_files_use_parse_cache_and_keep_verbose_token_count() {
    let dir = fixture("parse-cache", &[("a.lx", OK), ("b.lx", OK)]);
    let cache = dir.join("cache");
    let fe = dir.join("fe");
    let files = [dir.join("a.lx"), dir.join("b.lx")];
    let refs: Vec<&PathBuf> = files.iter().collect();

    let first = check_with_fe(&cache, &fe, &["--verbose"], &refs);
    assert_eq!(first.status.code(), Some(0));
    assert_eq!(stats(&first), (0, 2));
    let (ph1, pm1) = parse_stats(&first).expect("首次 check 应走 parse 缓存并输出统计");
    assert!(pm1 >= 2, "两个源文件各自解析应 miss：{ph1}/{pm1}");

    // 改 a 函数体：check 只重查 a，b 命中检查缓存；parse 只重析 a 片段，
    // core 等重复片段命中 parse 缓存。
    std::fs::write(&files[0], "fn main() { println(2) }\n").unwrap();
    let second = check_with_fe(&cache, &fe, &["--verbose"], &refs);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(stats(&second), (1, 1), "只有改过的 a.lx 重查");
    let (ph2, pm2) = parse_stats(&second).expect("改源后应走 parse 缓存并输出统计");
    assert_eq!(pm2, 1, "只应重析 a.lx：{ph2}/{pm2}");
    assert!(ph2 >= 1, "重复的 core 片段应命中 parse 缓存：{ph2}/{pm2}");

    // --verbose 的记号数走 parse 缓存计数后必须与全量 lex 完全一致。
    let fe2 = dir.join("fe2");
    let cached = check_with_fe(&cache, &fe2, &["--no-cache", "--verbose"], &refs);
    assert_eq!(cached.status.code(), Some(0));
    let mut off = Command::new(env!("CARGO_BIN_EXE_lx"));
    off.arg("check")
        .args(["--no-cache", "--verbose"])
        .args(&refs)
        .env("LX_CHECK_CACHE_DIR", &cache)
        .env("LX_NO_FRONTEND_CACHE", "1");
    let full = off.output().expect("启动 lx 失败");
    assert_eq!(full.status.code(), Some(0));
    assert_eq!(
        cached.stdout, full.stdout,
        "parse 缓存路径的 --verbose 输出应与全量一致"
    );
    let out_text = String::from_utf8_lossy(&cached.stdout);
    assert!(
        out_text.contains("个记号"),
        "verbose 应打印记号数：{out_text}"
    );
}

#[test]
fn markdown_blocks_use_parse_cache_and_reparse_only_edited_block() {
    let doc = "# 标题\n\n```lx\nlet a = 1 + 1\nprintln(a)   // 输出 2\n```\n\n```lx\nlet b = 3 + 3\nprintln(b)   // 输出 6\n```\n";
    let dir = fixture("md-parse-cache", &[("t.md", doc)]);
    let cache = dir.join("cache");
    let fe = dir.join("fe");
    let md = dir.join("t.md");
    let refs = [&md];

    let first = check_with_fe(&cache, &fe, &[], &refs);
    assert_eq!(first.status.code(), Some(0));
    assert_eq!(stats(&first), (0, 1));
    let (_ph1, pm1) = parse_stats(&first).expect("文档块应走 parse 缓存并输出统计");
    assert!(pm1 >= 2, "两个文档块都应解析：{pm1}");
    let before = parse_cache_files(&fe);
    assert!(
        before.len() >= 2,
        "两个文档块应各有 parse 缓存文件：{before:?}"
    );

    // 只改第一个代码块：文档检查键变化后两块重跑，但 parse 缓存只新增
    // 第一块的新条目，第二块直接命中。
    let edited_doc = doc.replace("let a = 1 + 1", "let a = 2 + 2");
    std::fs::write(&md, edited_doc).unwrap();
    let second = check_with_fe(&cache, &fe, &[], &refs);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(stats(&second), (0, 1), "文档内容变化应重查整份文档");
    let (ph2, pm2) = parse_stats(&second).expect("改块后应走 parse 缓存并输出统计");
    assert_eq!(pm2, 1, "只应重析改过的块：{ph2}/{pm2}");
    assert!(ph2 >= 1, "未改的块应命中 parse 缓存：{ph2}/{pm2}");
    let after = parse_cache_files(&fe);
    assert_eq!(
        after.len(),
        before.len() + 1,
        "只新增一个块缓存文件：before={before:?} after={after:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
