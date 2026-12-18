//! 跨平台 FFI 构建配置（FFI 设计 v1.2 §6，阶段 0 前置基建）。
//!
//! 三件事：
//! 1. `Target`：--target / LX_TARGET / 宿主探测，OS 名归一化（darwin→macos、win32→windows）。
//! 2. `BuildSpec` + `cfg` 谓词：把 lx.toml `[[ffi]]` 的 base/per-target cflags/ldflags
//!    按 specificity 从泛到特追加合并，收拢 main.rs 里散落的 cc/link 参数。
//! 3. `cache_key`：外部 C 产物缓存键 = 源文件 mtime + 编译器 + flags hash + target 三元组；
//!    flag 变了键必变（MoonUI T233/T157 的坑：改 flag 没 clean，dead_strip 静默失效）。
//!
//! v1 只承诺 GCC/clang 方言（P6）；MSVC 后置。默认 BuildSpec 的参数与旧代码里写死的
//! `-std=c99 <opt> -pthread` / `-pthread -lm` 完全等价——本模块先保证行为不变，
//! 阶段 1 接 extern 时才让真实 [[ffi]] 配置注入 sources/ldflags。

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::SystemTime;

/// 归一化后的目标平台。`os` 取值 macos / windows / linux，`arch` 取 consts::ARCH。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Target {
    pub os: String,
    pub arch: String,
}

impl Target {
    /// 解析 target 字符串（`os` 或 `os-arch`）。OS 别名归一化。
    pub fn parse(s: &str) -> Target {
        let mut it = s.splitn(2, '-');
        let os = it.next().unwrap_or("").trim().to_ascii_lowercase();
        let arch = it
            .next()
            .map(|a| a.trim().to_ascii_lowercase())
            .unwrap_or_else(|| std::env::consts::ARCH.to_ascii_lowercase());
        let os = match os.as_str() {
            "darwin" | "macos" | "osx" => "macos".to_string(),
            "win32" | "win" | "windows" => "windows".to_string(),
            "linux" => "linux".to_string(),
            "" => std::env::consts::OS.to_ascii_lowercase(),
            other => other.to_string(),
        };
        Target { os, arch }
    }

    /// --target > LX_TARGET > 宿主探测。
    pub fn resolve(cli: Option<&str>) -> Target {
        let raw = cli
            .map(str::to_string)
            .or_else(|| std::env::var("LX_TARGET").ok())
            .unwrap_or_else(|| format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH));
        Target::parse(&raw)
    }

    pub fn triple(&self) -> String {
        format!("{}-{}", self.os, self.arch)
    }

    /// 判定 `cfg(os=…, arch=…)` 谓词是否命中当前 target（多条件取交集）。
    pub fn matches_cfg(&self, pred: &str) -> bool {
        let p = pred.trim();
        let inner = p
            .strip_prefix("cfg(")
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or(p);
        if inner.is_empty() {
            return true;
        }
        for cond in inner.split(',') {
            let Some((k, v)) = cond.split_once('=') else {
                return false;
            };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase());
            let hit = match k.as_str() {
                "os" => self.os == v,
                "arch" => self.arch == v,
                _ => false,
            };
            if !hit {
                return false;
            }
        }
        true
    }
}

/// 一组 [[ffi]] 绑定：可选 C 源 + 编译/链接 flag。字段名与 lx.toml 一致。
#[derive(Debug, Clone, Default)]
pub struct FfiEntry {
    pub source: Option<String>,
    pub cflags: Vec<String>,
    pub ldflags: Vec<String>,
    /// per-target 差异：(cfg 谓词, cflags 追加, ldflags 追加)。顺序按出现次序（泛→特）。
    pub targets: Vec<(String, Vec<String>, Vec<String>)>,
}

/// 收拢后的实际构建参数。默认构造等价于旧行为。
#[derive(Debug, Clone)]
pub struct BuildSpec {
    pub cc: String,
    pub cflags: Vec<String>,
    pub ldflags: Vec<String>,
    pub sources: Vec<String>,
    pub target: Target,
}

impl BuildSpec {
    /// 默认 spec：只为不破坏旧行为。opt 是 `cc_opt_level()` 的返回值。
    pub fn default_for(opt: &str, target: Target) -> BuildSpec {
        let mut ldflags = vec!["-pthread".to_string(), "-lm".to_string()];
        if target.os == "windows" {
            ldflags.push("-lws2_32".to_string());
        }
        if target.os == "linux" {
            ldflags.push("-ldl".to_string());
        }
        BuildSpec {
            cc: std::env::var("CC").unwrap_or_else(|_| "cc".to_string()),
            cflags: vec![
                "-std=c99".to_string(),
                opt.to_string(),
                "-pthread".to_string(),
            ],
            ldflags,
            sources: Vec::new(),
            target,
        }
    }

