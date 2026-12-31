//! `lx.toml`：包清单（包名 + 依赖别名 → 本地目录或 git 仓库）。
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
//! text = { git = "https://example.com/text.git", branch = "main" }
//! ```
//!
//! 依赖的根模块文件默认是 `<依赖目录>/lib.lx`（对应 `@`，也就是 `json::…` 的最外层），
//! 依赖自己想换文件名就在它自己的清单里写 `[lib] path = "…"`；其余
//! `<依赖目录>/a/b.lx` 就是模块 `json::a::b`。
//!
//! 依赖是**多层**的（C15）：每个包都按自己目录下的 `lx.toml` 解析自己的 `[deps]`，
//! 所以 `app → json → text` 时 `text` 的模块键是 `json::text::…`。与 Cargo 一致，
//! 传递依赖会被构建，但**只有直接声明它的包能引用**：`app` 里写 `text::…` 会报
//! `LX0290`（要直引就在自己的 `lx.toml` 里声明）。依赖成环报 `LX0291`。
//!
//! 版本（C16）：包里可以写 `[package] version = "0.3.1"`，依赖可以加版本要求
//! `json = { path = "../json", version = "^0.3" }`。没有包仓库，版本只做**兼容性校验**：
//! 实际版本不满足要求报 `LX0292`；解析结果记在包根目录的 `lx.lock` 里。
//!
//! git 依赖（12-18）：`alias = { git = "<url>", rev/branch/tag = "…" }` 由 `gitdep`
//! 拉到本地缓存并检出，`lx.lock` 记录解析到的 commit；`--locked` 校验锁文件一致性。

use std::collections::BTreeMap;

use crate::buildcfg::Target;

use crate::semver::{Req, Version};

/// `[deps]` 里一项的来源：本地目录或 git 仓库。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepSource {
    /// 本地目录（已按清单目录拼接、归一）
    Path(String),
    /// git 仓库（URL + 可选 rev/branch/tag）
    Git(GitSpec),
    /// 本地 `.lxpkg` 预编译包文件（已按清单目录拼接、归一）
    LxPkg(String),
}

/// git 仓库依赖的清单写法。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitSpec {
    pub url: String,
    pub rev: Option<String>,
    pub branch: Option<String>,
    pub tag: Option<String>,
}

/// `[deps]` 里的一项：来源 + 可选的版本要求。
#[derive(Debug, Clone)]
pub struct DepSpec {
    pub source: DepSource,
    /// `version = "^0.3"` 这类要求；不写就是 `None`（不做校验）
    pub req: Option<Req>,
}

impl DepSpec {
    /// 本地路径依赖的目录；git 依赖在解析前没有固定目录，返回 `None`。
    pub fn path(&self) -> Option<&str> {
        match &self.source {
            DepSource::Path(p) => Some(p),
            DepSource::Git(_) | DepSource::LxPkg(_) => None,
        }
    }
}

/// 包类型（`[package] kind`）。默认 `Auto`：只看磁盘上有什么文件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    /// 没写 `kind`：有 `lib.lx` 就是库，有 `[[bin]]`/`fn main` 就是程序，不做额外校验
    #[default]
    Auto,
    /// 只能被依赖
    Lib,
    /// 只能自己跑
    Bin,
    /// 既能被依赖，也能自己跑（`lib.lx` + 至少一个 `[[bin]]`）
    LibBin,
}

impl Kind {
    fn parse(text: &str) -> Option<Kind> {
        match text {
            "auto" => Some(Kind::Auto),
            "lib" => Some(Kind::Lib),
            "bin" => Some(Kind::Bin),
            "lib+bin" | "lib-bin" | "both" => Some(Kind::LibBin),
            _ => None,
        }
    }

    pub fn want_lib(self) -> bool {
        matches!(self, Kind::Lib | Kind::LibBin)
    }

    pub fn want_bin(self) -> bool {
        matches!(self, Kind::Bin | Kind::LibBin)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Auto => "auto",
            Kind::Lib => "lib",
            Kind::Bin => "bin",
            Kind::LibBin => "lib+bin",
        }
    }
}

/// `[[bin]]`：一个可执行入口。
#[derive(Debug, Clone, Default)]
pub struct Bin {
    /// 产物名，也是 `--bin` 选择时用的名字
    pub name: String,
    /// 入口源文件（已按清单目录拼接、归一）
    pub path: String,
}

/// `lx build` 成功后的命令钩子：按宿主 OS 选择 argv，未配置对应平台时回退 `default`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PostBuildHook {
    pub default: Option<Vec<String>>,
    pub macos: Option<Vec<String>>,
    pub windows: Option<Vec<String>>,
    pub linux: Option<Vec<String>>,
}

impl PostBuildHook {
    /// 当前宿主 OS 对应的命令；缺省回退 `default`，都没有返回 `None`。
    pub fn command_for(&self, os: &str) -> Option<&[String]> {
        let specific = match os {
            "macos" => self.macos.as_deref(),
            "windows" => self.windows.as_deref(),
            "linux" => self.linux.as_deref(),
            _ => None,
        };
        specific.or(self.default.as_deref())
    }
}

/// 编译期变量的值：字符串 / 64 位整数 / 布尔，注入源码时对应 `str` / `i64` / `bool` 常量。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstValue {
    Str(String),
    Int(i64),
    Bool(bool),
}

/// 包目录里的 `{ pkg = "..." }` 规则字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PkgField {
    Name,
    Version,
}

/// `lx.toml` `[consts]` 里一项的求值规则。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstRule {
    /// 字面量：字符串 / 整数 / 布尔
    Literal(ConstValue),
    /// `{ env = "VAR" }`，可选 `default = "..."`（环境变量缺失时使用）
    Env {
        var: String,
        default: Option<String>,
    },
    /// `{ git = "short" | "rev" }`，读取包目录所在 git 仓库的当前提交；可选 `default = "..."`（非 git 目录/失败时使用）
    Git {
        short: bool,
        default: Option<String>,
    },
    /// `{ date = "utc" | "unix" }`：当前 UTC 日期（YYYY-MM-DD）或 Unix 时间戳（秒）
    Date { unix: bool },
    /// `{ pkg = "name" | "version" }`：当前包 `[package] name` / `[package] version`
    Pkg { field: PkgField },
}

impl ConstRule {
    /// 按规则求值；失败返回给用户看的原因（由展开阶段包成 LX0292 诊断）。
    pub fn eval(&self, node: &PkgNode) -> Result<ConstValue, String> {
        match self {
            ConstRule::Literal(v) => Ok(v.clone()),
            ConstRule::Env { var, default } => match std::env::var(var) {
                Ok(v) => Ok(ConstValue::Str(v)),
                Err(_) => default
                    .clone()
                    .map(ConstValue::Str)
                    .ok_or_else(|| format!("环境变量 `{var}` 未设置且规则没有 `default`")),
            },
            ConstRule::Git { short, default } => {
                let mut cmd = std::process::Command::new("git");
                cmd.arg("-C").arg(&node.dir).arg("rev-parse");
                if *short {
                    cmd.arg("--short");
                }
                cmd.arg("HEAD");
                let got = cmd.output().ok().and_then(|o| {
                    if o.status.success() {
                        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                        (!s.is_empty()).then_some(s)
                    } else {
                        None
                    }
                });
                if let Some(s) = got {
                    return Ok(ConstValue::Str(s));
                }
                if let Some(d) = default {
                    return Ok(ConstValue::Str(d.clone()));
                }
                Err(format!(
                    "无法读取 `{}` 的 git 提交（`git rev-parse` 失败，且规则没有 `default`）",
                    node.dir
                ))
            }
            ConstRule::Date { unix } => {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                if *unix {
                    Ok(ConstValue::Str(secs.to_string()))
                } else {
                    Ok(ConstValue::Str(utc_date(secs)))
                }
            }
            ConstRule::Pkg { field } => match field {
                PkgField::Name => {
                    if node.name.is_empty() {
                        Err("当前包的 `lx.toml` 没有填写 `[package] name`".to_string())
                    } else {
                        Ok(ConstValue::Str(node.name.clone()))
                    }
                }
                PkgField::Version => match &node.version {
                    Some(v) => Ok(ConstValue::Str(v.to_string())),
                    None => Err("当前包的 `lx.toml` 没有填写 `[package] version`".to_string()),
                },
            },
        }
    }
}

/// Unix 秒 → UTC 日期 `YYYY-MM-DD`（Howard Hinnant civil_from_days 算法）。
fn utc_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}")
}

/// 校验编译期变量名（`[consts]` 键 / `-D` / `LX_DEFINE_` 后缀）：
/// 必须是合法标识符，不能自带 `LX_` 前缀，生成的 `LX_<KEY>` 也不能含 `__`，
/// 并且不能占用编译器内置的 `PKG_VERSION` / `PKG_NAME`。
pub fn validate_const_key(key: &str) -> Result<(), String> {
    if key.is_empty() {
        return Err("编译期变量名为空".to_string());
    }
    if key.starts_with("LX_") {
        return Err(format!(
            "编译期变量名写 `{}`，不要带 `LX_` 前缀（源码里统一写 `LX_{}`）",
            key.strip_prefix("LX_").unwrap_or(key),
            key.strip_prefix("LX_").unwrap_or(key)
        ));
    }
    if matches!(key, "PKG_VERSION" | "PKG_NAME" | "OS" | "ARCH" | "TARGET") {
        return Err(format!(
            "`{key}` 是编译器内置编译期变量（源码里写 `LX_{key}`），不能重复定义"
        ));
    }
    let full = format!("LX_{key}");
    if !is_identifier(key) || !is_identifier(&full) {
        return Err(format!(
            "编译期变量名 `{key}` 不合法（必须是标识符：字母/数字/单下划线、不以数字开头、不含 `__`；生成的 `{full}` 也不能含 `__`）"
        ));
    }
    Ok(())
}

/// 可由命令行 / 环境覆盖的元数据内置变量：只作用于入口包，依赖包仍取各自 `lx.toml`。
pub fn is_overridable_builtin_key(key: &str) -> bool {
    matches!(key, "PKG_VERSION" | "PKG_NAME")
}

/// 内置元数据覆盖值永远按字符串处理（如 `-D PKG_VERSION=12345` 仍是 `"12345"`）。
fn parse_builtin_override(raw: &str) -> ConstValue {
    let t = raw.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        ConstValue::Str(t[1..t.len() - 1].to_string())
    } else {
        ConstValue::Str(t.to_string())
    }
}

