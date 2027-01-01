//! 跨平台 FFI 构建配置（FFI 设计 v1.2 §6，阶段 0 前置基建）。
//!
//! 三件事：
//! 1. `Target`：--target / LX_TARGET / 宿主探测，OS 名归一化（darwin→macos、win32→windows）。
//! 2. `BuildSpec` + `cfg` 谓词：把 lx.toml `[[ffi]]` 的 base/per-target cflags/ldflags
//!    按 specificity 从泛到特追加合并，收拢 main.rs 里散落的 cc/link 参数。
//! 3. `cache_key`：外部 C 产物缓存键 = 源路径 + 源文件 mtime + 编译器 + flags hash + target 三元组；
//!    flag 变了键必变（MoonUI T233/T157 的坑：改 flag 没 clean，dead_strip 静默失效）；
//!    路径也必须入键——git checkout 常把多个 `[[ffi]] source` 置成同一 mtime，
//!    仅按 mtime+flags 会把不同 `.c` 命中同一份缓存 `.o`，导致链接期 Undefined symbols。
//!
//! v1 只承诺 GCC/clang 方言（P6）；MSVC 后置。默认 BuildSpec 的参数是
//! `-std=c11 <opt> -pthread -Wno-pass-failed -ffunction-sections -fdata-sections` /
//! `-pthread -lm <平台库> -Wl,-dead_strip|--gc-sections`：C 标准从 C99 升到 C11，是为了让
//! clang 给「迭代次数未知」的循环带上 `llvm.loop.mustprogress`，使循环自动展开
//! 生效（benchmark 优化实测，见 docs/pitfalls/benchmark性能优化-v2.md）；
//! 函数/数据分段 + 链接期死段裁剪（macOS `-dead_strip`、Linux/Windows `--gc-sections`）
//! 让 split 模式的运行库/模块独立 `.o` 只链接真正用到的函数与数据，见
//! docs/pitfalls/lx-linker-section-gc-v1.md。阶段 1 接 extern 后才让真实 [[ffi]]
//! 配置注入 sources/ldflags。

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

impl Default for Target {
    fn default() -> Target {
        Target::host()
    }
}

impl Target {
    /// 宿主平台（`std::env::consts::OS` / `ARCH`），归一化后。
    pub fn host() -> Target {
        Target {
            os: std::env::consts::OS.to_ascii_lowercase(),
            arch: std::env::consts::ARCH.to_ascii_lowercase(),
        }
    }

    /// 是否与宿主不同（交叉编译场景）。
    pub fn differs_from_host(&self) -> bool {
        *self != Target::host()
    }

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
    /// 仅用于 `[[ffi]]` 外部 C 源编译的 flags（基础 cflags + 各 [[ffi]] cflags）。
    /// 不能直接并入 `cflags`：否则 FFI 的 `-O2`/`-std=c99` 等会泄漏到 lx 生成的
    /// C 单元和运行库，既改变生成代码的优化级别/语言标准，也让编译明显变慢。
    pub ffi_cflags: Vec<String>,
    pub ldflags: Vec<String>,
    pub sources: Vec<String>,
    pub target: Target,
    /// `--sysroot`（交叉编译的目标根）；None 表示不传给 cc。
    pub sysroot: Option<String>,
    /// 开发构建（`lx run` / `lx dev`）下允许降为 `-O0` 的冷模块列表，
    /// 来自入口包及其本地路径依赖的 `[dev] opt_o0`。条目是模块 key 或后缀，
    /// 按 `::` 边界匹配；不影响 FFI cflags、链接 flags 与非开发构建。
    pub dev_o0_modules: Vec<String>,
}

impl BuildSpec {
    /// 默认 spec（开启 section GC 版本）。opt 是 `cc_opt_level()` 的返回值。
    pub fn default_for(opt: &str, target: Target) -> BuildSpec {
        Self::default_for_with_section_gc(opt, target, true)
    }

