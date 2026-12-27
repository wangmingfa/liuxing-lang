//! lx 缓存根目录的统一解析。
//!
//! 缓存默认落在用户缓存目录，与 `cargo` 的 `target-dir`、当前 worktree、
//! `lx` 二进制所在位置完全解耦，因此跨 worktree / 跨配置共享命中：
//!
//! ```text
//! <cache_root>/check/v1        # lx check 结果
//! <cache_root>/codegen/v1      # C 源码分块索引 + chunks/ 内容寻址块池 + units/ 单元池
//! <cache_root>/build/v1        # .o 与链接好的可执行文件
//! <cache_root>/frontend/v1     # 前端 sema + parse
//! <cache_root>/rt/v1           # 运行库对象缓存（blob-<sha>.o + rt-<key>.ref）
//! <cache_root>/git             # git 依赖镜像与工作树
//! ```
//!
//! 优先级（[`root`]）：
//! 1. `LX_CACHE_ROOT`
//! 2. `$XDG_CACHE_HOME/lx`
//! 3. `$HOME/.cache/lx`（Windows 用 `$USERPROFILE/.cache/lx`）
//! 4. `<temp_dir>/lx-cache`
//!
//! 各子目录仍可用独立的 `LX_*_CACHE_DIR` 覆盖，语义与旧版一致。

use std::path::PathBuf;

use crate::paths;

/// 解析出的缓存根（统一 `/` 分隔符）。
pub fn root() -> String {
    resolve_root(
        env_nonempty("LX_CACHE_ROOT").as_deref(),
        env_nonempty("XDG_CACHE_HOME").as_deref(),
        env_nonempty("HOME").as_deref(),
        env_nonempty("USERPROFILE").as_deref(),
        &std::env::temp_dir().to_string_lossy(),
    )
}

/// 解析单个缓存子目录：`LX_*_CACHE_DIR` 优先，否则 `<cache_root>/<subdir>`。
pub fn dir(override_env: &str, subdir: &str) -> PathBuf {
    resolve_dir(env_nonempty(override_env).as_deref(), &root(), subdir)
}

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn resolve_dir(override_dir: Option<&str>, root: &str, subdir: &str) -> PathBuf {
    match override_dir {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(paths::join(root, subdir)),
    }
}

fn nonempty(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

fn resolve_root(
    cache_root: Option<&str>,
    xdg_cache_home: Option<&str>,
    home: Option<&str>,
    userprofile: Option<&str>,
    temp: &str,
) -> String {
    if let Some(r) = nonempty(cache_root) {
        return paths::normalize(r);
    }
    if let Some(xdg) = nonempty(xdg_cache_home) {
        return paths::join(&paths::normalize(xdg), "lx");
    }
    if let Some(h) = nonempty(home).or_else(|| nonempty(userprofile)) {
        return paths::join(&paths::normalize(h), ".cache/lx");
    }
    paths::join(&paths::normalize(temp), "lx-cache")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_precedence() {
        let h = "/home/u";
        let xdg = "/xdg";
        let tmp = "/tmp";
        assert_eq!(
            resolve_root(Some("/data/lx"), Some(xdg), Some(h), None, tmp),
            "/data/lx"
        );
        assert_eq!(resolve_root(None, Some(xdg), Some(h), None, tmp), "/xdg/lx");
        assert_eq!(
            resolve_root(None, None, Some(h), None, tmp),
            "/home/u/.cache/lx"
        );
        assert_eq!(
            resolve_root(None, None, None, Some("C:\\Users\\u"), tmp),
            "C:/Users/u/.cache/lx"
        );
        assert_eq!(resolve_root(None, None, None, None, tmp), "/tmp/lx-cache");
        // 空字符串与仅空白视为未设置
        assert_eq!(
            resolve_root(Some("  "), Some(xdg), Some(h), None, tmp),
            "/xdg/lx"
        );
        assert_eq!(
            resolve_root(None, Some(""), Some(h), None, tmp),
            "/home/u/.cache/lx"
        );
    }

    #[test]
    fn dir_override_wins_and_normalizes_default() {
        let r = "/home/u/.cache/lx";
        assert_eq!(
            resolve_dir(Some("/custom/cg"), r, "codegen/v1"),
            PathBuf::from("/custom/cg")
        );
        assert_eq!(
            resolve_dir(None, r, "codegen/v1"),
            PathBuf::from("/home/u/.cache/lx/codegen/v1")
        );
        assert_eq!(
            resolve_dir(None, "/", "check/v1"),
            PathBuf::from("/check/v1")
        );
        assert_eq!(
            resolve_dir(None, "C:/", "build/v1"),
            PathBuf::from("C:/build/v1")
        );
    }
}