/// 命令行 `-D` / 环境 `LX_DEFINE_<KEY>` 的值类型推断：
/// 双引号包起来 → 字符串（保留原样）；裸 `true`/`false` → 布尔；裸整数 → `i64`；其余 → 字符串。
pub fn parse_define_value(raw: &str) -> ConstValue {
    let t = raw.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        return ConstValue::Str(t[1..t.len() - 1].to_string());
    }
    match t {
        "true" => return ConstValue::Bool(true),
        "false" => return ConstValue::Bool(false),
        _ => {}
    }
    if let Ok(n) = t.parse::<i64>() {
        return ConstValue::Int(n);
    }
    ConstValue::Str(raw.to_string())
}

/// 解析一条命令行 `-D KEY=VALUE` / `--define KEY=VALUE`。
pub fn parse_global_define(spec: &str) -> Result<(String, ConstValue), String> {
    let Some((k, v)) = spec.split_once('=') else {
        return Err(format!(
            "`-D`/`--define` 需要写成 `KEY=VALUE` 形式（如 `-D APP_NAME=Linc`）：{spec}"
        ));
    };
    let key = k.trim().to_string();
    if is_overridable_builtin_key(&key) {
        return Ok((key, parse_builtin_override(v)));
    }
    validate_const_key(&key)?;
    Ok((key, parse_define_value(v)))
}

/// 环境变量 `LX_DEFINE_<KEY>=VALUE` 提供的全局编译期变量（非法/不可覆盖内置名直接忽略，由命令行覆盖）。
/// `PKG_VERSION` / `PKG_NAME` 也允许（按字符串、只作用于入口包）。
pub fn env_defines() -> BTreeMap<String, ConstValue> {
    let mut out = BTreeMap::new();
    for (name, value) in std::env::vars() {
        let Some(key) = name.strip_prefix("LX_DEFINE_") else {
            continue;
        };
        if is_overridable_builtin_key(key) {
            out.insert(key.to_string(), parse_builtin_override(&value));
        } else if validate_const_key(key).is_ok() {
            out.insert(key.to_string(), parse_define_value(&value));
        }
    }
    out
}

/// 包清单。
#[derive(Debug, Clone, Default)]
pub struct Manifest {
    pub name: String,
    /// `[package] version`（可选）
    pub version: Option<Version>,
    /// `[package] kind`（可选；默认 Auto）
    pub kind: Kind,
    /// `[consts]`：用户自定义编译期变量（键为源码里 `LX_<KEY>` 去掉 `LX_` 的部分）
    pub consts: BTreeMap<String, ConstRule>,
    /// `[consts.<os>]`：按目标操作系统覆盖/补充的编译期变量（键名同 `[consts]`，命中目标 OS 时优先）
    pub consts_by_os: BTreeMap<String, BTreeMap<String, ConstRule>>,
    /// `[lib] path`：依赖根文件，默认 `<目录>/lib.lx`
    pub lib_path: Option<String>,
    /// `[[bin]]` 列表（可以没有）
    pub bins: Vec<Bin>,
    /// 依赖别名 -> 目录与版本要求
    pub deps: BTreeMap<String, DepSpec>,
    /// `[[ffi]]` 绑定（FFI 阶段 0；配置节名 P5 定为 ffi）
    pub ffi: Vec<crate::buildcfg::FfiEntry>,
    /// `[dev] opt_o0`：开发构建（`lx run` / `lx dev`）下用 `-O0` 编译的冷模块。
    /// 条目是模块 key 或后缀（如 `lsp`、`lxui::pdf`），按 `::` 边界匹配。
    pub dev_opt_o0: Vec<String>,
    /// `[build] opt_level`：`lx build` 生成 C 的优化级别（"0"/"1"/"2"/"3"/"s"）。
    /// 未设置时沿用默认 `-O1`；`LX_OPT_LEVEL` 环境变量优先于它。
    pub build_opt_level: Option<String>,
    /// `[bundle]`：桌面应用打包配置（opt-in；存在时 `lx build` 成功后自动按宿主 OS 打包）。
    pub bundle: Option<lx_bundle::BundleConfig>,
    /// `[hooks] post_build` / `[hooks.post_build]`：`lx build` 成功后的命令钩子。
    pub post_build: Option<PostBuildHook>,
}

impl Manifest {
    /// 依赖根文件（`[lib] path` 或默认 `<目录>/lib.lx`）。
    pub fn lib_file(&self, dir: &str) -> String {
        self.lib_path
            .clone()
            .unwrap_or_else(|| crate::paths::join(dir, "lib.lx"))
    }

    /// 按名字选 `[[bin]]`；没给名字时，只有一个才能自动选。
    pub fn select_bin(&self, want: Option<&str>) -> Result<&Bin, String> {
        match want {
            Some(name) => self.bins.iter().find(|b| b.name == name).ok_or_else(|| {
                let names: Vec<&str> = self.bins.iter().map(|b| b.name.as_str()).collect();
                if names.is_empty() {
                    format!("lx.toml 里没有 `[[bin]]`；补上一个，或直接给源文件路径")
                } else {
                    format!(
                        "lx.toml 里没有名字为 `{name}` 的 `[[bin]]`（有：{}）",
                        names.join("、")
                    )
                }
            }),
            None => match self.bins.as_slice() {
                [] => Err("lx.toml 里没有 `[[bin]]`；补上一个，或直接给源文件路径".to_string()),
                [one] => Ok(one),
                many => {
                    let names: Vec<&str> = many.iter().map(|b| b.name.as_str()).collect();
                    Err(format!(
                        "这个包有 {} 个可执行入口，用 `--bin <名字>` 选一个：{}",
                        many.len(),
                        names.join("、")
                    ))
                }
            },
        }
    }
}

impl Manifest {
    /// 依赖别名集合，供语义分析/改名器判断「这个首段是别的包」。
    pub fn dep_aliases(&self) -> Vec<String> {
        self.deps.keys().cloned().collect()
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
    pub(crate) fn new(code: &'static str, path: &str, msg: impl Into<String>) -> Self {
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
    let path = crate::paths::join(dir, "lx.toml");
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let m = parse(&text, &path, dir)?;
            validate(&m, &path, dir)?;
            Ok(m)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Manifest::default()),
        Err(e) => Err(ManifestError::new(
            "LX0278",
            &path,
            format!("无法读取 `lx.toml`：{e}"),
        )),
    }
}

/// 相对路径拼上清单目录；绝对路径原样归一。
fn join_dir(dir: &str, p: &str) -> String {
    crate::paths::join(dir, p)
}

fn parent_dir(path: &str) -> String {
    crate::paths::parent(path)
}

