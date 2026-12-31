//! `lx du`：统计目录占用并按 LX / Rust 缓存分类，输出文件树与全局缓存摘要。

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::{cachepaths, paths};

const DU_USAGE: &str = "\
lx du [<目录>] [--depth N] [--no-tree] [--no-cache]

统计目录内源码、LX 缓存/产物、Rust 缓存/产物与其他文件占用，并列出文件树。
不给目录时统计当前目录。

  --depth N    文件树最多展开 N 层（0 只显示根目录）
  --no-tree    不输出文件树，只看汇总
  --no-cache   不输出 LX 与 Rust/Cargo 全局缓存摘要
";

const LX_CACHE_SPECS: [(&str, &str); 6] = [
    ("LX_CHECK_CACHE_DIR", "check/v1"),
    ("LX_CODEGEN_CACHE_DIR", "codegen/v1"),
    ("LX_BUILD_CACHE_DIR", "build/v1"),
    ("LX_FRONTEND_CACHE_DIR", "frontend/v1"),
    ("LX_RT_CACHE_DIR", "rt/v1"),
    ("LX_GIT_CACHE_DIR", "git"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bucket {
    Source,
    LxCache,
    RustCache,
    Other,
}

impl Bucket {
    fn label(self) -> &'static str {
        match self {
            Bucket::Source => "源码",
            Bucket::LxCache => "LX 缓存/产物",
            Bucket::RustCache => "Rust 缓存/产物",
            Bucket::Other => "其他",
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Default)]
struct Summary {
    totals: [u64; 4],
}

impl Summary {
    fn add(&mut self, bucket: Bucket, bytes: u64) {
        self.totals[bucket.index()] += bytes;
    }

    fn get(&self, bucket: Bucket) -> u64 {
        self.totals[bucket.index()]
    }

    fn total(&self) -> u64 {
        self.totals.iter().sum()
    }
}

struct Node {
    name: String,
    size: u64,
    is_dir: bool,
    bucket: Option<Bucket>,
    symlink_target: Option<String>,
    children: Vec<Node>,
}

struct ScanContext {
    lx_cache_keys: Vec<String>,
    rust_cache_keys: Vec<String>,
}

impl ScanContext {
    fn detect() -> Self {
        let lx_root = PathBuf::from(cachepaths::root());
        let mut lx_cache_keys = vec![abs_key(&lx_root)];
        for (env, sub) in LX_CACHE_SPECS {
            lx_cache_keys.push(abs_key(&cachepaths::dir(env, sub)));
        }
        let mut rust_cache_keys = Vec::new();
        if let Some(home) = cargo_home() {
            rust_cache_keys.push(abs_key(&home.join("registry")));
            rust_cache_keys.push(abs_key(&home.join("git")));
        }
        if let Some(target) = env_nonempty("CARGO_TARGET_DIR") {
            rust_cache_keys.push(abs_key(Path::new(&target)));
        }
        Self {
            lx_cache_keys,
            rust_cache_keys,
        }
    }

    fn classify_dir(&self, path: &Path, name: &str) -> Option<Bucket> {
        let key = abs_key(path);
        if self
            .lx_cache_keys
            .iter()
            .any(|parent| key_under(&key, parent))
        {
            return Some(Bucket::LxCache);
        }
        if self
            .rust_cache_keys
            .iter()
            .any(|parent| key_under(&key, parent))
        {
            return Some(Bucket::RustCache);
        }
        match name {
            "target" => Some(Bucket::RustCache),
            ".lx-cache" | "dist" => Some(Bucket::LxCache),
            _ => None,
        }
    }
}

struct CacheRow {
    label: String,
    size: u64,
}

struct CacheGroup {
    title: &'static str,
    location: String,
    rows: Vec<CacheRow>,
    total: u64,
}

pub fn run(args: &[String]) -> u8 {
    let mut target: Option<String> = None;
    let mut depth: Option<usize> = None;
    let mut show_tree = true;
    let mut show_cache = true;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => {
                print!("{DU_USAGE}");
                return 0;
            }
            "--no-tree" => show_tree = false,
            "--no-cache" => show_cache = false,
            "--depth" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("error: `--depth` 需要一个非负整数\n\n{DU_USAGE}");
                    return 2;
                };
                match v.parse::<usize>() {
                    Ok(n) => depth = Some(n),
                    Err(_) => {
                        eprintln!("error: `--depth` 需要非负整数，收到 `{v}`");
                        return 2;
                    }
                }
            }
            _ if arg.starts_with("--depth=") => {
                let v = &arg["--depth=".len()..];
                match v.parse::<usize>() {
                    Ok(n) => depth = Some(n),
                    Err(_) => {
                        eprintln!("error: `--depth` 需要非负整数，收到 `{v}`");
                        return 2;
                    }
                }
            }
            _ if arg.starts_with('-') && arg != "-" => {
                eprintln!("error: 未知选项 `{arg}`\n\n{DU_USAGE}");
                return 2;
            }
            _ => {
                if target.is_some() {
                    eprintln!("error: `lx du` 一次只能统计一个目录");
                    return 2;
                }
                target = Some(arg.to_string());
            }
        }
        i += 1;
    }

    let target_path = PathBuf::from(target.unwrap_or_else(|| ".".to_string()));
    let root_abs = abs_key(&target_path);
    let root_path = PathBuf::from(&root_abs);
    let meta = match fs::symlink_metadata(&root_path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: 无法访问 `{}`: {}", paths::display(&root_abs), e);
            return 1;
        }
    };
    if !meta.is_dir() {
        eprintln!("error: `{}` 不是目录", paths::display(&root_abs));
        return 1;
    }

    let ctx = ScanContext::detect();
    let root_name = path_name(&root_path);
    let root_forced = ctx.classify_dir(&root_path, &root_name);
    let mut summary = Summary::default();
    let tree = scan_dir(&root_path, &root_name, root_forced, &ctx, &mut summary);

    let cache_groups = if show_cache {
        Some(collect_cache_groups(&root_abs))
    } else {
        None
    };

    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let _ = writeln!(
        out,
        "目录 {}  总计 {}",
        paths::display(&root_abs),
        format_size(summary.total())
    );
    for bucket in [
        Bucket::Source,
        Bucket::LxCache,
        Bucket::RustCache,
        Bucket::Other,
    ] {
        let _ = writeln!(
            out,
            "  {}  {}",
            bucket.label(),
            format_size(summary.get(bucket))
        );
    }

    if let Some(groups) = cache_groups {
        let _ = writeln!(out);
        for group in groups {
            let _ = writeln!(
                out,
                "{} ({})  {}",
                group.title,
                group.location,
                format_size(group.total)
            );
            for row in group.rows {
                let _ = writeln!(out, "  {}  {}", row.label, format_size(row.size));
            }
        }
    }

    if show_tree {
        let _ = writeln!(out);
        let _ = writeln!(out, "文件树");
        let max_depth = depth.unwrap_or(usize::MAX);
        let root_label = if root_name.ends_with('/') {
            root_name.clone()
        } else {
            format!("{root_name}/")
        };
        let _ = write!(out, "{}  {}", root_label, format_size(tree.size));
        if let Some(b) = tree.bucket {
            let _ = write!(out, " [{}]", b.label());
        }
        let _ = writeln!(out);
        if max_depth > 0 {
            write_children(&mut out, &tree.children, "", 1, max_depth);
        }
    }
    let _ = out.flush();
    0
}

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn cargo_home() -> Option<PathBuf> {
    if let Some(dir) = env_nonempty("CARGO_HOME") {
        return Some(PathBuf::from(abs_key(Path::new(&dir))));
    }
    if let Some(home) = env_nonempty("HOME").or_else(|| env_nonempty("USERPROFILE")) {
        return Some(PathBuf::from(abs_key(
            Path::new(&home).join(".cargo").as_path(),
        )));
    }
    None
}

