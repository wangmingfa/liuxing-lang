//! 文档块检查的 core 分层子集：基础层必须闭包、快路径与全量 prelude 结论逐字节一致。
//!
//! 背景：`lx check <file.md>` 每个块都要把 core 拼在源码后面从头 lex/parse/sema，
//! 全量 6203 行里 73% 是文档基本不用的 json/net/http。快路径只拼 `CORE_BASE`
//! （1644 行），块用到别的模块时由 `docmd` 按「缺失名字是否 core 声明过」回退全量。
//!
//! 这里守两件事：
//! 1. 基础层闭包——基础层文件里 `core::x::` 引用的 x 必须在基础层里。少一个模块
//!    不会红，只会让块被当成「依赖上文」静默跳过，所以必须用测试钉住；
//! 2. 快路径 == 全量——同一份文档在 `LX_DOC_FULL_PRELUDE=1` 下与默认行为输出逐字节一致。

use std::path::PathBuf;
use std::process::{Command, Output};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("crates/lx 之上应有仓库根")
        .to_path_buf()
}

fn read(rel: &str) -> String {
    let p = repo_root().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("读不到 {}: {e}", p.display()))
}

/// 从 `module.rs` 里抠出一个 `&[&str]` 常量表。
fn str_table(src: &str, name: &str) -> Vec<String> {
    let head = format!("pub const {name}: &[&str] = &[");
    let start = src
        .find(&head)
        .unwrap_or_else(|| panic!("module.rs 里没有 {name}"))
        + head.len();
    let tail = &src[start..];
    let end = tail.find("];").expect("常量表缺 `];`");
    tail[..end]
        .split(',')
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty() && !s.starts_with("//"))
        .collect()
}

#[test]
fn base_layer_is_closed() {
    let module = read("crates/lx/src/module.rs");
    let base = str_table(&module, "CORE_BASE");
    let json = str_table(&module, "CORE_JSON");
    let net = str_table(&module, "CORE_NET");
    let hot = str_table(&module, "CORE_HOT");
    let regex = str_table(&module, "CORE_REGEX");
    let sync = str_table(&module, "CORE_SYNC");

    // 1. 分层表要覆盖 core/ 里所有模块，新增模块必须挂到某一层
    let mut on_disk: Vec<String> = std::fs::read_dir(repo_root().join("core"))
        .expect("读不到 core/")
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.strip_suffix(".lx").map(|s| s.to_string())
        })
        .collect();
    on_disk.sort();
    let mut tiered: Vec<String> = base
        .iter()
        .chain(&json)
        .chain(&net)
        .chain(&hot)
        .chain(&regex)
        .chain(&sync)
        .cloned()
        .collect();
    tiered.sort();
    tiered.dedup();
    assert_eq!(
        on_disk, tiered,
        "core/ 下的模块与 module.rs 的分层表不一致：新增模块记得挂到 CORE_BASE/CORE_JSON/CORE_NET/CORE_HOT/CORE_REGEX/CORE_SYNC"
    );

    // 2. 基础层文件之间的 `core::x::` 引用必须落在基础层内（否则基础层自己就缺名字）
    let mut offenders: Vec<String> = Vec::new();
    for m in &base {
        let src = read(&format!("core/{m}.lx"));
        for (i, line) in src.lines().enumerate() {
            let mut rest = line;
            while let Some(pos) = rest.find("core::") {
                let after = &rest[pos + "core::".len()..];
                let ident: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                let followed_by_path = after[ident.len()..].starts_with("::");
                if followed_by_path && !ident.is_empty() && !base.iter().any(|b| b == &ident) {
                    offenders.push(format!("core/{m}.lx:{} 引用了 core::{ident}::", i + 1));
                }
                rest = after;
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "基础层不闭包，块会被静默判成「依赖上文」：\n{}",
        offenders.join("\n")
    );
}

const DOC: &str = "\
# 快路径探针

基础层够用的块：

```lx
fn main() {
    let s = \"abc\"
    println(s.len())
}
```

要用 json（基础层外）的块：

```lx
fn main() {
    let v = core::json::Json::Null
    println(core::json::stringify(&v))
}
```

依赖上文块的例子：

```lx
fn helper(): i32 { 7 }
```

```lx
fn main() {
    println(helper())
}
```

期望报错的块：

```lx should-fail
fn main() {
    let x: i32 = \"a\"
}
```
";

fn fixture(name: &str) -> PathBuf {
    fixture_named(name, DOC)
}

fn fixture_named(name: &str, doc: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-docsubset-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("probe.md"), doc).unwrap();
    dir
}