    /// 默认 spec；`section_gc` 控制是否追加函数/数据分段与链接期死段裁剪：
    /// 编译 `-ffunction-sections -fdata-sections`，链接 macOS `-Wl,-dead_strip`、
    /// Linux/Windows `-Wl,--gc-sections`。split 模式下运行库与各模块单元是独立
    /// `.o`（非 static 函数在编译期删不掉），靠链接器按引用只保留可达函数与数据。
    /// 这些旗标进 cflags/ldflags，因此自动进所有字节与对象/链接缓存键。
    pub fn default_for_with_section_gc(opt: &str, target: Target, section_gc: bool) -> BuildSpec {
        let mut ldflags = vec!["-pthread".to_string(), "-lm".to_string()];
        if target.os == "windows" {
            ldflags.push("-lws2_32".to_string());
            // lx_args_capture 用 CommandLineToArgvW 解析 Windows 宽字符命令行
            ldflags.push("-lshell32".to_string());
        }
        if target.os == "linux" {
            ldflags.push("-ldl".to_string());
        }
        if section_gc {
            match target.os.as_str() {
                "macos" => ldflags.push("-Wl,-dead_strip".to_string()),
                "linux" | "windows" => ldflags.push("-Wl,--gc-sections".to_string()),
                _ => {}
            }
        }
        let mut cflags = vec![
            "-std=c11".to_string(),
            opt.to_string(),
            "-pthread".to_string(),
            // codegen 给循环加的 `#pragma clang loop unroll_count(4)` 是尽力而为的
            // 提示：含调用/复杂控制流的循环 clang 无法展开时会报 -Wpass-failed，
            // 属预期噪声，统一关掉。
            "-Wno-pass-failed".to_string(),
        ];
        if section_gc {
            cflags.push("-ffunction-sections".to_string());
            cflags.push("-fdata-sections".to_string());
        }
        BuildSpec {
            cc: std::env::var("CC").unwrap_or_else(|_| "cc".to_string()),
            ffi_cflags: cflags.clone(),
            cflags,
            ldflags,
            sources: Vec::new(),
            target,
            sysroot: None,
            dev_o0_modules: Vec::new(),
        }
    }

    /// 该模块 key 是否命中 `[dev] opt_o0` 冷模块列表：完整 key 相等，或以
    /// `::<条目>` 结尾（`lsp` 命中 `lsp` / `linc::lsp`；`lxui::pdf` 命中
    /// `lxui::pdf` / `linc::lxui::pdf`）。空条目忽略。
    pub fn is_dev_o0_module(&self, key: &str) -> bool {
        self.dev_o0_modules.iter().any(|pat| {
            let pat = pat.trim();
            !pat.is_empty()
                && (key == pat
                    || key
                        .strip_suffix(pat)
                        .is_some_and(|prefix| prefix.ends_with("::")))
        })
    }

    /// 开发构建（`lx run` / `lx dev`）的 C 单元优化参数：只在默认 `-O1`
    /// 上追加 `-fno-inline-functions`（实测 linc 渲染无退化、C 编译明显变快）。
    /// 只改生成 C 单元的 `cflags`，绝不改 FFI 的 `ffi_cflags`。
    pub fn apply_dev_fast_flags(&mut self) {
        if self.cflags.iter().any(|f| f == "-O1")
            && !self.cflags.iter().any(|f| f == "-fno-inline-functions")
        {
            self.cflags.push("-fno-inline-functions".to_string());
        }
    }

    /// 开发构建的共享运行库 spec：`lx_rt.c` 是所有程序的热路径，保持纯 `-O1`
    /// 不降级、也不追加 `-fno-inline-functions`；实测运行库 noinline 会让无头
    /// 启动明显变慢，而 runtime 本来跨程序缓存、编译耗时只付一次。
    pub fn without_dev_noinline(&self) -> BuildSpec {
        let mut rt = self.clone();
        rt.cflags.retain(|f| f != "-fno-inline-functions");
        rt
    }

