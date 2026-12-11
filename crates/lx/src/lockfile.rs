//! `lx.lock`：依赖解析结果（C16）。
//!
//! 没有包仓库，依赖的「身份」就是它的目录，所以锁文件不做版本选择，只做两件事：
//!
//! 1. 把这次构建用到的每个依赖的 **目录 / 名字 / 版本 / 版本要求** 记下来，便于 review
//!    和复现「当时锁的是哪一版」；
//! 2. `--locked` 时校验磁盘上的锁文件与实际依赖一致，不一致就报 `LX0293` —— CI 里
//!    防止有人悄悄改了依赖目录里的版本。
//!
//! 文件格式是精简 TOML，只有一个 `[[package]]` 数组：

use std::collections::{BTreeMap, BTreeSet};

use crate::manifest::{ManifestError, PackageGraph};

/// 渲染锁文件内容（路径按锁文件所在目录算相对路径）。
pub fn render(g: &PackageGraph, root_dir: &str) -> String {
    // (相对路径, 名字, 版本) → 版本要求集合
    let mut entries: BTreeMap<(String, String, String), BTreeSet<String>> = BTreeMap::new();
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
        let key = (rel_path(root_dir, &p.dir), name, version);
        let slot = entries.entry(key).or_default();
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