fn abs_key(path: &Path) -> String {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path.to_path_buf(),
        }
    };
    let mut key = paths::normalize(&absolute.to_string_lossy());
    if cfg!(windows) {
        key = key.to_lowercase();
    }
    key
}

fn key_under(child: &str, parent: &str) -> bool {
    if child == parent {
        return true;
    }
    if !child.starts_with(parent) {
        return false;
    }
    if parent.ends_with('/') {
        return true;
    }
    child.as_bytes().get(parent.len()) == Some(&b'/')
}

fn path_name(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => paths::display(&abs_key(path)),
    }
}

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn is_source_file(name: &str) -> bool {
    if matches!(
        name,
        "lx.toml" | "lx.lock" | "Cargo.toml" | "Cargo.lock" | "Makefile" | "CMakeLists.txt"
    ) {
        return true;
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some(
            "lx" | "rs"
                | "c"
                | "h"
                | "cc"
                | "cpp"
                | "cxx"
                | "hpp"
                | "hh"
                | "m"
                | "mm"
                | "py"
                | "sh"
                | "bash"
                | "zsh"
                | "js"
                | "jsx"
                | "ts"
                | "tsx"
                | "go"
                | "java"
                | "kt"
                | "swift"
                | "rb"
                | "lua"
                | "zig"
                | "cs"
                | "scala"
        )
    )
}

fn bucket_for_file(name: &str) -> Bucket {
    if is_source_file(name) {
        Bucket::Source
    } else {
        Bucket::Other
    }
}

