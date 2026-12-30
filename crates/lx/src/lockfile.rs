//! `lx.lock`：依赖解析结果（C16）。
//!
//! 依赖分两类记录：
//!
//! 1. 本地路径依赖：记下 **目录 / 名字 / 版本 / 版本要求**，便于 review 和复现；
//! 2. git 依赖：记下 **URL / ref / 解析到的 commit / 名字 / 版本 / 版本要求**，
//!    不记缓存绝对路径，锁文件可跨机器复现。
//!
//! `--locked` 时校验磁盘上的锁文件与实际依赖一致，不一致就报 `LX0293` —— CI 里
//! 防止有人悄悄改了依赖目录里的版本或 git 依赖的提交。
//!
//! 文件格式是精简 TOML，只有一个 `[[package]]` 数组：

use std::collections::{BTreeMap, BTreeSet};

use crate::manifest::{GitSpec, ManifestError, PackageGraph};

/// 锁文件里的一条 `[[package]]`。只填 `read` 关心的字段；写文件仍由 [`render`] 负责。
#[derive(Debug, Clone, Default)]
pub struct LockEntry {
    pub name: String,
    pub version: String,
    pub path: Option<String>,
    pub git: Option<String>,
    pub rev: Option<String>,
    pub branch: Option<String>,
    pub tag: Option<String>,
    pub commit: Option<String>,
    pub lxpkg: Option<String>,
    pub hash: Option<String>,
    pub reqs: Vec<String>,
}

/// 读锁文件里的 `[[package]]` 条目；文件不存在或读不了返回空表（`--locked` 由
/// 文本比对兜底报 `LX0293`）。
pub fn read(path: &str) -> Vec<LockEntry> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut cur: Option<LockEntry> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[package]]" {
            if let Some(e) = cur.take() {
                out.push(e);
            }
            cur = Some(LockEntry::default());
            continue;
        }
        let Some(e) = cur.as_mut() else {
            continue;
        };
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match key {
            "name" => e.name = unquote(val),
            "version" => e.version = unquote(val),
            "path" => e.path = Some(unquote(val)),
            "git" => e.git = Some(unquote(val)),
            "rev" => e.rev = Some(unquote(val)),
            "branch" => e.branch = Some(unquote(val)),
            "tag" => e.tag = Some(unquote(val)),
            "commit" => e.commit = Some(unquote(val)),
            "lxpkg" => e.lxpkg = Some(unquote(val)),
            "hash" => e.hash = Some(unquote(val)),
            "reqs" => e.reqs = parse_string_array(val),
            _ => {}
        }
    }
    if let Some(e) = cur.take() {
        out.push(e);
    }
    out
}

/// 在锁条目里找匹配 `(git, rev/branch/tag)` 的锁定 commit。
pub fn find_git_commit(entries: &[LockEntry], spec: &GitSpec) -> Option<String> {
    entries
        .iter()
        .find(|e| {
            e.git.as_deref() == Some(spec.url.as_str())
                && e.rev == spec.rev
                && e.branch == spec.branch
                && e.tag == spec.tag
        })
        .and_then(|e| e.commit.clone())
        .filter(|c| !c.is_empty())
}

type GitKey = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
    String,
    String,
);

type LxPkgKey = (String, String, String, String);