    /// 把 [[ffi]] 条目合并进 spec：base flag 直接追加，per-target 命中的再追加。
    /// 命中多条时按 entry 顺序（配置里从泛写到特），与 §6.3 的「从泛到特追加」一致。
    pub fn merge_entry(&mut self, entry: &FfiEntry) {
        self.cflags.extend(entry.cflags.iter().cloned());
        self.ldflags.extend(entry.ldflags.iter().cloned());
        if let Some(src) = &entry.source {
            self.sources.push(src.clone());
        }
        for (pred, cf, lf) in &entry.targets {
            if self.target.matches_cfg(pred) {
                self.cflags.extend(cf.iter().cloned());
                self.ldflags.extend(lf.iter().cloned());
            }
        }
    }

    /// 外部 C 产物缓存键：源 mtime + cc + flags + target。
    /// 用 DefaultHasher（std 自带，无外部依赖）；src 不存在时 mtime 用 0。
    pub fn cache_key(&self, src: &Path) -> u64 {
        let mut h = DefaultHasher::new();
        self.cc.hash(&mut h);
        self.cflags.hash(&mut h);
        self.ldflags.hash(&mut h);
        self.target.triple().hash(&mut h);
        let mtime = std::fs::metadata(src)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        mtime.hash(&mut h);
        h.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_windows_links_winsock() {
        let win = BuildSpec::default_for("-O1", Target::parse("windows-x86_64"));
        assert!(
            win.ldflags.contains(&"-lws2_32".to_string()),
            "{:?}",
            win.ldflags
        );
        let mac = BuildSpec::default_for("-O1", Target::parse("macos-aarch64"));
        assert!(
            !mac.ldflags.contains(&"-lws2_32".to_string()),
            "{:?}",
            mac.ldflags
        );
    }

    #[test]
    fn target_alias_normalization() {
        assert_eq!(Target::parse("darwin").os, "macos");
        assert_eq!(Target::parse("darwin-aarch64").arch, "aarch64");
        assert_eq!(Target::parse("win32-x86_64").os, "windows");
        assert_eq!(Target::parse("linux").os, "linux");
    }

    #[test]
    fn cfg_predicate_intersection() {
        let mac = Target::parse("macos-aarch64");
        assert!(mac.matches_cfg("cfg(os=macos)"));
        assert!(mac.matches_cfg("cfg(os=macos, arch=aarch64)"));
        assert!(!mac.matches_cfg("cfg(os=macos, arch=x86_64)"));
        assert!(!mac.matches_cfg("cfg(os=linux)"));
    }

    #[test]
    fn merge_entry_appends_base_then_matched_target() {
        let mut spec = BuildSpec::default_for("-O1", Target::parse("macos-aarch64"));
        let entry = FfiEntry {
            source: Some("ffi/adapter.c".to_string()),
            cflags: vec!["-Wall".to_string()],
            ldflags: vec!["-lm".to_string()],
            targets: vec![
                (
                    "cfg(os=macos)".to_string(),
                    vec!["-framework".into(), "Cocoa".into()],
                    vec![],
                ),
                ("cfg(os=linux)".to_string(), vec!["-DLINUX".into()], vec![]),
            ],
        };
        spec.merge_entry(&entry);
        assert_eq!(
            spec.cflags,
            vec![
                "-std=c99",
                "-O1",
                "-pthread",
                "-Wall",
                "-framework",
                "Cocoa"
            ]
        );
        assert!(spec.sources.contains(&"ffi/adapter.c".to_string()));
        assert!(!spec.cflags.iter().any(|f| f == "-DLINUX")); // linux 分支没命中
    }

    #[test]
    fn cache_key_changes_with_flags() {
        let mut a = BuildSpec::default_for("-O1", Target::parse("macos-aarch64"));
        let b = BuildSpec::default_for("-O1", Target::parse("macos-aarch64"));
        let src = Path::new("/nonexistent/ffi.c");
        assert_eq!(a.cache_key(src), b.cache_key(src));
        a.cflags.push("-DDEBUG".to_string());
        assert_ne!(a.cache_key(src), b.cache_key(src));
    }
}
