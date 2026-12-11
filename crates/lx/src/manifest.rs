//! `lx.toml`：包清单（包名 + 依赖别名 → 依赖目录）。
//!
//! 只认三类内容，其余节/键忽略（不报错，留给将来的字段）：
//!
//! ```toml
//! [package]
//! name = "app"
//!
//! [deps]
//! json = "../json"          # 相对 lx.toml 所在目录
//! util = "/opt/lx/util"     # 也可以写绝对路径
//! ```
//!
//! 依赖的根模块文件固定是 `<依赖目录>/lib.lx`（对应 `@`，也就是 `json::…` 的最外层），
//! 其余 `<依赖目录>/a/b.lx` 就是模块 `json::a::b`。
//!
//! 依赖是**多层**的（C15）：每个包都按自己目录下的 `lx.toml` 解析自己的 `[deps]`，
//! 所以 `app → json → text` 时 `text` 的模块键是 `json::text::…`。与 Cargo 一致，
//! 传递依赖会被构建，但**只有直接声明它的包能引用**：`app` 里写 `text::…` 会报
//! `LX0290`（要直引就在自己的 `lx.toml` 里声明）。依赖成环报 `LX0291`。

use std::collections::BTreeMap;

/// 包清单。`deps` 里的值是**已解析成绝对/相对路径的目录**（相对路径按 `lx.toml` 所在目录算过）。
#[derive(Debug, Clone, Default)]
pub struct Manifest {
    pub name: String,
    /// 依赖别名 -> 依赖目录（已按清单目录拼接）
    pub deps: BTreeMap<String, String>,
}

impl Manifest {
    /// 依赖别名集合，供语义分析/改名器判断「这个首段是别的包」。
    pub fn dep_aliases(&self) -> Vec<String> {
        self.deps.keys().cloned().collect()
    }

    /// 依赖包的根模块文件（`<目录>/lib.lx`）。
    pub fn dep_root_file(&self, alias: &str) -> Option<String> {
        self.deps.get(alias).map(|d| format!("{d}/lib.lx"))
    }
}

/// 清单错误：直接带上文件路径与消息，由调用方决定怎么render。
#[derive(Debug)]
pub struct ManifestError {
    pub code: &'static str,
    pub path: String,
    pub msg: String,
}

impl ManifestError {
    fn new(code: &'static str, path: &str, msg: impl Into<String>) -> Self {
        ManifestError {
            code,
            path: path.to_string(),
            msg: msg.into(),
        }
    }
}

/// 读取 `entry_path` 同目录下的 `lx.toml`；没有这个文件就当作"无依赖的空清单"。
pub fn load_for(entry_path: &str) -> Result<Manifest, ManifestError> {
    load_dir(&parent_dir(entry_path))
}

/// 读取某个包目录下的 `lx.toml`；没有就返回空清单。
pub fn load_dir(dir: &str) -> Result<Manifest, ManifestError> {
    let path = format!("{dir}/lx.toml");
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text, &path, dir),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Manifest::default()),
        Err(e) => Err(ManifestError::new(
            "LX0278",
            &path,
            format!("无法读取 `lx.toml`：{e}"),
        )),
    }
}

fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(0) => "/".to_string(),
        Some(i) => path[..i].to_string(),
        None => ".".to_string(),
    }
}

/// 解析清单文本。`dir` 是 `lx.toml` 所在目录，依赖的相对路径按它拼接。
pub fn parse(text: &str, path: &str, dir: &str) -> Result<Manifest, ManifestError> {
    let mut m = Manifest::default();
    let mut section = String::new();
    for (lineno, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim().to_string();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                return Err(ManifestError::new(
                    "LX0278",
                    path,
                    format!("第 {} 行的节头没有闭合的 `]`：{line}", lineno + 1),
                ));
            }
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(ManifestError::new(
                "LX0278",
                path,
                format!("第 {} 行不是 `key = \"value\"` 形式：{line}", lineno + 1),
            ));
        };
        let key = unquote(k.trim());
        let val = unquote(v.trim());
        match section.as_str() {
            "package" => {
                if key == "name" {
                    m.name = val;
                }
            }
            "deps" => {
                if key.is_empty() {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!("第 {} 行的依赖别名为空", lineno + 1),
                    ));
                }
                if !is_identifier(&key) {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!(
                            "依赖别名 `{key}` 不是合法标识符（字母/数字/单下划线，不能以数字开头、不能含 `__`）"
                        ),
                    ));
                }
                if key == "self" || key == "super" {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!("`{key}` 是模块路径关键字，不能当依赖别名"),
                    ));
                }
                if val.is_empty() {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!("依赖 `{key}` 没有写路径"),
                    ));
                }
                let full = if val.starts_with('/') {
                    val.clone()
                } else {
                    format!("{dir}/{val}")
                };
                m.deps.insert(key, normalize(&full));
            }
            _ => {}
        }
    }
    Ok(m)
}