/// 渲染锁文件内容（路径按锁文件所在目录算相对路径）。
pub fn render(g: &PackageGraph, root_dir: &str) -> String {
    // (相对路径, 名字, 版本) → 版本要求集合
    let mut entries: BTreeMap<(String, String, String), BTreeSet<String>> = BTreeMap::new();
    // (git URL, rev, branch, tag, 名字, 版本, commit) → 版本要求集合
    let mut git_entries: BTreeMap<GitKey, BTreeSet<String>> = BTreeMap::new();
    // (相对 .lxpkg 路径, 名字, 版本, 内容哈希) → 版本要求集合
    let mut lxpkg_entries: BTreeMap<LxPkgKey, BTreeSet<String>> = BTreeMap::new();
    for p in g.pkgs.iter().skip(1) {
        let name = if p.name.is_empty() {
            p.prefix.last().cloned().unwrap_or_default()
        } else {
            p.name.clone()
        };
        let version = p
            .version
            .map(|v| v.to_string())
            .unwrap_or_else(|| "0.0.0".to_string());
        let slot = if let Some(pb) = &p.prebuilt {
            lxpkg_entries
                .entry((
                    rel_path(root_dir, &pb.archive),
                    name,
                    version,
                    pb.hash.clone(),
                ))
                .or_default()
        } else if let Some(gi) = &p.git {
            git_entries
                .entry((
                    gi.url.clone(),
                    gi.rev.clone(),
                    gi.branch.clone(),
                    gi.tag.clone(),
                    name,
                    version,
                    gi.commit.clone(),
                ))
                .or_default()
        } else {
            entries
                .entry((rel_path(root_dir, &p.dir), name, version))
                .or_default()
        };
        if let Some(r) = &p.req {
            slot.insert(r.clone());
        }
    }

    let mut out = String::new();
    out.push_str("# 由 lx 自动生成：依赖解析结果。改依赖后重新构建即可更新，不必手改。\n");
    out.push_str("version = 1\n");
    for ((path, name, version), reqs) in entries {
        out.push_str("\n[[package]]\n");
        out.push_str(&format!("name = \"{name}\"\n"));
        out.push_str(&format!("version = \"{version}\"\n"));
        out.push_str(&format!("path = \"{path}\"\n"));
        if !reqs.is_empty() {
            let list: Vec<String> = reqs.iter().map(|r| format!("\"{r}\"")).collect();
            out.push_str(&format!("reqs = [{}]\n", list.join(", ")));
        }
    }
    for ((archive, name, version, hash), reqs) in lxpkg_entries {
        out.push_str("\n[[package]]\n");
        out.push_str(&format!("name = \"{name}\"\n"));
        out.push_str(&format!("version = \"{version}\"\n"));
        out.push_str(&format!("lxpkg = \"{archive}\"\n"));
        out.push_str(&format!("hash = \"{hash}\"\n"));
        if !reqs.is_empty() {
            let list: Vec<String> = reqs.iter().map(|r| format!("\"{r}\"")).collect();
            out.push_str(&format!("reqs = [{}]\n", list.join(", ")));
        }
    }
    for ((url, rev, branch, tag, name, version, commit), reqs) in git_entries {
        out.push_str("\n[[package]]\n");
        out.push_str(&format!("name = \"{name}\"\n"));
        out.push_str(&format!("version = \"{version}\"\n"));
        out.push_str(&format!("git = \"{url}\"\n"));
        if let Some(r) = rev {
            out.push_str(&format!("rev = \"{r}\"\n"));
        }
        if let Some(b) = branch {
            out.push_str(&format!("branch = \"{b}\"\n"));
        }
        if let Some(t) = tag {
            out.push_str(&format!("tag = \"{t}\"\n"));
        }
        out.push_str(&format!("commit = \"{commit}\"\n"));
        if !reqs.is_empty() {
            let list: Vec<String> = reqs.iter().map(|r| format!("\"{r}\"")).collect();
            out.push_str(&format!("reqs = [{}]\n", list.join(", ")));
        }
    }
    out
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

/// 解析 `["^0.3", ">=1.0, <2.0"]`：引号内的逗号不分隔。
fn parse_string_array(text: &str) -> Vec<String> {
    let t = text.trim();
    let Some(inner) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut in_str = false;
    for ch in inner.chars() {
        match ch {
            '"' => {
                in_str = !in_str;
                buf.push(ch);
            }
            ',' if !in_str => {
                let s = unquote(&buf);
                if !s.is_empty() {
                    out.push(s);
                }
                buf.clear();
            }
            _ => buf.push(ch),
        }
    }
    let s = unquote(&buf);
    if !s.is_empty() {
        out.push(s);
    }
    out
}

/// 写锁文件；`locked` 为真时只校验不写，不一致报 `LX0293`。
/// 没有依赖的包不生成锁文件（也不会删已有的）。
pub fn sync(
    entry_path: &str,
    g: &PackageGraph,
    locked: bool,
    verbose: bool,
) -> Result<(), ManifestError> {
    if g.pkgs.len() <= 1 {
        return Ok(());
    }
    let root = parent_dir(entry_path);
    let path = format!("{root}/lx.lock");
    let text = render(g, &root);
    let existing = std::fs::read_to_string(&path).ok();
    if existing.as_deref() == Some(text.as_str()) {
        return Ok(());
    }
    if locked {
        return Err(ManifestError::new(
            "LX0293",
            &path,
            "lx.lock 与当前依赖不一致（`--locked` 下不会自动更新）；去掉 `--locked` 重新构建一次即可",
        ));
    }
    std::fs::write(&path, &text)
        .map_err(|e| ManifestError::new("LX0293", &path, format!("无法写入 lx.lock：{e}")))?;
    if verbose {
        println!("{entry_path}: 已更新依赖锁文件 {path}");
    }
    Ok(())
}

/// 目录 → 目录的相对路径（`/p/app` → `/p/json` 得 `../json`）；
/// 绝对 / 相对路径都按分量比较，`to` 是绝对而 `from` 不是就原样返回。
fn rel_path(from: &str, to: &str) -> String {
    let from = crate::paths::normalize(from);
    let to = crate::paths::normalize(to);
    if crate::paths::is_abs(&to) && !crate::paths::is_abs(&from) {
        return to;
    }
    let a = comps(&from);
    let b = comps(&to);
    let mut i = 0;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1;
    }
    let mut parts: Vec<String> = vec!["..".to_string(); a.len() - i];
    parts.extend(b[i..].iter().cloned());
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

/// 路径分量（跳过空段与 `.`，`..` 回退一级）。
fn comps(p: &str) -> Vec<String> {
    let n = crate::paths::normalize(p);
    let mut v: Vec<String> = Vec::new();
    for seg in n.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                v.pop();
            }
            s => v.push(s.to_string()),
        }
    }
    v
}