/// 解析清单文本。`dir` 是 `lx.toml` 所在目录，依赖的相对路径按它拼接。
pub fn parse(text: &str, path: &str, dir: &str) -> Result<Manifest, ManifestError> {
    let mut m = Manifest::default();
    let mut section = String::new();
    let mut post_build_shorthand = false;
    let mut post_build_table = false;
    for (lineno, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim().to_string();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("[[") {
            if !line.ends_with("]]") {
                return Err(ManifestError::new(
                    "LX0278",
                    path,
                    format!("第 {} 行的节头没有闭合的 `]]`：{line}", lineno + 1),
                ));
            }
            let name = line[2..line.len() - 2].trim().to_string();
            if name == "bin" {
                m.bins.push(Bin::default());
            } else if name == "ffi" {
                m.ffi.push(crate::buildcfg::FfiEntry::default());
            }
            section = format!("[[{name}]]");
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
        let raw_val = v.trim();
        let val = unquote(raw_val);
        let const_section: Option<Option<String>> = if section == "consts" {
            Some(None)
        } else if let Some(rest) = section.strip_prefix("consts.") {
            match normalize_const_os(rest) {
                Ok(os) => Some(Some(os)),
                Err(msg) => {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!("第 {} 行 {msg}", lineno + 1),
                    ));
                }
            }
        } else {
            None
        };
        if let Some(os_sel) = const_section {
            let sec_label = match &os_sel {
                None => "[consts]".to_string(),
                Some(os) => format!("[consts.{os}]"),
            };
            if let Err(msg) = validate_const_key(&key) {
                return Err(ManifestError::new(
                    "LX0278",
                    path,
                    format!("第 {} 行 `{sec_label}` {msg}", lineno + 1),
                ));
            }
            let rule = parse_const_rule(raw_val).map_err(|msg| {
                ManifestError::new(
                    "LX0278",
                    path,
                    format!("第 {} 行 `{sec_label} {key}` {msg}", lineno + 1),
                )
            })?;
            match os_sel {
                None => {
                    if m.consts.contains_key(&key) {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            format!("第 {} 行 `[consts]` 重复定义 `{key}`", lineno + 1),
                        ));
                    }
                    m.consts.insert(key, rule);
                }
                Some(os) => {
                    let map = m.consts_by_os.entry(os.clone()).or_default();
                    if map.contains_key(&key) {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            format!("第 {} 行 `[consts.{os}]` 重复定义 `{key}`", lineno + 1),
                        ));
                    }
                    map.insert(key, rule);
                }
            }
            continue;
        }
        match section.as_str() {
            "package" => {
                if key == "name" {
                    m.name = val;
                } else if key == "kind" {
                    match Kind::parse(&val) {
                        Some(k) => m.kind = k,
                        None => {
                            return Err(ManifestError::new(
                                "LX0278",
                                path,
                                format!(
                                    "第 {} 行 `kind` 只能是 \"lib\" / \"bin\" / \"lib+bin\"：{val}",
                                    lineno + 1
                                ),
                            ));
                        }
                    }
                } else if key == "version" {
                    match Version::parse(&val) {
                        Some(v) => m.version = Some(v),
                        None => {
                            return Err(ManifestError::new(
                                "LX0278",
                                path,
                                format!(
                                    "第 {} 行 `version` 不是语义化版本（要写成 `主.次.修订`，如 `0.3.1`）：{val}",
                                    lineno + 1
                                ),
                            ));
                        }
                    }
                }
            }
            "lib" => {
                if key == "path" {
                    if val.is_empty() {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            format!("第 {} 行 `[lib] path` 为空", lineno + 1),
                        ));
                    }
                    if m.lib_path.is_some() {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            "`[lib] path` 只能写一次（一个包只有一个库根）".to_string(),
                        ));
                    }
                    m.lib_path = Some(join_dir(dir, &val));
                } else {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!(
                            "第 {} 行 `[lib]` 有未知字段 `{key}`（只认 path）",
                            lineno + 1
                        ),
                    ));
                }
            }
            "[[bin]]" => {
                let Some(cur) = m.bins.last_mut() else {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!("第 {} 行的 `[[bin]]` 节头丢了", lineno + 1),
                    ));
                };
                match key.as_str() {
                    "name" => cur.name = val,
                    "path" => cur.path = join_dir(dir, &val),
                    other => {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            format!(
                                "第 {} 行 `[[bin]]` 有未知字段 `{other}`（只认 name / path）",
                                lineno + 1
                            ),
                        ));
                    }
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
                // 三种写法：
                // `json = "../json"`、`json = { path = "../json", version = "^0.3" }`
                // 或 `json = { git = "https://…", branch = "main" }`
                let raw = v.trim();
                let mut path_val: Option<String> = None;
                let mut git_val: Option<String> = None;
                let mut lxpkg_val: Option<String> = None;
                let mut req_val: Option<String> = None;
                let mut rev_val: Option<String> = None;
                let mut branch_val: Option<String> = None;
                let mut tag_val: Option<String> = None;
                if raw.starts_with('{') {
                    let Some(fields) = parse_inline_table(raw) else {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            format!("第 {} 行的依赖表写坏了：{raw}", lineno + 1),
                        ));
                    };
                    for (k, val) in fields {
                        match k.as_str() {
                            "path" => path_val = Some(val),
                            "git" => git_val = Some(val),
                            "lxpkg" => lxpkg_val = Some(val),
                            "version" => req_val = Some(val),
                            "rev" => rev_val = Some(val),
                            "branch" => branch_val = Some(val),
                            "tag" => tag_val = Some(val),
                            other => {
                                return Err(ManifestError::new(
                                    "LX0278",
                                    path,
                                    format!(
                                        "第 {} 行的依赖 `{key}` 有未知字段 `{other}`（只认 path / git / lxpkg / version / rev / branch / tag）",
                                        lineno + 1
                                    ),
                                ));
                            }
                        }
                    }
                } else {
                    path_val = Some(unquote(raw));
                }
                let source_count = [path_val.is_some(), git_val.is_some(), lxpkg_val.is_some()]
                    .iter()
                    .filter(|b| **b)
                    .count();
                if source_count > 1 {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!(
                            "第 {} 行依赖 `{key}` 同时写了多种来源（path / git / lxpkg 只能选一种）",
                            lineno + 1
                        ),
                    ));
                }
                let source = if let Some(url) = git_val {
                    if url.is_empty() {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            format!("依赖 `{key}` 的 `git` 没有写 URL"),
                        ));
                    }
                    let refs = [&rev_val, &branch_val, &tag_val]
                        .iter()
                        .filter(|v| v.is_some())
                        .count();
                    if refs > 1 {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            format!(
                                "第 {} 行依赖 `{key}` 的 `rev` / `branch` / `tag` 至多写一个",
                                lineno + 1
                            ),
                        ));
                    }
                    for (name, val) in [
                        ("rev", &rev_val),
                        ("branch", &branch_val),
                        ("tag", &tag_val),
                    ] {
                        if let Some(v) = val
                            && v.is_empty()
                        {
                            return Err(ManifestError::new(
                                "LX0278",
                                path,
                                format!("第 {} 行依赖 `{key}` 的 `{name}` 为空", lineno + 1),
                            ));
                        }
                    }
                    DepSource::Git(GitSpec {
                        url,
                        rev: rev_val,
                        branch: branch_val,
                        tag: tag_val,
                    })
                } else if let Some(p) = path_val {
                    if p.is_empty() {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            format!("依赖 `{key}` 没有写路径"),
                        ));
                    }
                    let full = crate::paths::join(dir, &p);
                    DepSource::Path(normalize(&full))
                } else if let Some(p) = lxpkg_val {
                    if p.is_empty() {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            format!("依赖 `{key}` 的 `lxpkg` 没有写路径"),
                        ));
                    }
                    let full = crate::paths::join(dir, &p);
                    DepSource::LxPkg(normalize(&full))
                } else {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!(
                            "第 {} 行依赖 `{key}` 的表里没有来源（依赖只能是 path / git / lxpkg）",
                            lineno + 1
                        ),
                    ));
                };
                let req = match &req_val {
                    Some(t) => match Req::parse(t) {
                        Some(r) => Some(r),
                        None => {
                            return Err(ManifestError::new(
                                "LX0278",
                                path,
                                format!("第 {} 行 `version` 版本要求写错了：{t}", lineno + 1),
                            ));
                        }
                    },
                    None => None,
                };
                m.deps.insert(key, DepSpec { source, req });
            }
            // 开发构建优化：`[dev] opt_o0 = ["lsp", "lxui::pdf"]`，只影响开发构建的
            // 冷模块 C 编译优化级别；生产/发布构建与测试默认契约不受影响。
            "dev" => {
                if key == "opt_o0" {
                    let arr = parse_array(v.trim()).ok_or_else(|| {
                        ManifestError::new(
                            "LX0278",
                            path,
                            format!(
                                "第 {} 行 `opt_o0` 必须是字符串数组，如 `[\"lsp\", \"lxui::pdf\"]`：{v}",
                                lineno + 1
                            ),
                        )
                    })?;
                    m.dev_opt_o0 = arr;
                } else {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!(
                            "第 {} 行 `[dev]` 有未知字段 `{key}`（只认 opt_o0）",
                            lineno + 1
                        ),
                    ));
                }
            }
            // 生产构建优化：`[build] opt_level = "2"`，只影响 `lx build` 的生成 C 优化级别；
            // `lx run`/`lx dev` 开发构建与测试保持默认契约，`LX_OPT_LEVEL` 环境变量始终优先。
            "build" => {
                if key == "opt_level" {
                    if !matches!(val.as_str(), "0" | "1" | "2" | "3" | "s") {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            format!(
                                "第 {} 行 `[build] opt_level` 只能是 \"0\" / \"1\" / \"2\" / \"3\" / \"s\"：{val}",
                                lineno + 1
                            ),
                        ));
                    }
                    m.build_opt_level = Some(val);
                } else {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!(
                            "第 {} 行 `[build]` 有未知字段 `{key}`（只认 opt_level）",
                            lineno + 1
                        ),
                    ));
                }
            }
            // FFI 阶段 0：`[[ffi]]` / `[ffi.build]` / `[ffi.build.target."cfg(...)"]`。
            // 解析失败用 LX0280（ffi 配置专用），不污染既有的 LX0278 语义。
            s if s == "[[ffi]]" || s.starts_with("ffi.") || s == "ffi" => {
                let Some(e) = m.ffi.last_mut() else {
                    return Err(ManifestError::new(
                        "LX0280",
                        path,
                        format!("第 {} 行 `{section}` 出现在任何 `[[ffi]]` 之前", lineno + 1),
                    ));
                };
                let is_target = section.contains(".target.");
                if key == "source" && !is_target {
                    e.source = Some(join_dir(dir, &val));
                } else if key == "cflags" || key == "ldflags" {
                    let arr = parse_array(v.trim()).ok_or_else(|| {
                        ManifestError::new(
                            "LX0280",
                            path,
                            format!(
                                "第 {} 行 `{key}` 必须是字符串数组，如 `[\"-Wall\", \"-O2\"]`：{v}",
                                lineno + 1
                            ),
                        )
                    })?;
                    if is_target {
                        // 从节名里抠出 cfg 谓词：`ffi.build.target."cfg(...)"`。
                        let pred = extract_cfg_pred(&section).ok_or_else(|| {
                            ManifestError::new(
                                "LX0280",
                                path,
                                format!("第 {} 行 target 节名缺 cfg 谓词：{section}", lineno + 1),
                            )
                        })?;
                        let slot = match e.targets.iter().position(|(p, _, _)| p == &pred) {
                            Some(i) => i,
                            None => {
                                e.targets.push((pred.clone(), Vec::new(), Vec::new()));
                                e.targets.len() - 1
                            }
                        };
                        if key == "cflags" {
                            e.targets[slot].1 = arr;
                        } else {
                            e.targets[slot].2 = arr;
                        }
                    } else if key == "cflags" {
                        e.cflags = arr;
                    } else {
                        e.ldflags = arr;
                    }
                } else {
                    return Err(ManifestError::new(
                        "LX0280",
                        path,
                        format!(
                            "第 {} 行 `{section}` 的字段 `{key}` 不认识（只认 source / cflags / ldflags）",
                            lineno + 1
                        ),
                    ));
                }
            }
            // 桌面应用打包配置：`[bundle]` 及平台子节。
            // 未知字段/类型错误统一报 LX0410（bundle 配置专用）。
            sec if sec == "bundle" || sec.starts_with("bundle.") => {
                let b = m
                    .bundle
                    .get_or_insert_with(lx_bundle::BundleConfig::default);
                let bad = |lineno: usize, msg: String| {
                    ManifestError::new("LX0410", path, format!("第 {} 行 {msg}", lineno + 1))
                };
                let val_raw = val.clone();
                match sec {
                    "bundle" => match key.as_str() {
                        "name" => b.name = val_raw,
                        "identifier" => b.identifier = val_raw,
                        "icon" => {
                            b.icon = (!val_raw.is_empty()).then(|| join_dir(dir, &val_raw));
                        }
                        "resources" => {
                            let arr = parse_array(v.trim()).ok_or_else(|| {
                                bad(lineno, format!("`[bundle] resources` 必须是字符串数组，如 `[\"assets\"]`：{v}"))
                            })?;
                            b.resources = arr.iter().map(|s| join_dir(dir, s)).collect();
                        }
                        "description" => b.description = val_raw,
                        "publisher" => b.publisher = val_raw,
                        "out_dir" => {
                            if val_raw.trim().is_empty() {
                                return Err(bad(lineno, "`[bundle] out_dir` 不能为空".to_string()));
                            }
                            b.out_dir = join_dir(dir, &val_raw);
                        }
                        other => {
                            return Err(bad(
                                lineno,
                                format!(
                                    "`[bundle]` 有未知字段 `{other}`（只认 name / identifier / icon / resources / description / publisher / out_dir）"
                                ),
                            ));
                        }
                    },
                    "bundle.macos" => match key.as_str() {
                        "icon" => {
                            b.macos.icon = (!val_raw.is_empty()).then(|| join_dir(dir, &val_raw));
                        }
                        "category" => b.macos.category = Some(val_raw),
                        "minimum_system_version" => {
                            b.macos.minimum_system_version = Some(val_raw);
                        }
                        "sign" => b.macos.sign = Some(val_raw),
                        other => {
                            return Err(bad(
                                lineno,
                                format!(
                                    "`[bundle.macos]` 有未知字段 `{other}`（只认 icon / category / minimum_system_version / sign）"
                                ),
                            ));
                        }
                    },
                    "bundle.windows" => match key.as_str() {
                        "icon" => {
                            b.windows.icon = (!val_raw.is_empty()).then(|| join_dir(dir, &val_raw));
                        }
                        "desktop_shortcut" => {
                            b.windows.desktop_shortcut = parse_bool(v.trim()).ok_or_else(|| {
                                bad(lineno, format!("`[bundle.windows] desktop_shortcut` 只能是 true / false：{v}"))
                            })?;
                        }
                        other => {
                            return Err(bad(
                                lineno,
                                format!(
                                    "`[bundle.windows]` 有未知字段 `{other}`（只认 icon / desktop_shortcut）"
                                ),
                            ));
                        }
                    },
                    "bundle.linux" => match key.as_str() {
                        "icon" => {
                            b.linux.icon = (!val_raw.is_empty()).then(|| join_dir(dir, &val_raw));
                        }
                        "categories" => {
                            b.linux.categories = parse_array(v.trim()).ok_or_else(|| {
                                bad(
                                    lineno,
                                    format!("`[bundle.linux] categories` 必须是字符串数组：{v}"),
                                )
                            })?;
                        }
                        other => {
                            return Err(bad(
                                lineno,
                                format!(
                                    "`[bundle.linux]` 有未知字段 `{other}`（只认 icon / categories）"
                                ),
                            ));
                        }
                    },
                    other => {
                        return Err(bad(lineno, format!("不支持的 bundle 子节 `[{other}]`")));
                    }
                }
            }
            // 构建完成钩子：`[hooks] post_build = [...]` 简写或
            // `[hooks.post_build] default/macos/windows/linux = [...]` 平台分派表。
            "hooks" => match key.as_str() {
                "post_build" => {
                    if post_build_table {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            "`[hooks] post_build` 不能与 `[hooks.post_build]` 同时使用".to_string(),
                        ));
                    }
                    if post_build_shorthand {
                        return Err(ManifestError::new(
                            "LX0278",
                            path,
                            "`[hooks] post_build` 只能写一次".to_string(),
                        ));
                    }
                    let arr = parse_hook_command(v.trim()).ok_or_else(|| {
                        ManifestError::new(
                            "LX0278",
                            path,
                            format!(
                                "第 {} 行 `[hooks] post_build` 必须是非空字符串数组（命令 argv），如 `[\"./scripts/post.sh\"]`：{v}",
                                lineno + 1
                            ),
                        )
                    })?;
                    let hook = m.post_build.get_or_insert_with(PostBuildHook::default);
                    hook.default = Some(arr);
                    post_build_shorthand = true;
                }
                other => {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!(
                            "第 {} 行 `[hooks]` 有未知字段 `{other}`（只认 post_build）",
                            lineno + 1
                        ),
                    ));
                }
            },
            "hooks.post_build" => {
                if post_build_shorthand {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        "`[hooks.post_build]` 不能与 `[hooks] post_build` 同时使用".to_string(),
                    ));
                }
                if !matches!(key.as_str(), "default" | "macos" | "windows" | "linux") {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!(
                            "第 {} 行 `[hooks.post_build]` 有未知字段 `{key}`（只认 default / macos / windows / linux）",
                            lineno + 1
                        ),
                    ));
                }
                let arr = parse_hook_command(v.trim()).ok_or_else(|| {
                    ManifestError::new(
                        "LX0278",
                        path,
                        format!(
                            "第 {} 行 `[hooks.post_build] {key}` 必须是非空字符串数组（命令 argv），如 `[\"./scripts/install.sh\"]`：{v}",
                            lineno + 1
                        ),
                    )
                })?;
                let hook = m.post_build.get_or_insert_with(PostBuildHook::default);
                let slot = match key.as_str() {
                    "default" => &mut hook.default,
                    "macos" => &mut hook.macos,
                    "windows" => &mut hook.windows,
                    _ => &mut hook.linux,
                };
                if slot.is_some() {
                    return Err(ManifestError::new(
                        "LX0278",
                        path,
                        format!("第 {} 行 `[hooks.post_build] {key}` 重复配置", lineno + 1),
                    ));
                }
                *slot = Some(arr);
                post_build_table = true;
            }
            sec if sec.starts_with("hooks.") => {
                return Err(ManifestError::new(
                    "LX0278",
                    path,
                    format!(
                        "不支持的 hooks 子节 `[{sec}]`（只支持 `[hooks] post_build` 或 `[hooks.post_build]` 平台表）"
                    ),
                ));
            }
            _ => {}
        }
    }
    // [bundle] 默认值依赖 [package]（可能写在 bundle 之后），统一在循环结束后补齐。
    if let Some(b) = m.bundle.as_mut() {
        if b.name.trim().is_empty() {
            b.name = m.name.clone();
        }
        if b.identifier.trim().is_empty() {
            b.identifier = format!("dev.lx.{}", m.name);
        }
        if b.out_dir.trim().is_empty() {
            b.out_dir = join_dir(dir, "dist");
        }
        if b.linux.categories.is_empty() {
            b.linux.categories = vec!["Development".to_string()];
        }
    }
    Ok(m)
}