/// 去掉行尾注释；引号里的 `#` 不算注释。
fn strip_comment(line: &str) -> String {
    let mut out = String::new();
    let mut in_str = false;
    for ch in line.chars() {
        match ch {
            '"' => {
                in_str = !in_str;
                out.push(ch);
            }
            '#' if !in_str => break,
            _ => out.push(ch),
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

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    if s.contains("__") {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 依赖图里的一个包实例。
///
/// 同一目录被两个不同别名引入时会各占一个节点（前缀不同、生成的 C 符号也不同），
/// 与 Cargo 允许同一 crate 以多个名字出现一致。
#[derive(Debug, Clone)]
pub struct PkgNode {
    /// 合并源码里的键前缀（入口包为空）
    pub prefix: Vec<String>,
    /// 包目录（`lx.toml` 所在目录）
    pub dir: String,
    /// 依赖别名 → 节点下标
    pub deps: BTreeMap<String, usize>,
    /// 本包声明了、但别的包才有声明的别名（`LX0290` 提示用）
    pub foreign: Vec<String>,
    /// 父节点（入口包为 `None`），环检测与报错定位用
    pub parent: Option<usize>,
}

impl PkgNode {
    pub fn key(&self) -> String {
        self.prefix.join("::")
    }
    pub fn alias_list(&self) -> Vec<String> {
        self.deps.keys().cloned().collect()
    }
}

/// 整个程序的包图：`pkgs[0]` 是入口包，其余按发现顺序排列。
#[derive(Debug, Clone, Default)]
pub struct PackageGraph {
    pub pkgs: Vec<PkgNode>,
    /// 所有依赖包的前缀（`json`、`json::text`），语义层据此判断包边界
    pub prefixes: Vec<String>,
}

impl PackageGraph {
    pub fn root(&self) -> &PkgNode {
        &self.pkgs[0]
    }

    pub fn root_aliases(&self) -> Vec<String> {
        self.root().alias_list()
    }

    /// 包根前缀（`["json","text"]`）→ 该前缀在 `||` 内部的深度，用于判断路径属于哪个包。
    pub fn floor_of(&self, path: &[String]) -> usize {
        let mut best = 0;
        for p in &self.prefixes {
            let n = p.split("::").count();
            if n > best && n <= path.len() && p.split("::").zip(path).all(|(a, b)| a == b) {
                best = n;
            }
        }
        best
    }
}

/// 手工拼一个包图：`deps` 的每项是 `(完整前缀, 目录)`，`json::text` 会自动挂到
/// `json` 下面；父前缀不存在时挂到入口包。单层与单元测试用。
pub fn graph_of(root_dir: &str, deps: &[(&str, &str)]) -> PackageGraph {
    let mut g = PackageGraph::default();
    g.pkgs.push(PkgNode {
        prefix: Vec::new(),
        dir: root_dir.to_string(),
        deps: BTreeMap::new(),
        foreign: Vec::new(),
        parent: None,
    });
    for (prefix, dir) in deps {
        let segs: Vec<String> = prefix.split("::").map(|s| s.to_string()).collect();
        let parent_segs = &segs[..segs.len().saturating_sub(1)];
        let parent = g
            .pkgs
            .iter()
            .position(|p| p.prefix == parent_segs)
            .unwrap_or(0);
        let idx = g.pkgs.len();
        let alias = segs.last().cloned().unwrap_or_default();
        g.pkgs.push(PkgNode {
            prefix: segs,
            dir: dir.to_string(),
            deps: BTreeMap::new(),
            foreign: Vec::new(),
            parent: Some(parent),
        });
        g.pkgs[parent].deps.insert(alias, idx);
        g.prefixes.push(prefix.to_string());
    }
    let all: Vec<String> = g
        .pkgs
        .iter()
        .flat_map(|p| p.deps.keys().cloned())
        .collect();
    for i in 0..g.pkgs.len() {
        let own = g.pkgs[i].alias_list();
        g.pkgs[i].foreign = all.iter().filter(|a| !own.contains(a)).cloned().collect();
    }
    g
}

/// 依赖嵌套深度上限（同时防住异常深的链路）。
const MAX_PKG_DEPTH: usize = 16;

/// 从入口文件出发，递归读取每个包自己的 `lx.toml`，建出整棵依赖图。
pub fn load_graph(entry_path: &str) -> Result<PackageGraph, ManifestError> {
    let dir = parent_dir(entry_path);
    let mut g = PackageGraph::default();
    g.pkgs.push(PkgNode {
        prefix: Vec::new(),
        dir,
        deps: BTreeMap::new(),
        foreign: Vec::new(),
        parent: None,
    });
    let mut i = 0;
    while i < g.pkgs.len() {
        let man = load_dir(&g.pkgs[i].dir)?;
        let mut resolved: BTreeMap<String, usize> = BTreeMap::new();
        for (alias, dep_dir) in &man.deps {
            // 环：沿父链找同一个目录
            let mut cur = Some(i);
            let mut chain: Vec<String> = vec![alias.clone()];
            while let Some(n) = cur {
                if g.pkgs[n].dir == *dep_dir {
                    chain.reverse();
                    return Err(ManifestError::new(
                        "LX0291",
                        &format!("{}/lx.toml", g.pkgs[n].dir),
                        format!(
                            "依赖成环：{} → {}（`{}` 又指向了 `{}`）",
                            g.pkgs[n].prefix.join("::"),
                            chain.join(""),
                            g.pkgs[i].prefix.join("::"),
                            dep_dir
                        ),
                    ));
                }
                chain.push(g.pkgs[n].prefix.join("::"));
                cur = g.pkgs[n].parent;
            }
            let depth = g.pkgs[i].prefix.len() + 1;
            if depth > MAX_PKG_DEPTH {
                return Err(ManifestError::new(
                    "LX0291",
                    &format!("{}/lx.toml", g.pkgs[i].dir),
                    format!("依赖嵌套超过 {MAX_PKG_DEPTH} 层"),
                ));
            }
            let mut prefix = g.pkgs[i].prefix.clone();
            prefix.push(alias.clone());
            let idx = g.pkgs.len();
            g.prefixes.push(prefix.join("::"));
            g.pkgs.push(PkgNode {
                prefix,
                dir: dep_dir.clone(),
                deps: BTreeMap::new(),
                foreign: Vec::new(),
                parent: Some(i),
            });
            resolved.insert(alias.clone(), idx);
        }
        g.pkgs[i].deps = resolved;
        i += 1;
    }
    // 间接依赖：别的包声明过、本包没声明的别名
    let mut all: Vec<String> = Vec::new();
    for p in &g.pkgs {
        for a in p.deps.keys() {
            if !all.contains(a) {
                all.push(a.clone());
            }
        }
    }
    for i in 0..g.pkgs.len() {
        let own = g.pkgs[i].alias_list();
        g.pkgs[i].foreign = all
            .iter()
            .filter(|a| !own.contains(a))
            .cloned()
            .collect();
    }
    Ok(g)
}

/// 目录拼接后的 `..` / `.` 归一（只按字符串处理，不碰文件系统）。
pub fn normalize(path: &str) -> String {
    let abs = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if matches!(parts.last(), Some(p) if *p != "..") {
                    parts.pop();
                } else if !abs {
                    parts.push("..");
                }
            }
            s => parts.push(s),
        }
    }
    let joined = parts.join("/");
    if abs {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_name_and_deps() {
        let m = parse(
            "# 注释\n[package]\nname = \"app\"\n\n[deps]\njson = \"../json\"\nutil = \"/opt/lx/util\"  # 绝对\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap();
        assert_eq!(m.name, "app");
        assert_eq!(m.deps["json"], "/json");
        assert_eq!(m.deps["util"], "/opt/lx/util");
        assert_eq!(m.dep_root_file("json").unwrap(), "/json/lib.lx");
    }

    #[test]
    fn rejects_bad_alias() {
        let e = parse("[deps]\nmy-json = \"../j\"\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(e.code, "LX0278");
        let e = parse("[deps]\n__x = \"../j\"\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(e.code, "LX0278");
    }

    fn scratch(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lx-manifest-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.to_string_lossy().to_string()
    }

    #[test]
    fn graph_reads_every_package_manifest() {
        let root = scratch("graph");
        for (sub, text) in [
            ("app", "[deps]\njson = \"../json\"\n"),
            ("json", "[deps]\ntext = \"../text\"\n"),
            ("text", "[package]\nname = \"text\"\n"),
        ] {
            let d = format!("{root}/{sub}");
            std::fs::create_dir_all(&d).unwrap();
            if !text.is_empty() {
                std::fs::write(format!("{d}/lx.toml"), text).unwrap();
            }
        }
        let g = load_graph(&format!("{root}/app/main.lx")).unwrap();
        assert_eq!(g.prefixes, vec!["json".to_string(), "json::text".to_string()]);
        assert_eq!(g.root_aliases(), vec!["json".to_string()]);
        // 间接依赖只对 json 可见，app 与 text 都把它当 foreign
        assert_eq!(g.pkgs[0].foreign, vec!["text".to_string()]);
        assert_eq!(
            g.floor_of(&["json".into(), "text".into(), "upper".into()]),
            2
        );
        assert_eq!(g.floor_of(&["util".into()]), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn graph_rejects_dependency_cycle() {
        let root = scratch("cycle");
        for (sub, text) in [
            ("a", "[deps]\nb = \"../b\"\n"),
            ("b", "[deps]\na = \"../a\"\n"),
        ] {
            let d = format!("{root}/{sub}");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(format!("{d}/lx.toml"), text).unwrap();
        }
        let e = load_graph(&format!("{root}/a/main.lx")).unwrap_err();
        assert_eq!(e.code, "LX0291", "{}", e.msg);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn normalize_collapses_dots() {
        assert_eq!(normalize("/p/../json"), "/json");
        assert_eq!(normalize("/p/a/./b"), "/p/a/b");
        assert_eq!(normalize("./a"), "a");
    }
}