    /// 开发构建下单个生成单元的实际 spec：命中冷模块列表时把 `-O1` 降为
    /// `-O0` 并去掉 `-fno-inline-functions`（O0 下无意义）；其余单元沿用全局
    /// dev 参数。降级只发生在全局仍是 `-O1` 时，显式 `LX_OPT_LEVEL` 优先。
    pub fn for_dev_unit(&self, module_key: &str) -> BuildSpec {
        let mut unit = self.clone();
        if module_key.is_empty() || !self.is_dev_o0_module(module_key) {
            return unit;
        }
        let Some(pos) = unit.cflags.iter().position(|f| f == "-O1") else {
            return unit;
        };
        unit.cflags[pos] = "-O0".to_string();
        unit.cflags.retain(|f| f != "-fno-inline-functions");
        unit
    }

    /// `--cc <编译器>`：覆盖 `CC` 环境变量（交叉编译器前缀入口，如 `aarch64-linux-gnu-gcc`）。
    pub fn with_cc(mut self, cc: String) -> Self {
        self.cc = cc;
        self
    }

    /// `--sysroot <路径>`：追加 `--sysroot=<路径>` 进 cflags（GCC/clang 都认），
    /// 记在字段里供 `lx target` 汇报。缓存键已含 cflags，sysroot 自动进键。
    pub fn with_sysroot(mut self, sysroot: Option<String>) -> Self {
        if let Some(s) = &sysroot {
            self.cflags.push(format!("--sysroot={s}"));
            self.ffi_cflags.push(format!("--sysroot={s}"));
        }
        self.sysroot = sysroot;
        self
    }

    /// 交叉编译提示文案（§6.5：不做二进制自动探测，只留入口）。纯函数便于测试：
    /// 仅当「目标与宿主不同」且「cc 仍是默认值」时返回文案，否则 None。
    pub fn cross_hint_text(target: &Target, cc_is_default: bool) -> Option<String> {
        if !target.differs_from_host() || !cc_is_default {
            return None;
        }
        Some(format!(
            "提示：目标 {} 与宿主 {} 不同，交叉编译需要交叉工具链：--cc <编译器>（如 aarch64-linux-gnu-gcc）或 CC 环境变量指定，--sysroot <路径> 指定 sysroot；本工具链不做自动探测。",
            target.triple(),
            Target::host().triple()
        ))
    }

    /// 交叉编译提示：目标与宿主不同且 cc 仍是默认宿主编译器（没给 `--cc`、
    /// 没设 `CC`）时返回一行提示文案，否则 None——用户已显式指定工具链，不再打扰。
    pub fn cross_toolchain_hint(&self) -> Option<String> {
        Self::cross_hint_text(&self.target, self.cc == "cc")
    }

    /// 把 [[ffi]] 条目合并进 spec：base flag 直接追加，per-target 命中的再追加。
    /// 命中多条时按 entry 顺序（配置里从泛写到特），与 §6.3 的「从泛到特追加」一致。
    pub fn merge_entry(&mut self, entry: &FfiEntry) {
        self.ffi_cflags.extend(entry.cflags.iter().cloned());
        self.ldflags.extend(entry.ldflags.iter().cloned());
        if let Some(src) = &entry.source {
            self.sources.push(src.clone());
        }
        for (pred, cf, lf) in &entry.targets {
            if self.target.matches_cfg(pred) {
                self.ffi_cflags.extend(cf.iter().cloned());
                self.ldflags.extend(lf.iter().cloned());
            }
        }
    }

    /// 外部 C 产物缓存键：源路径 + 源 mtime + cc + flags + target。
    /// 用 DefaultHasher（std 自带，无外部依赖）；src 不存在时 mtime 用 0。
    /// 路径入键避免不同 C 源文件在同 mtime、同 flags 下复用到同一份 `.o`。
    pub fn cache_key(&self, src: &Path) -> u64 {
        let mut h = DefaultHasher::new();
        self.cc.hash(&mut h);
        std::fs::canonicalize(src)
            .unwrap_or_else(|_| src.to_path_buf())
            .hash(&mut h);
        self.cflags.hash(&mut h);
        self.ffi_cflags.hash(&mut h);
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
        assert!(
            win.ldflags.contains(&"-lshell32".to_string()),
            "Windows 需要 shell32 解析宽字符命令行：{:?}",
            win.ldflags
        );
        assert!(win.ldflags.contains(&"-Wl,--gc-sections".to_string()));
        let mac = BuildSpec::default_for("-O1", Target::parse("macos-aarch64"));
        assert!(
            !mac.ldflags.contains(&"-lws2_32".to_string()),
            "{:?}",
            mac.ldflags
        );
        assert!(
            !mac.ldflags.contains(&"-lshell32".to_string()),
            "{:?}",
            mac.ldflags
        );
        assert!(mac.ldflags.contains(&"-Wl,-dead_strip".to_string()));
        assert!(!mac.ldflags.contains(&"-Wl,--gc-sections".to_string()));
    }