fn check(dir: &PathBuf, full_prelude: bool) -> Output {
    check_mode(dir, full_prelude, false)
}

fn check_mode(dir: &PathBuf, full_prelude: bool, reuse: bool) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_lx"));
    c.current_dir(dir)
        .args(["check", "--no-cache", "--verbose", "probe.md"])
        .env_remove("LX_DOC_FULL_PRELUDE")
        .env_remove("LX_DOC_PRELUDE_REUSE")
        .env("LX_CHECK_CACHE_DIR", dir.join(".cache"));
    if full_prelude {
        c.env("LX_DOC_FULL_PRELUDE", "1");
    }
    if reuse {
        c.env("LX_DOC_PRELUDE_REUSE", "1");
    }
    c.output().expect("启动 lx 失败")
}

#[test]
fn fast_path_matches_full_prelude_byte_for_byte() {
    let dir = fixture("parity");
    let fast = check(&dir, false);
    let full = check(&dir, true);
    assert_eq!(
        fast.status.code(),
        full.status.code(),
        "退出码不一致：fast={:?} full={:?}",
        fast.status,
        full.status
    );
    let (fs, ls) = (
        String::from_utf8_lossy(&fast.stdout).to_string(),
        String::from_utf8_lossy(&full.stdout).to_string(),
    );
    assert_eq!(fs, ls, "快路径与全量 prelude 的诊断不一致");
    assert_eq!(
        String::from_utf8_lossy(&fast.stderr),
        String::from_utf8_lossy(&full.stderr),
        "快路径与全量 prelude 的 stderr 不一致"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// prelude 复用路径（基线只 sema 一次，块 clone 后 `check_after`）必须与拼接全量
/// prelude 的结论逐字节一致，覆盖基础块、`json` 块、跨块「依赖上文」、`should-fail`。
#[test]
fn reuse_path_matches_full_prelude_byte_for_byte() {
    let dir = fixture("reuse-parity");
    let reuse = check_mode(&dir, false, true);
    let full = check(&dir, true);
    assert_eq!(reuse.status.code(), full.status.code());
    assert_eq!(
        String::from_utf8_lossy(&reuse.stdout),
        String::from_utf8_lossy(&full.stdout),
        "复用路径与全量 prelude 的诊断不一致"
    );
    assert_eq!(
        String::from_utf8_lossy(&reuse.stderr),
        String::from_utf8_lossy(&full.stderr),
        "复用路径与全量 prelude 的 stderr 不一致"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 复用路径的两条边界：块内重定义软内建 `enum Timeout`（用户定义优先，不能撞
/// LX0231）；块自带 `mod core { … }` 时必须回退旧拼接路径。两者都要与全量一致。
#[test]
fn reuse_handles_soft_builtin_and_mod_core_block() {
    const EDGE: &str = "\
# 复用边界

```lx
fn main() {
    let s = \"abc\"
    println(s.len())
}
```

```lx
enum Timeout {
    Done,
}

fn main() {
    let a: Timeout = Timeout::Done
    match a {
        Timeout::Done => println(1),
    }
}
```

```lx
mod core { pub fn twice(x: i32): i32 { x + x } }

fn main() {
    println(core::twice(4))
}
```

```lx should-fail
fn main() {
    let x: i32 = \"a\"
}
```
";
    let dir = fixture_named("reuse-edge", EDGE);
    let reuse = check_mode(&dir, false, true);
    let full = check(&dir, true);
    assert_eq!(reuse.status.code(), full.status.code());
    assert_eq!(
        String::from_utf8_lossy(&reuse.stdout),
        String::from_utf8_lossy(&full.stdout),
        "复用路径的边界块结论与全量不一致"
    );
    let s = String::from_utf8_lossy(&reuse.stdout).to_string();
    assert!(
        reuse.status.success(),
        "复用路径把边界块判错了：\n{s}\n{}",
        String::from_utf8_lossy(&reuse.stderr)
    );
    assert!(
        s.contains("4 通过"),
        "四个块都该真被检查（含 should-fail）：\n{s}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 反例守门：块用到基础层外的模块时，必须回退全量查出「通过」，而不是静默跳过。
#[test]
fn json_block_is_checked_not_silently_skipped() {
    let dir = fixture("json");
    let out = check(&dir, false);
    let s = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        out.status.success(),
        "快路径把 json 块判错了：\n{s}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        s.contains("4 通过"),
        "应有 4 个块真被检查（含 json 块），实际：\n{s}"
    );
    assert!(
        !s.contains("依赖上文定义的名字（LX0207）"),
        "json 块被当成跨块依赖跳过了：\n{s}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