/// 清单与磁盘的一致性：`kind` 的声明、`[[bin]]` 的指向与名字。
///
/// 只校验**写出来的**声明：没写 `kind`（Auto）的老包不受影响。
fn validate(m: &Manifest, path: &str, dir: &str) -> Result<(), ManifestError> {
    let exists = |p: &str| std::path::Path::new(p).is_file();

    if let Some(lp) = &m.lib_path {
        if !exists(lp) {
            return Err(ManifestError::new(
                "LX0294",
                path,
                format!("`[lib] path` 指向的文件不存在：{lp}"),
            ));
        }
    }
    if m.kind.want_lib() {
        let lib = m.lib_file(dir);
        if !exists(&lib) {
            return Err(ManifestError::new(
                "LX0294",
                path,
                format!(
                    "声明了 `kind = \"{}\"`，但没有库根 `{lib}`；库包必须有 `lib.lx`（或用 `[lib] path` 指到别处）",
                    m.kind.name()
                ),
            ));
        }
    }
    if m.kind.want_bin() && m.bins.is_empty() {
        return Err(ManifestError::new(
            "LX0294",
            path,
            format!(
                "声明了 `kind = \"{}\"`，但没有 `[[bin]]`；写下入口，如 `[[bin]]` + `name = \"{}\"` + `path = \"main.lx\"`",
                m.kind.name(),
                m.name
            ),
        ));
    }
    if m.kind == Kind::Lib && !m.bins.is_empty() {
        return Err(ManifestError::new(
            "LX0294",
            path,
            "`kind = \"lib\"` 与 `[[bin]]` 冲突；既当库又能跑请写 `kind = \"lib+bin\"`".to_string(),
        ));
    }

    let mut seen: Vec<&str> = Vec::new();
    for b in &m.bins {
        if b.name.is_empty() {
            return Err(ManifestError::new(
                "LX0278",
                path,
                format!("`[[bin]]` 少了 `name`（入口文件 `{}`）", b.path),
            ));
        }
        if !is_identifier(&b.name) {
            return Err(ManifestError::new(
                "LX0278",
                path,
                format!(
                    "`[[bin]]` 的名字 `{}` 不是合法标识符（字母/数字/单下划线，不能以数字开头、不能含 `__`）",
                    b.name
                ),
            ));
        }
        if seen.contains(&b.name.as_str()) {
            return Err(ManifestError::new(
                "LX0278",
                path,
                format!("`[[bin]]` 的名字 `{}` 重复了", b.name),
            ));
        }
        seen.push(&b.name);
        if b.path.is_empty() {
            return Err(ManifestError::new(
                "LX0278",
                path,
                format!("`[[bin]] \"{}\"` 少了 `path`", b.name),
            ));
        }
        if !exists(&b.path) {
            return Err(ManifestError::new(
                "LX0294",
                path,
                format!("`[[bin]] \"{}\"` 的入口文件不存在：{}", b.name, b.path),
            ));
        }
    }
    if let Some(b) = &m.bundle {
        if m.version.is_none() {
            return Err(ManifestError::new(
                "LX0410",
                path,
                "启用 `[bundle]` 时 `[package] version` 必填（用于产物名与安装器版本号）",
            ));
        }
        if b.name.trim().is_empty()
            || b.name.contains('/')
            || b.name.contains('\\')
            || b.identifier.trim().is_empty()
            || b.identifier
                .chars()
                .any(|c| !(c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_'))
        {
            return Err(ManifestError::new(
                "LX0410",
                path,
                format!(
                    "`[bundle]` 配置无效：name=`{}`，identifier=`{}`（name 不能含路径分隔符，identifier 只能含 ASCII 字母/数字/./-/_）",
                    b.name, b.identifier
                ),
            ));
        }
    }
    Ok(())
}

/// 归一化 `[consts.<os>]` 小节名（与 `Target::parse` 同一套别名：darwin/osx→macos，win/win32→windows）。
fn normalize_const_os(raw: &str) -> Result<String, String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty()
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!(
            "`[consts.{raw}]` 的系统名不合法（只写单层 `[consts.<系统>]`，如 macos / linux / windows）"
        ));
    }
    Ok(match s.as_str() {
        "darwin" | "osx" => "macos".to_string(),
        "win" | "win32" => "windows".to_string(),
        _ => s,
    })
}