    #[test]
    fn section_gc_flags_are_target_specific_and_switchable() {
        for (target, ld_flag) in [
            ("macos-aarch64", "-Wl,-dead_strip"),
            ("linux-x86_64", "-Wl,--gc-sections"),
            ("windows-x86_64", "-Wl,--gc-sections"),
        ] {
            let spec = BuildSpec::default_for("-O1", Target::parse(target));
            assert!(spec.cflags.contains(&"-ffunction-sections".to_string()));
            assert!(spec.cflags.contains(&"-fdata-sections".to_string()));
            assert!(
                spec.ldflags.iter().any(|f| f == ld_flag),
                "{target} {:?}",
                spec.ldflags
            );
            let off = BuildSpec::default_for_with_section_gc("-O1", Target::parse(target), false);
            assert!(
                !off.cflags
                    .iter()
                    .any(|f| f.starts_with("-ffunction-sections"))
            );
            assert!(!off.cflags.iter().any(|f| f.starts_with("-fdata-sections")));
            assert!(!off.ldflags.iter().any(|f| f.starts_with("-Wl,-dead_strip") || f.starts_with("-Wl,--gc-sections")));
            let src = Path::new("/nonexistent/ffi.c");
            assert_ne!(spec.cache_key(src), off.cache_key(src));
        }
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
        // 生成代码/运行库只拿基础 cflags，FFI 的 cflags 不能泄漏进来。
        assert_eq!(
            spec.cflags,
            vec![
                "-std=c11",
                "-O1",
                "-pthread",
                "-Wno-pass-failed",
                "-ffunction-sections",
                "-fdata-sections"
            ]
        );
        assert_eq!(
            spec.ffi_cflags,
            vec![
                "-std=c11",
                "-O1",
                "-pthread",
                "-Wno-pass-failed",
                "-ffunction-sections",
                "-fdata-sections",
                "-Wall",
                "-framework",
                "Cocoa"
            ]
        );
        assert!(spec.sources.contains(&"ffi/adapter.c".to_string()));
        assert!(!spec.ffi_cflags.iter().any(|f| f == "-DLINUX")); // linux 分支没命中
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

    #[test]
    fn cache_key_distinguishes_different_source_paths() {
        let spec = BuildSpec::default_for("-O1", Target::parse("macos-aarch64"));
        assert_ne!(
            spec.cache_key(Path::new("/nonexistent/a.c")),
            spec.cache_key(Path::new("/nonexistent/b.c")),
            "不同 C 源文件即使 mtime 与 flags 相同也不能复用同一份缓存 .o"
        );
    }

    #[test]
    fn sysroot_enters_cflags_and_cache_key() {
        let plain = BuildSpec::default_for("-O1", Target::parse("linux-x86_64"));
        assert!(!plain.cflags.iter().any(|f| f.starts_with("--sysroot=")));
        let with = BuildSpec::default_for("-O1", Target::parse("linux-x86_64"))
            .with_sysroot(Some("/opt/cross".to_string()));
        assert!(
            with.cflags.iter().any(|f| f == "--sysroot=/opt/cross"),
            "{:?}",
            with.cflags
        );
        assert_eq!(with.sysroot.as_deref(), Some("/opt/cross"));
        let src = Path::new("/nonexistent/ffi.c");
        assert_ne!(plain.cache_key(src), with.cache_key(src));
    }

    #[test]
    fn cc_override_replaces_compiler() {
        let spec = BuildSpec::default_for("-O1", Target::parse("macos-aarch64"))
            .with_cc("aarch64-linux-gnu-gcc".to_string());
        assert_eq!(spec.cc, "aarch64-linux-gnu-gcc");
    }

    /// 与宿主不同的目标（OS 与 arch 都翻转），用于宿主无关的交叉测试：
    /// CI 覆盖 linux-x86_64 / macos-aarch64 / macos-x86_64 / windows-x86_64，
    /// 不能写死某个 target 字符串当作「一定不是宿主」。
    fn other_target() -> Target {
        let host = Target::host();
        Target {
            os: if host.os == "linux" {
                "macos".to_string()
            } else {
                "linux".to_string()
            },
            arch: if host.arch == "x86_64" {
                "aarch64".to_string()
            } else {
                "x86_64".to_string()
            },
        }
    }

    #[test]
    fn cross_hint_text_pure_rules() {
        // 目标 == 宿主：无提示。
        assert!(BuildSpec::cross_hint_text(&Target::host(), true).is_none());
        // 目标 != 宿主但显式指定了交叉编译器：无提示（用户已负责）。
        let other = other_target();
        assert!(BuildSpec::cross_hint_text(&other, false).is_none());
        // 目标 != 宿主且 cc 是默认值：给提示（文案含目标三元组）。
        let hint = BuildSpec::cross_hint_text(&other, true).expect("交叉目标 + 默认 cc 应有提示");
        assert!(hint.contains(&other.triple()), "{hint}");
        assert!(hint.contains("--sysroot"), "{hint}");
        assert!(hint.contains("aarch64-linux-gnu-gcc"), "{hint}");
    }

    #[test]
    fn dev_fast_flags_and_unit_o0_matching() {
        let mut spec = BuildSpec::default_for("-O1", Target::host());
        assert!(spec.cflags.iter().any(|f| f == "-O1"));
        spec.dev_o0_modules = vec!["lsp".into(), "lxui::pdf".into(), "".into()];
        spec.apply_dev_fast_flags();
        spec.apply_dev_fast_flags(); // 幂等
        assert_eq!(
            spec.cflags
                .iter()
                .filter(|f| f.as_str() == "-fno-inline-functions")
                .count(),
            1
        );
        // FFI cflags 不受开发构建 noinline 影响
        assert!(!spec.ffi_cflags.iter().any(|f| f == "-fno-inline-functions"));
        assert!(spec.is_dev_o0_module("lsp"));
        assert!(spec.is_dev_o0_module("linc::lsp"));
        assert!(spec.is_dev_o0_module("lxui::pdf"));
        assert!(spec.is_dev_o0_module("linc::lxui::pdf"));
        assert!(!spec.is_dev_o0_module("xlsp"));
        assert!(!spec.is_dev_o0_module("linc::view::panels::lsp_extra"));
        let hot = spec.for_dev_unit("paint");
        assert!(hot.cflags.iter().any(|f| f == "-O1"));
        assert!(hot.cflags.iter().any(|f| f == "-fno-inline-functions"));
        let cold = spec.for_dev_unit("linc::lxui::pdf");
        assert!(cold.cflags.iter().any(|f| f == "-O0"));
        assert!(!cold.cflags.iter().any(|f| f == "-O1"));
        assert!(!cold.cflags.iter().any(|f| f == "-fno-inline-functions"));
        // 显式非 O1 时不做降级
        let mut o2 = BuildSpec::default_for("-O2", Target::host());
        o2.dev_o0_modules = vec!["lsp".into()];
        let keep = o2.for_dev_unit("lsp");
        assert!(keep.cflags.iter().any(|f| f == "-O2"));
        assert!(!keep.cflags.iter().any(|f| f == "-O0"));
    }

    #[test]
    fn host_differs_when_os_or_arch_changes() {
        let host = Target::host();
        assert!(!host.differs_from_host());
        let other_os = Target {
            os: if host.os == "linux" {
                "macos".to_string()
            } else {
                "linux".to_string()
            },
            arch: host.arch.clone(),
        };
        assert!(other_os.differs_from_host());
        let other_arch = Target {
            os: host.os.clone(),
            arch: if host.arch == "x86_64" {
                "aarch64".to_string()
            } else {
                "x86_64".to_string()
            },
        };
        assert!(other_arch.differs_from_host());
    }
}
