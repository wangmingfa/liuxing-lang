//! 路径字符串的统一处理。
//!
//! 内部一律用 `/` 表示层级：Windows 的 `std::fs` 同样接受 `/`，这样字符串比较、
//! 来源映射、`lx.toml` 里的相对路径都不用分平台写两套。
//!
//! 入口处（命令行参数、`temp_dir()`、清单里的路径）可能带 `\`，也可能带盘符
//! （`C:\proj`），所以拼路径前必须过一遍 [`normalize`]。历史教训：`format!("{dir}/lx.toml")`
//! 在 `dir == "/"` 时会拼出 `//lx.toml`，Windows 把 `//host/share` 当 UNC 网络路径，
//! 读文件报的不是 `NotFound`，于是"没有清单"被当成硬错误——整套依赖解析直接失效。

use std::path::Path;

/// 盘符前缀（`C:`），Windows 专有但这里只做字符串判断，任何平台都能安全调用。
fn drive_prefix(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        Some(&s[..2])
    } else {
        None
    }
}

/// 绝对路径：`/x`、`\x`、`C:\x`、`C:/x` 都算。
pub fn is_abs(p: &str) -> bool {
    p.starts_with('/') || p.starts_with('\\') || drive_prefix(p).is_some()
}

/// 归一化：统一分隔符、去掉空段与 `.`、折叠 `..`。返回的字符串只用 `/`。
pub fn normalize(path: &str) -> String {
    let s = path.replace('\\', "/");
    let mut head = String::new();
    let mut rest = s.as_str();
    if let Some(stripped) = rest.strip_prefix('/') {
        head.push('/');
        rest = stripped.trim_start_matches('/');
    } else if let Some(d) = drive_prefix(rest) {
        head.push_str(d);
        rest = &rest[2..];
        if let Some(stripped) = rest.strip_prefix('/') {
            head.push('/');
            rest = stripped;
        }
    }

    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split('/') {
        match seg {
            "" | "." => {}
            ".." => match parts.last() {
                Some(p) if *p != ".." => {
                    parts.pop();
                }
                _ => {
                    if head.is_empty() {
                        parts.push("..");
                    }
                }
            },
            s => parts.push(s),
        }
    }

    let joined = parts.join("/");
    if head.is_empty() {
        if joined.is_empty() {
            ".".to_string()
        } else {
            joined
        }
    } else if joined.is_empty() {
        head // `/` 或 `C:/`
    } else {
        format!("{head}{joined}")
    }
}

/// 父目录；没有父目录时给 `.`（当前目录）。
pub fn parent(path: &str) -> String {
    let s = normalize(path);
    let trimmed = s.trim_end_matches('/');
    match trimmed.rfind('/') {
        // `/t.lx` 的父目录是根
        Some(0) => "/".to_string(),
        Some(i) => trimmed[..i].to_string(),
        // `t.lx`、`C:/t.lx`、`C:` 都没有可用的父目录
        None => ".".to_string(),
    }
}

/// 目录 + 名字。`name` 本身是绝对路径时直接用 `name`。
pub fn join(dir: &str, name: &str) -> String {
    if is_abs(name) {
        return normalize(name);
    }
    let d = normalize(dir);
    // 根目录（`/`、`C:/`）要保住末尾的斜杠，否则会拼成相对路径
    if d == "/" || (d.len() == 3 && d.ends_with(":/")) {
        return normalize(&format!("{d}{name}"));
    }
    normalize(&format!("{d}/{name}"))
}

/// 给错误信息用：把路径转成当前平台的写法（Windows 上把 `/` 换回 `\`）。
pub fn display(path: &str) -> String {
    if cfg!(windows) {
        path.replace('/', "\\")
    } else {
        path.to_string()
    }
}

/// 判断文件是否存在（内部都是 `/` 路径，交给 `std::fs` 即可）。
pub fn is_file(path: &str) -> bool {
    Path::new(path).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_handles_both_separators() {
        assert_eq!(normalize("/p/../json"), "/json");
        assert_eq!(normalize("/p/a/./b"), "/p/a/b");
        assert_eq!(normalize("./a"), "a");
        assert_eq!(normalize(r"C:\proj\app\.\main.lx"), "C:/proj/app/main.lx");
        assert_eq!(normalize(r"C:\proj\..\lib"), "C:/lib");
        assert_eq!(normalize("//lx.toml"), "/lx.toml");
    }

    #[test]
    fn parent_never_returns_empty() {
        assert_eq!(parent("/t.lx"), "/");
        assert_eq!(parent("/proj/main.lx"), "/proj");
        assert_eq!(parent("t.lx"), ".");
        assert_eq!(parent(r"C:\proj\main.lx"), "C:/proj");
        assert_eq!(parent("C:/main.lx"), "C:");
    }

    #[test]
    fn join_keeps_single_slash_and_respects_abs() {
        assert_eq!(join("/", "lx.toml"), "/lx.toml");
        assert_eq!(join("/proj", "app/lib.lx"), "/proj/app/lib.lx");
        assert_eq!(join(r"C:\proj", "app"), "C:/proj/app");
        assert_eq!(join("/proj", "/abs/lib.lx"), "/abs/lib.lx");
        assert!(is_abs(r"C:\x"));
        assert!(is_abs("/x"));
        assert!(!is_abs("x/y"));
    }
}
