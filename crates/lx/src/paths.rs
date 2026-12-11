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
///
/// 盘符后面必须跟分隔符：Windows 的 `C:x` 是"盘符当前目录下的 x"，属于相对路径。
pub fn is_abs(p: &str) -> bool {
    if p.starts_with('/') || p.starts_with('\\') {
        return true;
    }
    match drive_prefix(p) {
        Some(_) => matches!(p.as_bytes().get(2), Some(b'/') | Some(b'\\')),
        None => false,
    }
}

/// 归一化：统一分隔符、去掉空段与 `.`、折叠 `..`。返回的字符串只用 `/`。
pub fn normalize(path: &str) -> String {
    let s = path.replace('\\', "/");
    let mut head = String::new();
    let mut rest = s.as_str();
    let after_slashes = rest.trim_start_matches('/');
    if rest.starts_with("//") && after_slashes.contains('/') {
        // UNC：`\\server\share` → `//server/share`，双斜杠必须留着。
        // 只有一段（`//lx.toml`）不是合法 UNC，按单斜杠处理，免得 Windows 当网络路径。
        head.push_str("//");
        rest = after_slashes;
    } else if let Some(stripped) = rest.strip_prefix('/') {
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
    // `/`、`//`、`C:/` 已经是根，父目录就是自己
    if s == "/" || s == "//" || (s.len() == 3 && s.ends_with(":/")) {
        return s;
    }
    let trimmed = s.trim_end_matches('/');
    match trimmed.rfind('/') {
        // 只切出 UNC 的 `//` 时保留协议头
        Some(1) if trimmed.starts_with("//") => "//".to_string(),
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
    if d == "/" || d == "//" || (d.len() == 3 && d.ends_with(":/")) {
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
        assert_eq!(normalize("//lx.toml"), "/lx.toml"); // 单段不是 UNC，退回单斜杠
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

    // ---- Windows 路径矩阵 ---------------------------------------------------
    // 这些用例不碰文件系统，所以在 mac/Linux 上也会跑；CI 的 Windows job 同样跑，
    // 以前 `C:\...` 只在真机上才会暴露问题，这里提前钉住。

    #[test]
    fn windows_drive_paths_normalize() {
        // 盘符 + 反斜杠 → 统一成正斜杠，盘符原样保留
        assert_eq!(normalize(r"C:\proj\app\main.lx"), "C:/proj/app/main.lx");
        assert_eq!(normalize(r"c:\proj"), "c:/proj");
        // 盘符根自己
        assert_eq!(normalize(r"C:\"), "C:/");
        assert_eq!(normalize("C:/"), "C:/");
        // 盘符 + `.` `..`
        assert_eq!(normalize(r"C:\proj\.\app"), "C:/proj/app");
        assert_eq!(normalize(r"C:\proj\..\lib"), "C:/lib");
        // 根目录之上不再退（`..` 在盘符根处被吃掉）
        assert_eq!(normalize(r"C:\..\..\x"), "C:/x");
        // 混合分隔符
        assert_eq!(normalize(r"C:\proj/app\sub"), "C:/proj/app/sub");
    }

    #[test]
    fn windows_drive_roots_are_not_flattened() {
        // 盘符根拼接要保住 `C:/`，否则会变成相对路径
        assert_eq!(join("C:/", "lx.toml"), "C:/lx.toml");
        assert_eq!(join(r"C:\", "app"), "C:/app");
        assert_eq!(parent("C:/lx.toml"), "C:");
        assert_eq!(parent("C:/"), "C:/");
        // `C:x` 是盘符相对路径：不算绝对，拼出来的仍然是 `C:` 开头
        assert!(!is_abs(r"C:x"));
        assert_eq!(join(r"C:\proj", r"C:\other"), "C:/other");
    }

    #[test]
    fn unc_paths_keep_double_slash() {
        // `\\server\share` 的双斜杠是协议头，不能被 normalize 吃掉
        assert_eq!(
            normalize(r"\\server\share\proj\a.lx"),
            "//server/share/proj/a.lx"
        );
        assert_eq!(normalize("//server/share/./a"), "//server/share/a");
        assert_eq!(parent("//server/share/a.lx"), "//server/share");
        assert_eq!(parent("//server/share"), "//server");
        assert_eq!(parent("//"), "/"); // 孤立的 `//` 不是合法 UNC，按根处理
        assert_eq!(join("//server/share", "a.lx"), "//server/share/a.lx");
        assert!(is_abs(r"\\server\share"));
    }

    #[test]
    fn unknown_windows_quirks_stay_stable() {
        // 目录名里带 `.` 但不是 `.` 段
        assert_eq!(normalize(r"C:\a\.hidden\b"), "C:/a/.hidden/b");
        // 大小写保持原样（Windows 文件系统不区分，但我们不做折叠）
        assert_eq!(normalize(r"C:\Proj\App"), "C:/Proj/App");
        // 末尾多余分隔符
        assert_eq!(normalize(r"C:\proj\app\"), "C:/proj/app");
        assert_eq!(normalize("/proj/app//"), "/proj/app");
    }

    #[test]
    fn display_matches_platform() {
        let shown = display("C:/proj/app.lx");
        if cfg!(windows) {
            assert_eq!(shown, r"C:\proj\app.lx");
        } else {
            assert_eq!(shown, "C:/proj/app.lx");
        }
    }
}