/// 解析 `[consts]` 一行的值：字面量（字符串 / 整数 / 布尔）或规则表。
fn parse_const_rule(raw: &str) -> Result<ConstRule, String> {
    let t = raw.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        return Ok(ConstRule::Literal(ConstValue::Str(unquote(t))));
    }
    if let Some(b) = parse_bool(t) {
        return Ok(ConstRule::Literal(ConstValue::Bool(b)));
    }
    if let Ok(n) = t.parse::<i64>() {
        return Ok(ConstRule::Literal(ConstValue::Int(n)));
    }
    if t.starts_with('{') && t.ends_with('}') {
        let fields = parse_raw_inline_table(t).ok_or_else(|| format!("规则表写坏了：{t}"))?;
        let mut env: Option<String> = None;
        let mut git: Option<bool> = None;
        let mut date: Option<bool> = None;
        let mut pkg: Option<PkgField> = None;
        let mut default: Option<String> = None;
        for (k, raw_v) in fields {
            let quoted = raw_v.len() >= 2 && raw_v.starts_with('"') && raw_v.ends_with('"');
            let v = unquote(&raw_v);
            match k.as_str() {
                "env" => {
                    if !quoted || v.is_empty() {
                        return Err(format!(
                            "规则 `env` 必须写非空环境变量名，如 `env = \"CHANNEL\"`：{raw_v}"
                        ));
                    }
                    env = Some(v);
                }
                "git" => {
                    git = Some(match v.as_str() {
                        "short" => true,
                        "rev" => false,
                        _ => {
                            return Err(format!(
                                "规则 `git` 只支持 \"short\"（短提交号）或 \"rev\"（完整提交号）：{v}"
                            ));
                        }
                    });
                }
                "date" => {
                    date = Some(match v.as_str() {
                        "utc" => false,
                        "unix" => true,
                        _ => {
                            return Err(format!(
                                "规则 `date` 只支持 \"utc\"（YYYY-MM-DD）或 \"unix\"（Unix 秒）：{v}"
                            ));
                        }
                    });
                }
                "pkg" => {
                    pkg = Some(match v.as_str() {
                        "name" => PkgField::Name,
                        "version" => PkgField::Version,
                        _ => {
                            return Err(format!("规则 `pkg` 只支持 \"name\" 或 \"version\"：{v}"));
                        }
                    });
                }
                "default" => {
                    if !quoted {
                        return Err(format!("规则 `default` 必须是字符串（带双引号）：{raw_v}"));
                    }
                    default = Some(v);
                }
                other => {
                    return Err(format!(
                        "规则表有未知字段 `{other}`（只认 env / git / date / pkg / default）"
                    ));
                }
            }
        }
        let kinds = [env.is_some(), git.is_some(), date.is_some(), pkg.is_some()]
            .iter()
            .filter(|b| **b)
            .count();
        if kinds != 1 {
            return Err(
                "规则表必须且只能写一个规则（env / git / date / pkg 选一个），如 `{ env = \"CHANNEL\" }`"
                    .to_string(),
            );
        }
        if default.is_some() && env.is_none() && git.is_none() {
            return Err("规则 `default` 只支持 `env` 和 `git`".to_string());
        }
        if let Some(var) = env {
            return Ok(ConstRule::Env { var, default });
        }
        if let Some(short) = git {
            return Ok(ConstRule::Git { short, default });
        }
        if let Some(unix) = date {
            return Ok(ConstRule::Date { unix });
        }
        return Ok(ConstRule::Pkg {
            field: pkg.expect("kinds==1 保证有规则"),
        });
    }
    Err(format!(
        "的值必须是字符串、整数、布尔，或规则表 `{{ env = \"VAR\" }}` / `{{ git = \"short\" }}` / `{{ date = \"utc\" }}` / `{{ pkg = \"version\" }}`：{t}"
    ))
}

/// 与 [`parse_inline_table`] 相同，但保留值的原始文本（区分 `"42"` 与 `42`）。
fn parse_raw_inline_table(text: &str) -> Option<Vec<(String, String)>> {
    let t = text.trim();
    let inner = t.strip_prefix('{')?.strip_suffix('}')?;
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut in_str = false;
    let mut escaped = false;
    for ch in inner.chars() {
        match ch {
            '\\' if in_str && !escaped => {
                escaped = true;
                buf.push(ch);
            }
            '"' if !escaped => {
                in_str = !in_str;
                buf.push(ch);
                escaped = false;
            }
            ',' if !in_str => {
                if let Some(pair) = raw_inline_pair(&buf) {
                    out.push(pair);
                }
                buf.clear();
            }
            _ => {
                escaped = false;
                buf.push(ch);
            }
        }
    }
    if in_str {
        return None;
    }
    if !buf.trim().is_empty() {
        out.push(raw_inline_pair(&buf)?);
    }
    Some(out)
}

fn raw_inline_pair(text: &str) -> Option<(String, String)> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    let (k, v) = t.split_once('=')?;
    Some((unquote(k.trim()), v.trim().to_string()))
}

/// `{ path = "../json", version = "^0.3" }` → `[(路径, 值), …]`
fn parse_inline_table(text: &str) -> Option<Vec<(String, String)>> {
    let t = text.trim();
    let inner = t.strip_prefix('{')?.strip_suffix('}')?;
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
                if let Some(pair) = inline_pair(&buf) {
                    out.push(pair);
                }
                buf.clear();
            }
            _ => buf.push(ch),
        }
    }
    if let Some(pair) = inline_pair(&buf) {
        out.push(pair);
    }
    Some(out)
}

fn inline_pair(text: &str) -> Option<(String, String)> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    let (k, v) = t.split_once('=')?;
    Some((unquote(k.trim()), unquote(v.trim())))
}

/// `post_build` 的命令：必须是非空字符串数组（argv，不做 shell 拆分）。
fn parse_hook_command(text: &str) -> Option<Vec<String>> {
    let arr = parse_array(text)?;
    (!arr.is_empty()).then_some(arr)
}

/// 解析字符串数组字面量 `["a", "b"]` → `["a", "b"]`。空数组合法。
/// 只接受字符串元素；非数组或非字符串返回 None（调用方报 LX0280）。
fn parse_array(text: &str) -> Option<Vec<String>> {
    let t = text.trim();
    let inner = t.strip_prefix('[')?.strip_suffix(']')?;
    if inner.trim().is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut in_str = false;
    let mut escaped = false;
    for ch in inner.chars() {
        match ch {
            '\\' if in_str && !escaped => {
                escaped = true;
                buf.push(ch);
            }
            '"' if !escaped => {
                in_str = !in_str;
                buf.push(ch);
            }
            ',' if !in_str => {
                out.push(unquote(buf.trim()));
                buf.clear();
            }
            _ => {
                escaped = false;
                buf.push(ch);
            }
        }
    }
    if !in_str && !buf.trim().is_empty() {
        out.push(unquote(buf.trim()));
    }
    if in_str {
        return None;
    }
    // 逐项确认原本是带引号的字符串（unquote 会把裸词也剥出来，这里要拒绝）
    if out.iter().any(|s| s.is_empty()) {
        return None;
    }
    Some(out)
}

/// 解析 TOML 布尔字面量（只接受裸 `true`/`false`）。
fn parse_bool(text: &str) -> Option<bool> {
    match text.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// 从 `[ffi.build.target."cfg(os=macos)"]` 里抠出 `cfg(os=macos)`。
fn extract_cfg_pred(section: &str) -> Option<String> {
    let i = section.find(".target.")? + ".target.".len();
    let rest = section[i..].trim();
    Some(unquote(rest))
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

/// 包名是否可用作标识符（`lx new` 与清单校验共用）
pub fn is_valid_package_name(s: &str) -> bool {
    is_identifier(s)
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

/// git 依赖解析后钉住的来源与 commit（锁文件用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitResolved {
    pub url: String,
    pub rev: Option<String>,
    pub branch: Option<String>,
    pub tag: Option<String>,
    pub commit: String,
}

/// 依赖图里的一个包实例。
///
/// 同一目录被两个不同别名引入时会各占一个节点（前缀不同、生成的 C 符号也不同），
/// 与 Cargo 允许同一 crate 以多个名字出现一致。
#[derive(Debug, Clone)]
pub struct PkgNode {
    /// 合并源码里的键前缀（入口包为空）
    pub prefix: Vec<String>,
    /// 包目录（`lx.toml` 所在目录；git 依赖是缓存里的 checkout 目录）
    pub dir: String,
    /// 库根文件：本包 `[lib] path`，没写就是 `<目录>/lib.lx`。入口包留空（入口文件自己就是根）
    pub lib: String,
    /// 依赖别名 → 节点下标
    pub deps: BTreeMap<String, usize>,
    /// 本包声明了、但别的包才有声明的别名（`LX0290` 提示用）
    pub foreign: Vec<String>,
    /// `[package] name`（锁文件用；没写就退回前缀最后一段）
    pub name: String,
    /// `[package] version`
    pub version: Option<Version>,
    /// `[consts]` 编译期变量规则（引用时才求值）
    pub consts: BTreeMap<String, ConstRule>,
    /// `[consts.<os>]` 按目标 OS 覆盖/补充的规则（命中目标 OS 时优先于 `consts`）
    pub consts_by_os: BTreeMap<String, BTreeMap<String, ConstRule>>,
    /// 父包对本包提出的版本要求（原文）
    pub req: Option<String>,
    /// 父节点（入口包为 `None`），环检测与报错定位用
    pub parent: Option<usize>,
    /// git 依赖的锁定信息；本地路径依赖为 `None`
    pub git: Option<GitResolved>,
    /// `.lxpkg` 预编译依赖信息；普通路径/git 依赖为 `None`
    pub prebuilt: Option<crate::lxpkg::PrebuiltPkg>,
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
    /// 全局编译期变量（命令行 `-D` 覆盖环境 `LX_DEFINE_<KEY>`）：对所有包生效，
    /// 优先于各包 `[consts]` 里同名条目；内置变量不可覆盖。
    pub global_defs: BTreeMap<String, ConstValue>,
    /// 编译目标（`--target` > `LX_TARGET` > 宿主）；决定内置 `LX_OS`/`LX_ARCH`/`LX_TARGET`
    /// 以及清单 `[consts.<os>]` 选哪一节。
    pub target: Target,
}

impl PackageGraph {
    pub fn root(&self) -> &PkgNode {
        &self.pkgs[0]
    }

    /// 把命令行 `-D KEY=VALUE` 解析出的定义并入全局定义（覆盖同名环境定义与清单 `[consts]`）。
    pub fn apply_global_defines(&mut self, defs: &[(String, ConstValue)]) {
        for (k, v) in defs {
            self.global_defs.insert(k.clone(), v.clone());
        }
    }

    /// 显式指定编译目标（`--target` / `LX_TARGET`），需在模块展开前调用。
    pub fn set_target(&mut self, target: Target) {
        self.target = target;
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
        lib: format!("{root_dir}/lib.lx"),
        deps: BTreeMap::new(),
        foreign: Vec::new(),
        name: String::new(),
        version: None,
        consts: BTreeMap::new(),
        consts_by_os: BTreeMap::new(),
        req: None,
        parent: None,
        git: None,
        prebuilt: None,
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
            lib: crate::paths::join(dir, "lib.lx"),
            deps: BTreeMap::new(),
            foreign: Vec::new(),
            name: String::new(),
            version: None,
            consts: BTreeMap::new(),
            consts_by_os: BTreeMap::new(),
            req: None,
            parent: Some(parent),
            git: None,
            prebuilt: None,
        });
        g.pkgs[parent].deps.insert(alias, idx);
        g.prefixes.push(prefix.to_string());
    }
    let all: Vec<String> = g.pkgs.iter().flat_map(|p| p.deps.keys().cloned()).collect();
    for i in 0..g.pkgs.len() {
        let own = g.pkgs[i].alias_list();
        g.pkgs[i].foreign = all.iter().filter(|a| !own.contains(a)).cloned().collect();
    }
    g
}