fn parent_dir(path: &str) -> String {
    crate::paths::parent(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::graph_of;

    fn graph() -> PackageGraph {
        let mut g = graph_of("/p/app", &[("json", "/p/json"), ("json::text", "/p/text")]);
        g.pkgs[1].name = "json".into();
        g.pkgs[1].version = Some(crate::semver::Version::parse("0.3.1").unwrap());
        g.pkgs[1].req = Some("^0.3".into());
        g.pkgs[2].name = "text".into();
        g.pkgs[2].version = Some(crate::semver::Version::parse("1.2.0").unwrap());
        g.pkgs[2].req = Some("~1.2".into());
        g
    }

    #[test]
    fn renders_stable_sorted_entries() {
        let text = render(&graph(), "/p/app");
        assert!(text.starts_with("# 由 lx 自动生成"), "{text}");
        assert!(text.contains("version = 1"), "{text}");
        assert!(
            text.contains(
                "name = \"json\"\nversion = \"0.3.1\"\npath = \"../json\"\nreqs = [\"^0.3\"]"
            ),
            "{text}"
        );
        assert!(
            text.contains("name = \"text\"\nversion = \"1.2.0\"\npath = \"../text\""),
            "{text}"
        );
        // 稳定：同图渲染两次完全一致
        assert_eq!(text, render(&graph(), "/p/app"));
    }

    #[test]
    fn renders_and_reads_git_entries_without_cache_path() {
        use crate::manifest::GitResolved;
        let mut g = graph();
        g.pkgs[1].git = Some(GitResolved {
            url: "https://example.com/json.git".into(),
            rev: None,
            branch: Some("main".into()),
            tag: None,
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
        });
        let text = render(&g, "/p/app");
        assert!(
            text.contains(
                "name = \"json\"\nversion = \"0.3.1\"\ngit = \"https://example.com/json.git\"\nbranch = \"main\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\"\nreqs = [\"^0.3\"]"
            ),
            "{text}"
        );
        assert!(
            !text.contains("path = \"../json\""),
            "git 条目不写缓存路径：{text}"
        );
        // 路径条目仍在、输出稳定
        assert!(text.contains("path = \"../text\""), "{text}");
        assert_eq!(text, render(&g, "/p/app"));

        let path = std::env::temp_dir().join(format!("lx-lock-read-{}", std::process::id()));
        std::fs::write(&path, &text).unwrap();
        let entries = read(&path.to_string_lossy());
        assert_eq!(entries.len(), 2);
        let spec = GitSpec {
            url: "https://example.com/json.git".into(),
            rev: None,
            branch: Some("main".into()),
            tag: None,
        };
        assert_eq!(
            find_git_commit(&entries, &spec).as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        // ref 不一致不命中
        let other = GitSpec {
            tag: Some("v1".into()),
            ..spec
        };
        assert!(find_git_commit(&entries, &other).is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rel_path_between_directories() {
        assert_eq!(rel_path("/p/app", "/p/json"), "../json");
        assert_eq!(rel_path("/p/app", "/p/app/src"), "src");
        assert_eq!(rel_path("/p/app", "/x/y"), "../../x/y");
        assert_eq!(rel_path("/p/app", "/p/app"), ".");
        assert_eq!(
            rel_path("examples/deps/app", "examples/deps/json"),
            "../json"
        );
    }

    fn comps(p: &str) -> Vec<&str> {
        let mut v: Vec<&str> = Vec::new();
        for seg in p.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    v.pop();
                }
                s => v.push(s),
            }
        }
        v
    }

    #[test]
    fn sync_writes_then_locked_rejects_drift() {
        use crate::manifest::graph_of;
        let root = std::env::temp_dir().join(format!("lx-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("app")).unwrap();
        let root = root.to_string_lossy().to_string();
        let entry = format!("{root}/app/main.lx");
        let mut g = graph_of(&format!("{root}/app"), &[("json", &format!("{root}/json"))]);
        g.pkgs[1].name = "json".into();
        g.pkgs[1].version = Some(crate::semver::Version::parse("0.3.1").unwrap());
        g.pkgs[1].req = Some("^0.3".into());

        sync(&entry, &g, false, false).unwrap();
        let path = format!("{root}/app/lx.lock");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("path = \"../json\""), "{text}");
        // 一致时 --locked 通过，且不重写
        sync(&entry, &g, true, false).unwrap();

        // 依赖升版 → 锁文件过期
        g.pkgs[1].version = Some(crate::semver::Version::parse("0.4.0").unwrap());
        let e = sync(&entry, &g, true, false).unwrap_err();
        assert_eq!(e.code, "LX0293");
        // 不加 --locked 就更新
        sync(&entry, &g, false, false).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("0.4.0"));
    }
}
