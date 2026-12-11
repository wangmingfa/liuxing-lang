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
//! 其余 `<依赖目录>/a/b.lx` 就是模块 `json::a::b`。依赖只能引用自己和自己的子模块，
//! 不支持依赖再带依赖（单层）。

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
    let dir = parent_dir(entry_path);
    let path = format!("{dir}/lx.toml");
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text, &path, &dir),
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

    #[test]
    fn normalize_collapses_dots() {
        assert_eq!(normalize("/p/../json"), "/json");
        assert_eq!(normalize("/p/a/./b"), "/p/a/b");
        assert_eq!(normalize("./a"), "a");
    }
}