/// 依赖嵌套深度上限（同时防住异常深的链路）。
const MAX_PKG_DEPTH: usize = 16;

/// 从入口文件出发，递归读取每个包自己的 `lx.toml`，建出整棵依赖图。
///
/// 这是 `locked = false` 的便捷入口：`lx check` / `lx test` / LSP 只读锁文件钉住
/// git commit，不改写 `lx.lock`。`lx build --locked` 用 [`load_graph_with`]。
pub fn load_graph(entry_path: &str) -> Result<PackageGraph, ManifestError> {
    load_graph_with(entry_path, false)
}

/// 同 [`load_graph`]；`locked` 为真时要求每个 git 依赖都能在 `lx.lock` 里找到
/// 匹配条目，找不到直接报 `LX0293`，不做解析/拉取。
pub fn load_graph_with(entry_path: &str, locked: bool) -> Result<PackageGraph, ManifestError> {
    let dir = parent_dir(entry_path);
    let lock_path = crate::paths::join(&dir, "lx.lock");
    let locked_entries = crate::lockfile::read(&lock_path);
    let mut g = PackageGraph::default();
    g.global_defs = env_defines();
    g.target = Target::resolve(None);
    g.pkgs.push(PkgNode {
        prefix: Vec::new(),
        dir,
        lib: String::new(),
        deps: BTreeMap::new(),
        foreign: Vec::new(),
        name: String::new(),
        version: None,
        consts: BTreeMap::new(),
        consts_by_os: BTreeMap::new(),
        req: None,
        parent: None,
        git: None,
        prebuilt: None,
    });
    let mut i = 0;
    while i < g.pkgs.len() {
        let pkg_dir = g.pkgs[i].dir.clone();
        let manifest_path = crate::paths::join(&pkg_dir, "lx.toml");
        let man = load_dir(&pkg_dir)?;
        if g.pkgs[i].name.is_empty() {
            g.pkgs[i].name = man.name.clone();
        }
        g.pkgs[i].version = man.version;
        g.pkgs[i].consts = man.consts.clone();
        g.pkgs[i].consts_by_os = man.consts_by_os.clone();
        if i > 0 {
            g.pkgs[i].lib = man.lib_file(&pkg_dir);
        }
        let mut resolved: BTreeMap<String, usize> = BTreeMap::new();
        for (alias, spec) in &man.deps {
            let (dep_dir, git, prebuilt) = match &spec.source {
                DepSource::Path(p) => (p.clone(), None, None),
                DepSource::LxPkg(archive) => {
                    let ex = crate::lxpkg::extract(archive)?;
                    if ex.meta.name != *alias {
                        return Err(ManifestError::new(
                            "LX0402",
                            archive,
                            format!(
                                "预编译包依赖别名 `{alias}` 必须等于包名 `{}`（MVP 直接复用现有符号命名，暂不支持符号重映射）",
                                ex.meta.name
                            ),
                        ));
                    }
                    let pb = crate::lxpkg::PrebuiltPkg {
                        archive: archive.clone(),
                        hash: ex.hash,
                        target: ex.meta.target.clone(),
                        objects: ex.objects,
                    };
                    (ex.dir, None, Some(pb))
                }
                DepSource::Git(gs) => {
                    let (commit, checkout) = resolve_git_dep(
                        alias,
                        gs,
                        &locked_entries,
                        locked,
                        &lock_path,
                        &manifest_path,
                    )?;
                    (
                        checkout,
                        Some(GitResolved {
                            url: gs.url.clone(),
                            rev: gs.rev.clone(),
                            branch: gs.branch.clone(),
                            tag: gs.tag.clone(),
                            commit,
                        }),
                        None,
                    )
                }
            };
            let dep_dir = &dep_dir;
            // 环：沿父链找同一个目录
            let mut cur = Some(i);
            let mut chain: Vec<String> = vec![alias.clone()];
            while let Some(n) = cur {
                if g.pkgs[n].dir == *dep_dir {
                    chain.reverse();
                    return Err(ManifestError::new(
                        "LX0291",
                        &crate::paths::join(&g.pkgs[n].dir, "lx.toml"),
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
                    &crate::paths::join(&g.pkgs[i].dir, "lx.toml"),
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
                lib: String::new(),
                deps: BTreeMap::new(),
                foreign: Vec::new(),
                name: String::new(),
                version: None,
                consts: BTreeMap::new(),
                consts_by_os: BTreeMap::new(),
                req: spec.req.as_ref().map(|r| r.text.clone()),
                parent: Some(i),
                git,
                prebuilt,
            });
            resolved.insert(alias.clone(), idx);
        }
        g.pkgs[i].deps = resolved;
        i += 1;
    }
    // 版本要求：每条 `version = "…"` 都要被实际版本满足
    for i in 1..g.pkgs.len() {
        let Some(req_text) = g.pkgs[i].req.clone() else {
            continue;
        };
        let Some(req) = Req::parse(&req_text) else {
            continue;
        };
        let alias = g.pkgs[i].prefix.last().cloned().unwrap_or_default();
        let path = crate::paths::join(&g.pkgs[i].dir, "lx.toml");
        match g.pkgs[i].version {
            Some(v) if req.matches(&v) => {}
            Some(v) => {
                return Err(ManifestError::new(
                    "LX0292",
                    &path,
                    format!(
                        "版本不满足：依赖 `{alias}` 要求 `{req_text}`，但它的 `[package] version` 是 `{v}`"
                    ),
                ));
            }
            None => {
                return Err(ManifestError::new(
                    "LX0292",
                    &path,
                    format!(
                        "版本不满足：依赖 `{alias}` 写了版本要求 `{req_text}`，但它自己没有写 `[package] version`"
                    ),
                ));
            }
        }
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
        g.pkgs[i].foreign = all.iter().filter(|a| !own.contains(a)).cloned().collect();
    }
    Ok(g)
}

/// 解析一条 git 依赖的 commit：优先沿用 `lx.lock` 里匹配 `(git, rev/branch/tag)` 的条目；
/// `locked` 下必须命中，否则报 `LX0293`。
fn resolve_git_dep(
    alias: &str,
    gs: &GitSpec,
    entries: &[crate::lockfile::LockEntry],
    locked: bool,
    lock_path: &str,
    manifest_path: &str,
) -> Result<(String, String), ManifestError> {
    let pinned = crate::lockfile::find_git_commit(entries, gs);
    if locked {
        let commit = pinned.ok_or_else(|| {
            ManifestError::new(
                "LX0293",
                lock_path,
                format!(
                    "`--locked` 下 lx.lock 里没有 git 依赖 `{alias}`（{}）的锁定提交{}；去掉 `--locked` 先构建一次更新锁文件",
                    gs.url,
                    ref_description(gs)
                ),
            )
        })?;
        let dir = crate::gitdep::materialize(&gs.url, &commit)
            .map_err(|msg| ManifestError::new("LX0300", manifest_path, msg))?;
        return Ok((commit, dir));
    }
    if let Some(commit) = pinned
        && let Ok(dir) = crate::gitdep::materialize(&gs.url, &commit)
    {
        // 锁定 commit 仍可物化就直接沿用（离线/可复现）；缓存被清且上游也找不到时再重新解析
        return Ok((commit, dir));
    }
    crate::gitdep::resolve(gs).map_err(|msg| ManifestError::new("LX0300", manifest_path, msg))
}

fn ref_description(gs: &GitSpec) -> String {
    if let Some(r) = &gs.rev {
        format!("，rev = \"{r}\"")
    } else if let Some(b) = &gs.branch {
        format!("，branch = \"{b}\"")
    } else if let Some(t) = &gs.tag {
        format!("，tag = \"{t}\"")
    } else {
        String::new()
    }
}

/// 把一条依赖解析成实际目录（供 LSP 等只读调用方用）：路径依赖直接返回目录，
/// git 依赖优先用 `root_dir/lx.lock` 里锁定的 commit，没有锁就解析 ref。
pub fn resolve_dep_dir(root_dir: &str, spec: &DepSpec) -> Result<String, ManifestError> {
    match &spec.source {
        DepSource::Path(p) => Ok(p.clone()),
        DepSource::LxPkg(archive) => Ok(crate::lxpkg::extract(archive)?.dir),
        DepSource::Git(gs) => {
            let lock_path = crate::paths::join(root_dir, "lx.lock");
            let entries = crate::lockfile::read(&lock_path);
            if let Some(commit) = crate::lockfile::find_git_commit(&entries, gs)
                && let Ok(dir) = crate::gitdep::materialize(&gs.url, &commit)
            {
                return Ok(dir);
            }
            crate::gitdep::resolve(gs)
                .map(|(_, dir)| dir)
                .map_err(|msg| ManifestError::new("LX0300", &lock_path, msg))
        }
    }
}

/// 目录拼接后的 `..` / `.` 归一（只按字符串处理，不碰文件系统）。
pub fn normalize(path: &str) -> String {
    crate::paths::normalize(path)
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
        assert_eq!(m.deps["json"].path().unwrap(), "/json");
        assert_eq!(m.deps["util"].path().unwrap(), "/opt/lx/util");
    }

    #[test]
    fn parses_inline_table_with_version() {
        let m = parse(
            "[package]\nversion = \"0.1.0\"\n\n[deps]\njson = { path = \"../json\", version = \">=1.0, <2.0\" }\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap();
        assert_eq!(m.version.unwrap().to_string(), "0.1.0");
        let spec = &m.deps["json"];
        assert_eq!(spec.path().unwrap(), "/json");
        assert_eq!(spec.req.as_ref().unwrap().text, ">=1.0, <2.0");
        // 只要路径的老写法
        let m = parse("[deps]\njson = \"../json\"\n", "/p/lx.toml", "/p").unwrap();
        assert!(m.deps["json"].req.is_none());
    }

    #[test]
    fn parses_git_deps_with_optional_ref_and_version() {
        let text = "[deps]\nfoo = { git = \"https://example.com/foo.git\" }\nbar = { git = \"https://example.com/bar.git\", branch = \"main\" }\nbaz = { git = \"https://example.com/baz.git\", tag = \"v1.0.0\" }\nqux = { git = \"https://example.com/qux.git\", rev = \"abc1234\" }\nwithver = { git = \"https://example.com/withver.git\", branch = \"main\", version = \"^0.3\" }\n";
        let m = parse(text, "/p/lx.toml", "/p").unwrap();
        match &m.deps["foo"].source {
            DepSource::Git(g) => {
                assert_eq!(g.url, "https://example.com/foo.git");
                assert!(g.rev.is_none() && g.branch.is_none() && g.tag.is_none());
            }
            other => panic!("应解析成 git 依赖：{other:?}"),
        }
        assert!(m.deps["foo"].path().is_none());
        match &m.deps["bar"].source {
            DepSource::Git(g) => assert_eq!(g.branch.as_deref(), Some("main")),
            other => panic!("{other:?}"),
        }
        match &m.deps["baz"].source {
            DepSource::Git(g) => assert_eq!(g.tag.as_deref(), Some("v1.0.0")),
            other => panic!("{other:?}"),
        }
        match &m.deps["qux"].source {
            DepSource::Git(g) => assert_eq!(g.rev.as_deref(), Some("abc1234")),
            other => panic!("{other:?}"),
        }
        assert_eq!(m.deps["withver"].req.as_ref().unwrap().text, "^0.3");
    }

    #[test]
    fn rejects_bad_git_dep_fields() {
        let bad = [
            // path 与 git 互斥
            "[deps]\nx = { path = \"../x\", git = \"https://e/x.git\" }\n",
            // 既没 path 也没 git
            "[deps]\nx = { version = \"1\" }\n",
            // git 为空
            "[deps]\nx = { git = \"\" }\n",
            // ref 字段冲突
            "[deps]\nx = { git = \"https://e/x.git\", branch = \"main\", tag = \"v1\" }\n",
            // 未知字段
            "[deps]\nx = { git = \"https://e/x.git\", url = \"https://e/x.git\" }\n",
            // 空 ref
            "[deps]\nx = { git = \"https://e/x.git\", rev = \"\" }\n",
        ];
        for text in bad {
            let e = parse(text, "/p/lx.toml", "/p").unwrap_err();
            assert_eq!(e.code, "LX0278", "文本：{text}\n错误：{}", e.msg);
        }
    }

    #[test]
    fn parses_ffi_config_with_arrays_and_target_sections() {
        let text = r#"
[package]
name = "app"

[[ffi]]
source = "ffi/adapter.c"

[ffi.build]
cflags = ["-std=c99", "-Wall"]
ldflags = ["-lm"]

[ffi.build.target."cfg(os=macos)"]
cflags = ["-framework", "Cocoa"]

[ffi.build.target."cfg(os=linux)"]
ldflags = ["-lgtk-4"]
"#;
        let m = parse(text, "/p/lx.toml", "/p").unwrap();
        assert_eq!(m.ffi.len(), 1);
        let e = &m.ffi[0];
        assert_eq!(e.source.as_deref(), Some("/p/ffi/adapter.c"));
        assert_eq!(e.cflags, vec!["-std=c99", "-Wall"]);
        assert_eq!(e.ldflags, vec!["-lm"]);
        assert_eq!(e.targets.len(), 2);
        assert_eq!(e.targets[0].0, "cfg(os=macos)");
        assert_eq!(e.targets[0].1, vec!["-framework", "Cocoa"]);
        assert_eq!(e.targets[1].0, "cfg(os=linux)");
        assert_eq!(e.targets[1].2, vec!["-lgtk-4"]);
    }

    #[test]
    fn ffi_config_rejects_non_array_flags() {
        let text = "[[ffi]]\n[ffi.build]\ncflags = \"-Wall\"\n";
        let e = parse(text, "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(e.code, "LX0280");
    }

    #[test]
    fn rejects_bad_version_fields() {
        // 版本号本身写错
        let e = parse("[package]\nversion = \"1.2.3.4\"\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(e.code, "LX0278");
        // 内联表里出现未知字段
        let e = parse(
            "[deps]\njson = { path = \"../json\", vers = \"1\" }\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap_err();
        assert_eq!(e.code, "LX0278");
        // 内联表缺 path
        let e = parse("[deps]\njson = { version = \"1\" }\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(e.code, "LX0278");
        // 版本要求语法错
        let e = parse(
            "[deps]\njson = { path = \"../json\", version = \"~>1\" }\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap_err();
        assert_eq!(e.code, "LX0278");
    }

    #[test]
    fn graph_checks_version_requirements() {
        let root = scratch("ver");
        for (sub, text) in [
            (
                "app",
                "[deps]\njson = { path = \"../json\", version = \"^0.3\" }\n",
            ),
            ("json", "[package]\nname = \"json\"\nversion = \"0.3.1\"\n"),
        ] {
            let d = format!("{root}/{sub}");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(format!("{d}/lx.toml"), text).unwrap();
        }
        let g = load_graph(&format!("{root}/app/main.lx")).unwrap();
        assert_eq!(g.pkgs[1].name, "json");
        assert_eq!(g.pkgs[1].version.unwrap().to_string(), "0.3.1");
        assert_eq!(g.pkgs[1].req.as_deref(), Some("^0.3"));

        // 版本对不上
        std::fs::write(
            format!("{root}/json/lx.toml"),
            "[package]\nname = \"json\"\nversion = \"0.4.0\"\n",
        )
        .unwrap();
        let e = load_graph(&format!("{root}/app/main.lx")).unwrap_err();
        assert_eq!(e.code, "LX0292");
        assert!(
            e.msg.contains("^0.3") && e.msg.contains("0.4.0"),
            "{}",
            e.msg
        );

        // 被要求版本但自己没写
        std::fs::write(
            format!("{root}/json/lx.toml"),
            "[package]\nname = \"json\"\n",
        )
        .unwrap();
        let e = load_graph(&format!("{root}/app/main.lx")).unwrap_err();
        assert_eq!(e.code, "LX0292");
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
        assert_eq!(
            g.prefixes,
            vec!["json".to_string(), "json::text".to_string()]
        );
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
    fn parses_kind_lib_and_bins() {
        let text = "[package]\nname = \"tool\"\nkind = \"lib+bin\"\n\n[lib]\npath = \"src/root.lx\"\n\n[[bin]]\nname = \"tool\"\npath = \"main.lx\"\n\n[[bin]]\nname = \"bench\"\npath = \"bench.lx\"\n";
        // parse 不做磁盘校验，正好用来看结构
        let m = parse(text, "/p/lx.toml", "/p").unwrap();
        assert_eq!(m.kind, Kind::LibBin);
        assert_eq!(m.lib_file("/p"), "/p/src/root.lx");
        assert_eq!(m.bins.len(), 2);
        assert_eq!(m.bins[1].name, "bench");
        assert_eq!(m.bins[1].path, "/p/bench.lx");
        assert_eq!(m.select_bin(Some("bench")).unwrap().path, "/p/bench.lx");
        assert!(m.select_bin(None).is_err(), "两个入口必须点名");
    }

    #[test]
    fn graph_carries_each_packages_lib_root() {
        let root = scratch("libroot");
        let app = format!("{root}/app");
        let dep = format!("{root}/libpkg");
        for d in [&app, &dep] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(
            format!("{dep}/lx.toml"),
            "[package]\nname = \"libpkg\"\n\n[lib]\npath = \"root.lx\"\n",
        )
        .unwrap();
        std::fs::write(format!("{dep}/root.lx"), "pub fn hi(): str { \"hi\" }\n").unwrap();
        std::fs::write(format!("{app}/lx.toml"), "[deps]\nlibpkg = \"../libpkg\"\n").unwrap();
        std::fs::write(format!("{app}/main.lx"), "fn main() {}\n").unwrap();
        let g = load_graph(&format!("{app}/main.lx")).unwrap();
        assert_eq!(
            g.pkgs[1].lib,
            crate::paths::normalize(&format!("{dep}/root.lx"))
        );
        // 没写 [lib] path 的包仍然落到 lib.lx
        assert_eq!(g.pkgs[0].lib, "", "入口包没有库根（入口文件自己就是根）");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn kind_and_bins_are_checked_against_disk() {
        let root = scratch("kind");
        std::fs::create_dir_all(&root).unwrap();
        let toml = format!("{root}/lx.toml");
        let check = |text: &str| {
            std::fs::write(&toml, text).unwrap();
            load_dir(&root).map(|_| ()).map_err(|e| (e.code, e.msg))
        };
        // 声明 bin 却没有 [[bin]]
        let e = check("[package]\nname = \"t\"\nkind = \"bin\"\n").unwrap_err();
        assert_eq!(e.0, "LX0294", "{}", e.1);
        // [[bin]] 指向的文件不存在
        let e = check("[package]\nname = \"t\"\nkind = \"bin\"\n\n[[bin]]\nname = \"t\"\npath = \"main.lx\"\n").unwrap_err();
        assert_eq!(e.0, "LX0294", "{}", e.1);
        std::fs::write(format!("{root}/main.lx"), "fn main() {}\n").unwrap();
        check("[package]\nname = \"t\"\nkind = \"bin\"\n\n[[bin]]\nname = \"t\"\npath = \"main.lx\"\n").unwrap();
        // 声明 lib 却没有 lib.lx
        let e = check("[package]\nname = \"t\"\nkind = \"lib\"\n").unwrap_err();
        assert_eq!(e.0, "LX0294", "{}", e.1);
        std::fs::write(format!("{root}/lib.lx"), "pub fn f(): i32 { 1 }\n").unwrap();
        // lib 与 [[bin]] 冲突
        let e = check("[package]\nname = \"t\"\nkind = \"lib\"\n\n[[bin]]\nname = \"t\"\npath = \"main.lx\"\n").unwrap_err();
        assert_eq!(e.0, "LX0294", "{}", e.1);
        // lib+bin：两者都要
        check("[package]\nname = \"t\"\nkind = \"lib+bin\"\n\n[[bin]]\nname = \"t\"\npath = \"main.lx\"\n").unwrap();
        // 名字重复
        let e = check("[package]\nname = \"t\"\n\n[[bin]]\nname = \"t\"\npath = \"main.lx\"\n\n[[bin]]\nname = \"t\"\npath = \"main.lx\"\n").unwrap_err();
        assert_eq!(e.0, "LX0278", "{}", e.1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `lx.toml` 里的依赖路径写成 Windows 风格（反斜杠、盘符）也要落到统一的 `/`
    #[test]
    fn deps_paths_are_normalized_on_windows_style() {
        let m = parse(
            "[deps]\nabs = \"C:\\\\proj\\\\lib\"\nrel = \"..\\\\lib2\"\n",
            "C:\\\\proj\\\\app\\\\lx.toml",
            "C:\\\\proj\\\\app",
        )
        .unwrap();
        assert_eq!(m.deps["abs"].path().unwrap(), "C:/proj/lib");
        assert_eq!(m.deps["rel"].path().unwrap(), "C:/proj/lib2");
    }

    #[test]
    fn parses_dev_opt_o0_and_rejects_unknown_fields() {
        let m = parse(
            "[package]\nname = \"app\"\n[dev]\nopt_o0 = [\"lsp\", \"lxui::pdf\"]\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap();
        assert_eq!(m.dev_opt_o0, vec!["lsp", "lxui::pdf"]);
        let bad = parse("[dev]\nopt_o0 = \"-O0\"\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(bad.code, "LX0278");
        let unknown = parse("[dev]\nmode = \"hot\"\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(unknown.code, "LX0278");
        assert!(unknown.msg.contains("只认 opt_o0"));
    }

    #[test]
    fn parses_build_opt_level_and_rejects_bad_values() {
        let m = parse(
            "[package]\nname = \"app\"\n[build]\nopt_level = \"2\"\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap();
        assert_eq!(m.build_opt_level.as_deref(), Some("2"));
        for good in ["0", "1", "2", "3", "s"] {
            let ok = parse(
                &format!("[package]\nname = \"app\"\n[build]\nopt_level = \"{good}\"\n"),
                "/p/lx.toml",
                "/p",
            );
            assert!(ok.is_ok(), "opt_level={good} 应合法");
        }
        let bad = parse(
            "[package]\nname = \"app\"\n[build]\nopt_level = \"4\"\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap_err();
        assert_eq!(bad.code, "LX0278");
        assert!(bad.msg.contains("opt_level"));
        let unknown = parse(
            "[package]\nname = \"app\"\n[build]\nmode = \"release\"\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap_err();
        assert_eq!(unknown.code, "LX0278");
        assert!(unknown.msg.contains("只认 opt_level"));
    }

    #[test]
    fn parses_bundle_section_defaults_and_bools() {
        let m = parse(
            "[package]\nname = \"linc\"\nversion = \"0.1.0\"\n\
             [bundle]\nname = \"Linc\"\nicon = \"assets/linc.png\"\nresources = [\"assets\", \"plugins\"]\n\
             [bundle.macos]\nsign = \"ad-hoc\"\nminimum_system_version = \"11.0\"\n\
             [bundle.windows]\ndesktop_shortcut = true\n\
             [bundle.linux]\ncategories = [\"Development\", \"IDE\"]\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap();
        let b = m.bundle.as_ref().expect("应解析出 [bundle]");
        assert_eq!(b.name, "Linc");
        assert_eq!(b.identifier, "dev.lx.linc");
        assert_eq!(b.out_dir, "/p/dist");
        assert_eq!(b.icon.as_deref(), Some("/p/assets/linc.png"));
        assert_eq!(b.resources, vec!["/p/assets", "/p/plugins"]);
        assert_eq!(b.macos.sign.as_deref(), Some("ad-hoc"));
        assert_eq!(b.macos.minimum_system_version.as_deref(), Some("11.0"));
        assert!(b.windows.desktop_shortcut);
        assert_eq!(b.linux.categories, vec!["Development", "IDE"]);

        // 默认 name/identifier/out_dir/categories 依赖 [package]（写在后面也能补）
        let m = parse(
            "[bundle]\nname = \"\"\n[package]\nname = \"demo\"\nversion = \"1.0.0\"\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap();
        let b = m.bundle.unwrap();
        assert_eq!(b.name, "demo");
        assert_eq!(b.identifier, "dev.lx.demo");
        assert_eq!(b.out_dir, "/p/dist");
        assert_eq!(b.linux.categories, vec!["Development"]);

        let bad_bool = parse(
            "[bundle.windows]\ndesktop_shortcut = \"yes\"\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap_err();
        assert_eq!(bad_bool.code, "LX0410");
        let bad_field = parse("[bundle]\nfoo = \"x\"\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(bad_field.code, "LX0410");
        assert!(bad_field.msg.contains("未知字段"));
        let bad_arr = parse("[bundle]\nresources = \"assets\"\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(bad_arr.code, "LX0410");
    }

    #[test]
    fn parses_hooks_post_build_shorthand_and_platform_table() {
        let m = parse(
            "[hooks]\npost_build = [\"./scripts/post.sh\", \"--flag\"]\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap();
        let h = m.post_build.expect("应解析出 post_build 简写");
        let want = vec!["./scripts/post.sh".to_string(), "--flag".to_string()];
        assert_eq!(h.command_for("macos"), Some(want.as_slice()));
        assert_eq!(h.command_for("windows"), Some(want.as_slice()));
        assert_eq!(h.command_for("linux"), Some(want.as_slice()));
        assert_eq!(h.command_for("freebsd"), Some(want.as_slice()));

        let m = parse(
            "[hooks.post_build]\n\
             default = [\"./scripts/all.sh\"]\n\
             macos = [\"./scripts/macos.sh\"]\n\
             windows = [\"powershell\", \"-File\", \"scripts/install.ps1\"]\n\
             linux = [\"./scripts/linux.sh\"]\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap();
        let h = m.post_build.expect("应解析出平台 post_build");
        assert_eq!(
            h.command_for("macos"),
            Some(&["./scripts/macos.sh".to_string()][..])
        );
        assert_eq!(
            h.command_for("windows"),
            Some(
                &[
                    "powershell".to_string(),
                    "-File".to_string(),
                    "scripts/install.ps1".to_string()
                ][..]
            )
        );
        assert_eq!(
            h.command_for("linux"),
            Some(&["./scripts/linux.sh".to_string()][..])
        );
        assert_eq!(
            h.command_for("freebsd"),
            Some(&["./scripts/all.sh".to_string()][..])
        );

        // 只配了 macos：其他平台没有 default 时跳过（None）
        let m = parse(
            "[hooks.post_build]\nmacos = [\"./mac.sh\"]\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap();
        let h = m.post_build.unwrap();
        assert_eq!(h.command_for("macos"), Some(&["./mac.sh".to_string()][..]));
        assert_eq!(h.command_for("windows"), None);
        assert_eq!(h.command_for("linux"), None);
    }

    #[test]
    fn rejects_bad_or_conflicting_hooks_post_build() {
        let bad_type = parse("[hooks]\npost_build = \"./x.sh\"\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(bad_type.code, "LX0278");
        assert!(bad_type.msg.contains("字符串数组"), "{}", bad_type.msg);

        let empty = parse("[hooks]\npost_build = []\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(empty.code, "LX0278");
        assert!(empty.msg.contains("非空"), "{}", empty.msg);

        let unknown_hook = parse("[hooks]\nfoo = [\"./x.sh\"]\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(unknown_hook.code, "LX0278");
        assert!(
            unknown_hook.msg.contains("只认 post_build"),
            "{}",
            unknown_hook.msg
        );

        let unknown_os = parse(
            "[hooks.post_build]\nios = [\"./x.sh\"]\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap_err();
        assert_eq!(unknown_os.code, "LX0278");
        assert!(
            unknown_os
                .msg
                .contains("只认 default / macos / windows / linux"),
            "{}",
            unknown_os.msg
        );

        let empty_plat =
            parse("[hooks.post_build]\nwindows = []\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(empty_plat.code, "LX0278");
        assert!(empty_plat.msg.contains("非空"), "{}", empty_plat.msg);

        let conflict = parse(
            "[hooks]\npost_build = [\"./a.sh\"]\n[hooks.post_build]\nmacos = [\"./b.sh\"]\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap_err();
        assert_eq!(conflict.code, "LX0278");
        assert!(conflict.msg.contains("不能与"), "{}", conflict.msg);

        let conflict_rev = parse(
            "[hooks.post_build]\nmacos = [\"./b.sh\"]\n[hooks]\npost_build = [\"./a.sh\"]\n",
            "/p/lx.toml",
            "/p",
        )
        .unwrap_err();
        assert_eq!(conflict_rev.code, "LX0278");
        assert!(conflict_rev.msg.contains("不能与"), "{}", conflict_rev.msg);

        let bad_sub = parse("[hooks.post_build.x]\nrun = []\n", "/p/lx.toml", "/p").unwrap_err();
        assert_eq!(bad_sub.code, "LX0278");
        assert!(
            bad_sub.msg.contains("不支持的 hooks 子节"),
            "{}",
            bad_sub.msg
        );
    }

    #[test]
    fn normalize_collapses_dots() {
        assert_eq!(normalize("/p/../json"), "/json");
        assert_eq!(normalize("/p/a/./b"), "/p/a/b");
        assert_eq!(normalize("./a"), "a");
    }
}