fn scan_dir(
    dir: &Path,
    name: &str,
    forced: Option<Bucket>,
    ctx: &ScanContext,
    summary: &mut Summary,
) -> Node {
    let mut children = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!(
                "warning: 无法读取目录 {}: {}",
                paths::display(&abs_key(dir)),
                e
            );
            return Node {
                name: name.to_string(),
                size: 0,
                is_dir: true,
                bucket: forced,
                symlink_target: None,
                children,
            };
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                eprintln!(
                    "warning: 无法读取目录项 {}: {}",
                    paths::display(&abs_key(dir)),
                    e
                );
                continue;
            }
        };
        let child_name = entry.file_name().to_string_lossy().into_owned();
        let child_path = entry.path();
        let meta = match fs::symlink_metadata(&child_path) {
            Ok(m) => m,
            Err(e) => {
                eprintln!(
                    "warning: 无法读取 {}: {}",
                    paths::display(&abs_key(&child_path)),
                    e
                );
                continue;
            }
        };
        if meta.file_type().is_symlink() {
            let bucket = forced.unwrap_or(Bucket::Other);
            let size = meta.len();
            let target = fs::read_link(&child_path)
                .ok()
                .map(|p| paths::display(&p.to_string_lossy()));
            summary.add(bucket, size);
            children.push(Node {
                name: child_name,
                size,
                is_dir: false,
                bucket: Some(bucket),
                symlink_target: target,
                children: Vec::new(),
            });
        } else if meta.is_dir() {
            let child_forced = forced.or_else(|| ctx.classify_dir(&child_path, &child_name));
            children.push(scan_dir(
                &child_path,
                &child_name,
                child_forced,
                ctx,
                summary,
            ));
        } else {
            let bucket = forced.unwrap_or_else(|| bucket_for_file(&child_name));
            let size = meta.len();
            summary.add(bucket, size);
            children.push(Node {
                name: child_name,
                size,
                is_dir: false,
                bucket: Some(bucket),
                symlink_target: None,
                children: Vec::new(),
            });
        }
    }
    children.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
    let size = children.iter().map(|c| c.size).sum();
    let bucket = if let Some(forced) = forced {
        Some(forced)
    } else if children.is_empty() {
        None
    } else {
        let first = children[0].bucket;
        if first.is_some() && children.iter().all(|c| c.bucket == first) {
            first
        } else {
            None
        }
    };
    Node {
        name: name.to_string(),
        size,
        is_dir: true,
        bucket,
        symlink_target: None,
        children,
    }
}

fn write_children(
    out: &mut impl Write,
    children: &[Node],
    prefix: &str,
    depth: usize,
    max_depth: usize,
) {
    for (idx, child) in children.iter().enumerate() {
        let last = idx + 1 == children.len();
        let _ = write!(
            out,
            "{prefix}{}{}{}  {}",
            if last { "└─ " } else { "├─ " },
            child.name,
            if child.is_dir { "/" } else { "" },
            format_size(child.size)
        );
        if let Some(b) = child.bucket {
            let _ = write!(out, " [{}]", b.label());
        }
        if let Some(target) = &child.symlink_target {
            let _ = write!(out, " -> {target}");
        }
        let _ = writeln!(out);
        if child.is_dir && depth < max_depth {
            let next_prefix = format!("{prefix}{}", if last { "   " } else { "│  " });
            write_children(out, &child.children, &next_prefix, depth + 1, max_depth);
        }
    }
}

fn scan_size(path: &Path) -> u64 {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return 0,
    };
    if meta.is_dir() {
        let mut total = 0u64;
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                total = total.saturating_add(scan_size(&entry.path()));
            }
        }
        total
    } else {
        meta.len()
    }
}

fn collect_cache_groups(scan_root: &str) -> Vec<CacheGroup> {
    let lx_root = PathBuf::from(cachepaths::root());
    let lx_root_key = abs_key(&lx_root);
    let mut seen = HashSet::new();
    let mut lx_rows = Vec::new();
    let mut lx_total = 0u64;
    for (env, sub) in LX_CACHE_SPECS {
        let actual = cachepaths::dir(env, sub);
        let key = abs_key(&actual);
        if !seen.insert(key.clone()) {
            continue;
        }
        let size = scan_size(Path::new(&key));
        lx_total = lx_total.saturating_add(size);
        let default_key = abs_key(&PathBuf::from(&lx_root_key).join(sub));
        let label = if key == default_key {
            sub.to_string()
        } else {
            format!("{sub} -> {}", paths::display(&key))
        };
        lx_rows.push(CacheRow { label, size });
    }

    let mut rust_rows = Vec::new();
    let mut rust_total = 0u64;
    let mut rust_location = String::from("(未配置)");
    if let Some(home) = cargo_home() {
        rust_location = paths::display(&abs_key(&home));
        for name in ["registry", "git"] {
            let dir = home.join(name);
            let size = scan_size(&dir);
            rust_total = rust_total.saturating_add(size);
            rust_rows.push(CacheRow {
                label: name.to_string(),
                size,
            });
        }
    }
    if let Some(target) = env_nonempty("CARGO_TARGET_DIR") {
        let key = abs_key(Path::new(&target));
        if !key_under(&key, scan_root) {
            let size = scan_size(Path::new(&key));
            rust_total = rust_total.saturating_add(size);
            rust_rows.push(CacheRow {
                label: format!("target (CARGO_TARGET_DIR={})", paths::display(&key)),
                size,
            });
        }
    }

    vec![
        CacheGroup {
            title: "LX 缓存",
            location: paths::display(&lx_root_key),
            rows: lx_rows,
            total: lx_total,
        },
        CacheGroup {
            title: "Rust 缓存",
            location: rust_location,
            rows: rust_rows,
            total: rust_total,
        },
    ]
}
