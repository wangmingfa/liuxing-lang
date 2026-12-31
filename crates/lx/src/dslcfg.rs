//! `lx.dsl.toml`：配置驱动自定义 DSL（设计稿 `docs/design/流星语言DSL设计-v1.md` §7.4）。
//!
//! 一个 `lx.dsl.toml` 里用 `[[dsl]]` 注册前缀：
//!
//! ```toml
//! [[dsl]]
//! prefix = "sql"
//! base = "str"
//! render = "sql_parse"     # 可选
//!
//! [[dsl]]
//! prefix = "form"
//! base = "xml"
//! roots = "single"         # single | fragment，默认 single
//! text_render = "text"     # 默认 "text"
//!
//! [[dsl.node]]
//! tag = "Form"
//! render = "Form_new"
//! attrs = ["kind", "name"]  # 可选：逐标签允许的属性名白名单
//! ```
//!
//! 本模块只做「读取 + 解析 + 校验」，不碰 AST（展开在 `dsl.rs`）。
//! 错误码：`LX0366` 配置本身不合法（TOML 形状/字段/取值），`LX0360` 前缀重复
//! （与内置 `xml`/`ui` 重名或配置里重复注册）。
//!
//! 解析器支持 TOML 的这个子集（不引入第三方依赖）：`#` 注释、`[[dsl]]` / `[[dsl.node]]`
//! 数组表、`key = value`，值支持字符串（双引号基本转义或单引号字面量）、整数/浮点
//! 数字、布尔、数组（可跨行）与内联表。字段按需校验类型：字符串键要求字符串，
//! `attrs` 要求字符串数组。

use std::collections::HashMap;

use crate::diagnostics::{Diag, Span};
use crate::lexer;
use crate::module::Resolver;
use crate::paths;

/// 配置文件名。
pub const CONFIG_FILE: &str = "lx.dsl.toml";

/// 内置前缀（不可在配置里覆盖）。
pub const BUILTIN_PREFIXES: &[&str] = &["xml", "ui", "code"];

/// 配置里 `[[dsl]]` 允许的键（LSP 补全用）。
pub const KEY_DSL: &[&str] = &[
    "prefix",
    "base",
    "roots",
    "sep",
    "render",
    "text_render",
    "language",
];

/// 配置里 `[[dsl.node]]` 允许的键（LSP 补全用）。
pub const KEY_NODE: &[&str] = &["tag", "render", "attrs"];

/// `base` 允许的取值（LSP 补全用）。
pub const BASE_VALUES: &[&str] = &["str", "xml", "code"];

/// `roots` 允许的取值（LSP 补全用）。
pub const ROOTS_VALUES: &[&str] = &["single", "fragment"];

/// DSL 继承的基座语法。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DslBase {
    /// 纯字符串：字面量按普通模板语义拼成 `str`，不校验内容。
    #[default]
    Str,
    /// XML 子集：按编译器内建的 XML 语法解析，标签必须在 `[[dsl.node]]` 里登记。
    Xml,
    /// 内嵌源码：原始文本，经对应语言后端做语法检查与格式化后产出 `str`。
    Code,
}

/// XML 基座允许的根形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Roots {
    /// 正好一个根元素，产物是单个 `T`。
    #[default]
    Single,
    /// 零个或多个根元素/根级文本，产物是 `Vec<T>`。
    Fragment,
}

/// 一个 `[[dsl.node]]`：标签名 → 渲染函数，可选属性白名单。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DslNode {
    pub tag: String,
    pub render: String,
    /// 可选：`attrs = ["kind", "name"]`。`Some` 时该标签只允许这些属性（按 `-`/`_`
    /// 归一后比较），未列出的属性即使渲染函数有形参也报 `LX0365`；`None` 时按
    /// 渲染函数的形参校验。
    pub attrs: Option<Vec<String>>,
}

/// 一个 `[[dsl]]`：前缀与它的基座配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DslEntry {
    pub prefix: String,
    pub base: DslBase,
    pub roots: Roots,
    /// `base = "str"` 且 `roots = "fragment"` 时必填：顶层根分隔符。
    pub sep: Option<String>,
    /// `base = "str"` 时可选：把拼好的字符串交给这个函数。
    pub render: Option<String>,
    /// `base = "xml"` 时文本子节点的渲染函数，默认 `text`。
    pub text_render: String,
    /// `base = "xml"` 时允许的标签表。
    pub nodes: Vec<DslNode>,
    /// `base = "code"` 时的内嵌语言；当前只支持 `"lx"`（默认也是 `"lx"`）。
    pub language: String,
}

/// 解析后的 `lx.dsl.toml`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DslConfig {
    pub entries: Vec<DslEntry>,
}

impl DslConfig {
    pub fn entry(&self, prefix: &str) -> Option<&DslEntry> {
        self.entries.iter().find(|e| e.prefix == prefix)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 解析配置文件正文。纯函数：不读写文件、不 panic，尽量收集全部诊断。
    pub fn parse(text: &str) -> (DslConfig, Vec<Diag>) {
        let (raws, mut diags) = scan(text);
        let mut entries: Vec<DslEntry> = Vec::new();
        let mut seen_prefix: Vec<String> = Vec::new();

        for raw in raws.entries {
            if raw.has_errors {
                continue;
            }
            let header = raw.span;
            let prefix = match raw.prefix {
                Some((v, sp)) => (v, sp),
                None => {
                    diags.push(Diag::new("LX0366", "`[[dsl]]` 缺少 `prefix`", header));
                    continue;
                }
            };
            let (prefix_str, prefix_span) = prefix;
            let mut bad = false;

            // prefix 语法
            if let Some(why) = invalid_prefix_reason(&prefix_str) {
                diags.push(Diag::new(
                    "LX0366",
                    format!("DSL 前缀 `{prefix_str}` 不合法：{why}"),
                    prefix_span,
                ));
                bad = true;
            } else if BUILTIN_PREFIXES.contains(&prefix_str.as_str()) {
                diags.push(Diag::new(
                    "LX0360",
                    format!("DSL 前缀 `{prefix_str}` 是内置前缀，不能在 lx.dsl.toml 里覆盖"),
                    prefix_span,
                ));
                bad = true;
            } else if seen_prefix.iter().any(|p| p == &prefix_str) {
                diags.push(Diag::new(
                    "LX0360",
                    format!("DSL 前缀 `{prefix_str}` 在 lx.dsl.toml 里重复注册"),
                    prefix_span,
                ));
                bad = true;
            }

            let base_v = match raw.base {
                Some((v, sp)) => match v.as_str() {
                    "str" => Some((DslBase::Str, sp)),
                    "xml" => Some((DslBase::Xml, sp)),
                    "code" => Some((DslBase::Code, sp)),
                    _ => {
                        diags.push(Diag::new(
                            "LX0366",
                            format!("未知的 `base` 取值 `{v}`：目前只支持 `str`、`xml` 与 `code`"),
                            sp,
                        ));
                        None
                    }
                },
                None => {
                    diags.push(Diag::new("LX0366", "`[[dsl]]` 缺少 `base`", header));
                    None
                }
            };
            let Some((base, _)) = base_v else {
                continue;
            };
            let roots_span = raw.roots.as_ref().map(|(_, sp)| *sp).unwrap_or(header);
            let roots = match raw.roots {
                Some((v, sp)) => match v.as_str() {
                    "single" => Roots::Single,
                    "fragment" => Roots::Fragment,
                    _ => {
                        diags.push(Diag::new(
                            "LX0366",
                            format!("未知的 `roots` 取值 `{v}`：只支持 `single` 与 `fragment`"),
                            sp,
                        ));
                        bad = true;
                        Roots::Single
                    }
                },
                None => Roots::Single,
            };

            if base == DslBase::Code && roots != Roots::Single {
                diags.push(Diag::new(
                    "LX0366",
                    "`base = \"code\"` 目前只支持 `roots = \"single\"`：整段代码产出单个 `str`",
                    roots_span,
                ));
                bad = true;
            }

            let language = match &raw.language {
                Some((v, sp)) => {
                    if v.trim().is_empty() {
                        diags.push(Diag::new("LX0366", "`language` 不能为空", *sp));
                        bad = true;
                        "lx".to_string()
                    } else if base != DslBase::Code {
                        diags.push(Diag::new(
                            "LX0366",
                            "`language` 只用于 `base = \"code\"`",
                            *sp,
                        ));
                        bad = true;
                        "lx".to_string()
                    } else if v != "lx" {
                        diags.push(Diag::new(
                            "LX0366",
                            format!(
                                "暂不支持的内嵌语言 `{v}`：`base = \"code\"` 目前只支持 `language = \"lx\"`"
                            ),
                            *sp,
                        ));
                        bad = true;
                        "lx".to_string()
                    } else {
                        v.clone()
                    }
                }
                None => "lx".to_string(),
            };

            let sep = match &raw.sep {
                Some((v, sp)) => {
                    if base != DslBase::Str {
                        diags.push(Diag::new(
                            "LX0366",
                            "`sep` 只用于 `base = \"str\"` 的 `roots = \"fragment\"`（XML 基座按标签解析根）",
                            *sp,
                        ));
                        bad = true;
                        None
                    } else if v.is_empty() {
                        diags.push(Diag::new("LX0366", "`sep` 不能为空", *sp));
                        bad = true;
                        None
                    } else if roots != Roots::Fragment {
                        diags.push(Diag::new(
                            "LX0366",
                            "`sep` 需要配合 `base = \"str\"` 的 `roots = \"fragment\"`：单根模式整段产出一个字符串",
                            *sp,
                        ));
                        bad = true;
                        None
                    } else {
                        Some(v.clone())
                    }
                }
                None => {
                    if base == DslBase::Str && roots == Roots::Fragment {
                        diags.push(Diag::new(
                            "LX0366",
                            "`base = \"str\"` 的 `roots = \"fragment\"` 需要 `sep` 指定顶层根分隔符",
                            header,
                        ));
                        bad = true;
                    }
                    None
                }
            };

            let render = match raw.render {
                Some((v, sp)) => {
                    if v.trim().is_empty() {
                        diags.push(Diag::new("LX0366", "`render` 不能为空", sp));
                        bad = true;
                        None
                    } else if base == DslBase::Xml {
                        diags.push(Diag::new(
                            "LX0366",
                            "`base = \"xml\"` 不支持 DSL 级 `render`：请在 `[[dsl.node]]` 的 `render` 指定各标签的渲染函数",
                            sp,
                        ));
                        bad = true;
                        None
                    } else if !valid_render_path(&v) {
                        diags.push(Diag::new(
                            "LX0366",
                            format!(
                                "`render` 取值 `{v}` 不是合法的函数名/路径（形如 `fn_name` 或 `mod::fn_name`）"
                            ),
                            sp,
                        ));
                        bad = true;
                        None
                    } else {
                        Some(v)
                    }
                }
                None => None,
            };

            let text_render = match raw.text_render {
                Some((v, sp)) => {
                    if v.trim().is_empty() {
                        diags.push(Diag::new("LX0366", "`text_render` 不能为空", sp));
                        bad = true;
                        "text".to_string()
                    } else if base == DslBase::Str || base == DslBase::Code {
                        let bn = if base == DslBase::Str { "str" } else { "code" };
                        diags.push(Diag::new(
                            "LX0366",
                            format!("`base = \"{bn}\"` 不支持 `text_render`：该基座不解析标签"),
                            sp,
                        ));
                        bad = true;
                        "text".to_string()
                    } else if !valid_render_path(&v) {
                        diags.push(Diag::new(
                            "LX0366",
                            format!(
                                "`text_render` 取值 `{v}` 不是合法的函数名/路径（形如 `fn_name` 或 `mod::fn_name`）"
                            ),
                            sp,
                        ));
                        bad = true;
                        "text".to_string()
                    } else {
                        v
                    }
                }
                None => "text".to_string(),
            };

            let mut nodes: Vec<DslNode> = Vec::new();
            if !raw.nodes.is_empty() && base != DslBase::Xml {
                for n in &raw.nodes {
                    let bn = if base == DslBase::Str { "str" } else { "code" };
                    diags.push(Diag::new(
                        "LX0366",
                        format!("`base = \"{bn}\"` 不支持 `[[dsl.node]]`：该基座不解析标签"),
                        n.span,
                    ));
                }
                bad = true;
            } else {
                for n in &raw.nodes {
                    if n.has_errors {
                        bad = true;
                        continue;
                    }
                    let Some((tag, tag_sp)) = &n.tag else {
                        diags.push(Diag::new("LX0366", "`[[dsl.node]]` 缺少 `tag`", n.span));
                        bad = true;
                        continue;
                    };
                    if tag.trim().is_empty() {
                        diags.push(Diag::new("LX0366", "`tag` 不能为空", *tag_sp));
                        bad = true;
                        continue;
                    }
                    let Some((render, render_sp)) = &n.render else {
                        diags.push(Diag::new(
                            "LX0366",
                            format!("`[[dsl.node]]`（tag = `{tag}`）缺少 `render`"),
                            n.span,
                        ));
                        bad = true;
                        continue;
                    };
                    if render.trim().is_empty() {
                        diags.push(Diag::new(
                            "LX0366",
                            format!("`[[dsl.node]]`（tag = `{tag}`）的 `render` 不能为空"),
                            *render_sp,
                        ));
                        bad = true;
                        continue;
                    }
                    if !valid_render_path(render) {
                        diags.push(Diag::new(
                            "LX0366",
                            format!(
                                "标签 `{tag}` 的 `render` 取值 `{render}` 不是合法的函数名/路径（形如 `fn_name`、`Type::new`、`mod::fn_name`）"
                            ),
                            *render_sp,
                        ));
                        bad = true;
                        continue;
                    }
                    if nodes.iter().any(|x| &x.tag == tag) {
                        diags.push(Diag::new(
                            "LX0366",
                            format!("标签 `{tag}` 在同一 DSL 里重复登记"),
                            *tag_sp,
                        ));
                        bad = true;
                        continue;
                    }
                    let mut node_attrs: Option<Vec<String>> = None;
                    if let Some(list) = &n.attrs {
                        let mut names: Vec<String> = Vec::new();
                        let mut attrs_ok = true;
                        for (name, sp) in list {
                            if let Some(why) = invalid_attr_name_reason(name) {
                                diags.push(Diag::new(
                                    "LX0366",
                                    format!(
                                        "标签 `{tag}` 的 `attrs` 里属性名 `{name}` 不合法：{why}"
                                    ),
                                    *sp,
                                ));
                                attrs_ok = false;
                                continue;
                            }
                            if names
                                .iter()
                                .any(|x| attr_name_key(x) == attr_name_key(name))
                            {
                                diags.push(Diag::new(
                                    "LX0366",
                                    format!("标签 `{tag}` 的 `attrs` 里属性 `{name}` 重复登记"),
                                    *sp,
                                ));
                                attrs_ok = false;
                                continue;
                            }
                            names.push(name.clone());
                        }
                        if !attrs_ok {
                            bad = true;
                            continue;
                        }
                        node_attrs = Some(names);
                    }
                    nodes.push(DslNode {
                        tag: tag.clone(),
                        render: render.clone(),
                        attrs: node_attrs,
                    });
                }
            }
            if base == DslBase::Xml && raw.nodes.is_empty() {
                diags.push(Diag::new(
                    "LX0366",
                    format!(
                        "`base = \"xml\"` 的 DSL `{prefix_str}` 必须用 `[[dsl.node]]` 登记允许的标签"
                    ),
                    header,
                ));
                bad = true;
            }

            if bad {
                continue;
            }
            seen_prefix.push(prefix_str.clone());
            entries.push(DslEntry {
                prefix: prefix_str,
                base,
                roots,
                sep,
                render,
                text_render,
                nodes,
                language,
            });
        }

        (DslConfig { entries }, diags)
    }
}

/// 属性名归一键：XML 属性里的 `-` 与 lx 形参的 `_` 视为同一个名字。
pub fn attr_name_key(s: &str) -> String {
    s.replace('-', "_")
}

fn invalid_attr_name_reason(s: &str) -> Option<&'static str> {
    if s.is_empty() {
        return Some("属性名不能为空");
    }
    let norm = attr_name_key(s);
    let mut chars = norm.chars();
    let first = chars.next().unwrap();
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Some("属性名必须以字母或下划线开头");
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Some("属性名只能包含字母、数字、下划线和连字符");
    }
    if norm.contains("__") {
        return Some("属性名不能包含连续下划线 `__`");
    }
    None
}

/// `prefix` 是否可用于 ``prefix`...` ``：必须是非保留的普通标识符。
/// 函数名/路径校验：`fn_name`、`Type::new`、`mod::fn_name`（段间 `::`）。
fn valid_render_path(s: &str) -> bool {
    let segs: Vec<&str> = s.split("::").collect();
    if segs.is_empty() {
        return false;
    }
    segs.iter().all(|seg| {
        let mut chars = seg.chars();
        matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !seg.contains("__")
    })
}

fn invalid_prefix_reason(s: &str) -> Option<&'static str> {
    if s.is_empty() {
        return Some("前缀不能为空");
    }
    let mut chars = s.chars();
    let first = chars.next().unwrap();
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Some("必须以字母或下划线开头");
    }
    if !s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Some("只能包含字母、数字和下划线");
    }
    if s == "_" {
        return Some("`_` 是保留标识符");
    }
    if s == "d" {
        return Some("`d` 是保留前缀（d 模板）");
    }
    if s.contains("__") {
        return Some("不能包含连续下划线 `__`");
    }
    if lexer::keyword(s).is_some() {
        return Some("不能是关键字");
    }
    None
}

/// 加载结果：配置 + 来源（供诊断渲染）+ 配置错误。
#[derive(Debug, Clone, Default)]
pub struct LoadedConfig {
    pub config: DslConfig,
    /// 配置文件路径；空串表示当前作用域没有 `lx.dsl.toml`。
    pub path: String,
    /// 配置文件原文。
    pub source: String,
    /// 解析/校验得到的配置诊断（`LX0366` / `LX0360`）。
    pub diags: Vec<Diag>,
}

impl LoadedConfig {
    pub fn has_errors(&self) -> bool {
        !self.diags.is_empty()
    }
}

/// 按入口文件所在目录加载配置（真实文件系统）。
///
/// 作用域：包根（`lx.toml` 所在目录）只用同目录的 `lx.dsl.toml`；单文件模式下从
/// `dir` 向上逐级找第一个 `lx.dsl.toml`。没有则返回空配置（行为与未引入本特性前一致）。
pub fn load_for(dir: &str) -> LoadedConfig {
    load_with(&crate::module::FsResolver, dir)
}

/// 同 [`load_for`]，但经 [`Resolver`] 读取（LSP 用 `Overlay` 让未保存的缓冲区优先）。
pub fn load_with(resolver: &dyn Resolver, dir: &str) -> LoadedConfig {
    let Some(path) = find_config(resolver, dir) else {
        return LoadedConfig::default();
    };
    let Some(text) = resolver.read(&path) else {
        return LoadedConfig::default();
    };
    let (config, diags) = DslConfig::parse(&text);
    LoadedConfig {
        config,
        path,
        source: text,
        diags,
    }
}

/// 多作用域配置：一次展开涉及的每个源文件按自己所在目录解析 `lx.dsl.toml`。
///
/// 作用域规则（设计稿 §7.4）：
/// - 包内文件先看本目录的 `lx.dsl.toml`，再向上找到包根（`lx.toml` 所在目录）同目录的配置；
///   遇到包根就停，所以入口包的配置不会泄漏给依赖包；
/// - 依赖包文件从自己的目录向上找，只会命中依赖包自己的 `lx.dsl.toml`（或子目录覆盖）；
/// - 同一包的多模块按模块所在目录解析，子目录配置优先于包根配置；
/// - 找不到配置的文件落到空配置（只有内置 `xml`/`ui`）。
///
/// 用同一个 [`Resolver`] 读取（LSP 的 `Overlay` 让未保存的配置缓冲优先）；
/// 同一份配置文件被多个目录复用时按配置路径去重，诊断与缓存键只记一次。
#[derive(Debug, Clone, Default)]
pub struct DslScopes {
    /// 去重后的非空配置（按首次加载顺序）
    configs: Vec<LoadedConfig>,
    /// 归一化配置文件路径 → `configs` 下标
    by_path: HashMap<String, usize>,
    /// 归一化源文件目录 → 配置下标（`None` 表示该目录作用域没有配置）
    by_dir: HashMap<String, Option<usize>>,
    /// 归一化源文件路径 → 配置下标（`None` 表示空配置）
    by_file: HashMap<String, Option<usize>>,
    /// 未登记文件 / 无配置时的空配置
    empty: LoadedConfig,
}

impl DslScopes {
    /// 为 `files` 里的每个源文件解析各自的 `lx.dsl.toml`。
    ///
    /// 虚拟路径（`@core/...`）和空路径跳过；`files` 通常取 `SourceMap::file_paths()`。
    pub fn load(resolver: &dyn Resolver, files: &[String]) -> DslScopes {
        let mut scope = DslScopes::default();
        for file in files {
            let norm = paths::normalize(file);
            if norm.is_empty() || norm == "@core" || norm.starts_with("@core/") {
                continue;
            }
            if scope.by_file.contains_key(&norm) {
                continue;
            }
            let dir = paths::parent(&norm);
            let idx = match scope.by_dir.get(&dir) {
                Some(v) => *v,
                None => {
                    let loaded = load_with(resolver, &dir);
                    let idx = if loaded.path.is_empty() {
                        None
                    } else {
                        let key = paths::normalize(&loaded.path);
                        match scope.by_path.get(&key) {
                            Some(&i) => Some(i),
                            None => {
                                scope.configs.push(loaded);
                                let i = scope.configs.len() - 1;
                                scope.by_path.insert(key, i);
                                Some(i)
                            }
                        }
                    };
                    scope.by_dir.insert(dir, idx);
                    idx
                }
            };
            scope.by_file.insert(norm, idx);
        }
        scope
    }

    /// 某个源文件路径（合并源码坐标经 `SourceMap::origin` 还原后的路径）生效的配置。
    /// 未登记或该文件作用域没有配置时返回空配置（不会回退到别的包/文件的配置）。
    pub fn config_at(&self, file_path: &str) -> &DslConfig {
        let norm = paths::normalize(file_path);
        match self.by_file.get(&norm).copied().flatten() {
            Some(i) => &self.configs[i].config,
            None => &self.empty.config,
        }
    }

    /// 实际加载到的非空配置（已按配置文件路径去重），供诊断渲染与缓存键使用。
    pub fn loaded(&self) -> &[LoadedConfig] {
        &self.configs
    }

    pub fn has_errors(&self) -> bool {
        self.configs.iter().any(|c| c.has_errors())
    }

    pub fn error_count(&self) -> usize {
        self.configs
            .iter()
            .map(|c| crate::diagnostics::error_count(&c.diags))
            .sum()
    }

    /// 配置缓存键：所有配置（路径 + 原文）按路径排序拼接，顺序与文件遍历无关。
    pub fn cache_key(&self) -> String {
        let mut parts: Vec<(&str, &str)> = self
            .configs
            .iter()
            .map(|c| (c.path.as_str(), c.source.as_str()))
            .collect();
        parts.sort();
        let mut out = String::new();
        for (p, src) in parts {
            out.push_str(p);
            out.push('\n');
            out.push_str(src);
            out.push('\n');
        }
        out
    }
}

/// 在 `dir` 处查找生效的 `lx.dsl.toml` 路径。
pub fn find_config(resolver: &dyn Resolver, dir: &str) -> Option<String> {
    if dir.is_empty() {
        return None;
    }
    let mut cur = paths::normalize(dir);
    loop {
        let manifest = paths::join(&cur, "lx.toml");
        let is_pkg = resolver.read(&manifest).is_some();
        let cand = paths::join(&cur, CONFIG_FILE);
        if resolver.read(&cand).is_some() {
            return Some(cand);
        }
        if is_pkg {
            return None;
        }
        let parent = paths::parent(&cur);
        if parent == cur {
            return None;
        }
        cur = parent;
    }
}

// ---------------------------------------------------------------------------
// TOML 子集扫描
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct RawDsl {
    span: Span,
    has_errors: bool,
    prefix: Option<(String, Span)>,
    base: Option<(String, Span)>,
    roots: Option<(String, Span)>,
    sep: Option<(String, Span)>,
    render: Option<(String, Span)>,
    text_render: Option<(String, Span)>,
    language: Option<(String, Span)>,
    nodes: Vec<RawNode>,
}

#[derive(Debug, Default)]
struct RawNode {
    span: Span,
    has_errors: bool,
    tag: Option<(String, Span)>,
    render: Option<(String, Span)>,
    attrs: Option<Vec<(String, Span)>>,
}

struct RawConfig {
    entries: Vec<RawDsl>,
}

/// TOML 子集值（带源码定位）：字符串/整数/浮点/布尔/数组/内联表。
#[derive(Debug, Clone, PartialEq)]
struct TomlVal {
    kind: TomlKind,
    span: Span,
}

#[derive(Debug, Clone, PartialEq)]
enum TomlKind {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Array(Vec<TomlVal>),
    Table(Vec<(String, TomlVal)>),
}

impl TomlKind {
    fn type_name(&self) -> &'static str {
        match self {
            TomlKind::Str(_) => "字符串",
            TomlKind::Int(_) => "整数",
            TomlKind::Float(_) => "浮点数字",
            TomlKind::Bool(_) => "布尔值",
            TomlKind::Array(_) => "数组",
            TomlKind::Table(_) => "内联表",
        }
    }
}

/// 把配置文件正文切成 `[[dsl]]` / `[[dsl.node]]` 记录；语法问题报 `LX0366`。
fn scan(text: &str) -> (RawConfig, Vec<Diag>) {
    let mut out = RawConfig {
        entries: Vec::new(),
    };
    let mut diags: Vec<Diag> = Vec::new();
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    // 当前所处节：0 = 顶层（尚无节），1 = [[dsl]]，2 = [[dsl.node]]
    let mut section = 0u8;

    while pos < bytes.len() {
        // 跳过空白与空行
        while pos < bytes.len()
            && (bytes[pos] == b' '
                || bytes[pos] == b'\t'
                || bytes[pos] == b'\r'
                || bytes[pos] == b'\n')
        {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        if bytes[pos] == b'#' {
            while pos < bytes.len() && bytes[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }
        if bytes[pos] == b'[' {
            let line_start = pos;
            let line_end = line_end_at(bytes, pos);
            let line = &text[line_start..line_end];
            let header_raw = strip_trailing_comment(line);
            let header_raw = header_raw.trim();
            let header_span = Span::new(line_start, line_start + header_raw.len());
            if header_raw == "[[dsl]]" {
                out.entries.push(RawDsl {
                    span: header_span,
                    ..Default::default()
                });
                section = 1;
            } else if header_raw == "[[dsl.node]]" {
                let Some(cur) = out.entries.last_mut() else {
                    diags.push(Diag::new(
                        "LX0366",
                        "`[[dsl.node]]` 必须写在某个 `[[dsl]]` 之后",
                        header_span,
                    ));
                    section = 3;
                    pos = skip_to_eol(bytes, pos);
                    continue;
                };
                cur.nodes.push(RawNode {
                    span: header_span,
                    ..Default::default()
                });
                section = 2;
            } else {
                diags.push(Diag::new(
                    "LX0366",
                    format!("未知的配置节 `{header_raw}`：只支持 `[[dsl]]` 与 `[[dsl.node]]`"),
                    header_span,
                ));
                section = 3; // 吞掉该节下的键值，避免刷屏
            }
            pos = skip_to_eol(bytes, pos);
            continue;
        }

        // key = value
        let line_start = pos;
        let key_start = pos;
        while pos < bytes.len() && is_bare_key_byte(bytes[pos]) {
            pos += 1;
        }
        if pos == key_start {
            let sp = Span::new(line_start, (line_start + 1).min(text.len()));
            diags.push(Diag::new(
                "LX0366",
                "配置行必须以 `键 = 值` 或 `[[dsl]]` 的形式出现",
                sp,
            ));
            pos = skip_to_eol(bytes, pos);
            continue;
        }
        let key = text[key_start..pos].to_string();
        let key_span = Span::new(key_start, pos);
        while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
            pos += 1;
        }
        if pos >= bytes.len() || bytes[pos] != b'=' {
            diags.push(Diag::new(
                "LX0366",
                format!("`{key}` 后面缺少 `=`"),
                Span::new(key_start, pos.min(text.len())),
            ));
            pos = skip_to_eol(bytes, pos);
            continue;
        }
        pos += 1;
        while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
            pos += 1;
        }
        let (val, consumed) = match parse_value(text, pos) {
            Ok(v) => v,
            Err((msg, sp)) => {
                diags.push(Diag::new("LX0366", msg, sp));
                pos = skip_to_eol(bytes, pos);
                continue;
            }
        };
        pos = consumed;
        // 值后面只允许空白 / 注释 / 换行
        let rest_end = skip_to_eol(bytes, pos);
        let rest = text[pos..rest_end].trim();
        if !rest.is_empty() && !rest.starts_with('#') {
            diags.push(Diag::new(
                "LX0366",
                format!("`{key}` 的值后面有多余内容"),
                Span::new(pos, rest_end),
            ));
            if section == 1 {
                if let Some(cur) = out.entries.last_mut() {
                    cur.has_errors = true;
                }
            } else if section == 2 {
                if let Some(cur) = out.entries.last_mut() {
                    if let Some(node) = cur.nodes.last_mut() {
                        node.has_errors = true;
                    }
                }
            }
        }
        pos = rest_end;

        if section == 0 {
            diags.push(Diag::new(
                "LX0366",
                format!("键 `{key}` 必须写在 `[[dsl]]` 或 `[[dsl.node]]` 里"),
                key_span,
            ));
            continue;
        }
        if section == 3 {
            continue;
        }
        let cur = out.entries.last_mut().expect("section implies entry");
        if section == 1 {
            match key.as_str() {
                "prefix" | "base" | "roots" | "sep" | "render" | "text_render" | "language" => {
                    let s = match val.kind {
                        TomlKind::Str(s) => s,
                        other => {
                            diags.push(Diag::new(
                                "LX0366",
                                format!("`{key}` 必须是字符串（实际是{}）", other.type_name()),
                                val.span,
                            ));
                            cur.has_errors = true;
                            continue;
                        }
                    };
                    let slot = match key.as_str() {
                        "prefix" => &mut cur.prefix,
                        "base" => &mut cur.base,
                        "roots" => &mut cur.roots,
                        "sep" => &mut cur.sep,
                        "render" => &mut cur.render,
                        "text_render" => &mut cur.text_render,
                        "language" => &mut cur.language,
                        _ => unreachable!(),
                    };
                    if slot.is_some() {
                        diags.push(Diag::new(
                            "LX0366",
                            format!("键 `{key}` 在同一个 `[[dsl]]` 里重复出现"),
                            key_span,
                        ));
                        cur.has_errors = true;
                        continue;
                    }
                    *slot = Some((s, val.span));
                }
                _ => {
                    diags.push(Diag::new(
                        "LX0366",
                        format!("`[[dsl]]` 里不支持的键 `{key}`（可用：prefix、base、roots、sep、render、text_render、language）"),
                        key_span,
                    ));
                    cur.has_errors = true;
                    continue;
                }
            }
        } else {
            let node = cur.nodes.last_mut().expect("section 2 implies node");
            match key.as_str() {
                "tag" | "render" => {
                    let s = match val.kind {
                        TomlKind::Str(s) => s,
                        other => {
                            diags.push(Diag::new(
                                "LX0366",
                                format!("`{key}` 必须是字符串（实际是{}）", other.type_name()),
                                val.span,
                            ));
                            node.has_errors = true;
                            continue;
                        }
                    };
                    let slot = match key.as_str() {
                        "tag" => &mut node.tag,
                        "render" => &mut node.render,
                        _ => unreachable!(),
                    };
                    if slot.is_some() {
                        diags.push(Diag::new(
                            "LX0366",
                            format!("键 `{key}` 在同一个 `[[dsl.node]]` 里重复出现"),
                            key_span,
                        ));
                        node.has_errors = true;
                        continue;
                    }
                    *slot = Some((s, val.span));
                }
                "attrs" => {
                    if node.attrs.is_some() {
                        diags.push(Diag::new(
                            "LX0366",
                            "键 `attrs` 在同一个 `[[dsl.node]]` 里重复出现",
                            key_span,
                        ));
                        node.has_errors = true;
                        continue;
                    }
                    let items = match val.kind {
                        TomlKind::Array(items) => items,
                        other => {
                            diags.push(Diag::new(
                                "LX0366",
                                format!("`attrs` 必须是字符串数组（实际是{}）", other.type_name()),
                                val.span,
                            ));
                            node.has_errors = true;
                            continue;
                        }
                    };
                    let mut names: Vec<(String, Span)> = Vec::new();
                    let mut ok = true;
                    for item in items {
                        match item.kind {
                            TomlKind::Str(s) => names.push((s, item.span)),
                            other => {
                                diags.push(Diag::new(
                                    "LX0366",
                                    format!(
                                        "`attrs` 的元素必须是属性名字符串（实际是{}）",
                                        other.type_name()
                                    ),
                                    item.span,
                                ));
                                ok = false;
                            }
                        }
                    }
                    if !ok {
                        node.has_errors = true;
                        continue;
                    }
                    node.attrs = Some(names);
                }
                _ => {
                    diags.push(Diag::new(
                        "LX0366",
                        format!("`[[dsl.node]]` 里不支持的键 `{key}`（可用：tag、render、attrs）"),
                        key_span,
                    ));
                    node.has_errors = true;
                    continue;
                }
            }
        }
    }

    (out, diags)
}

/// 跳过空白、换行与 `#` 注释（数组/内联表内部用）。
fn skip_ws_comments(text: &str, mut i: usize) -> usize {
    let bytes = text.as_bytes();
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'#' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            _ => break,
        }
    }
    i
}

fn value_error_span(bytes: &[u8], text_len: usize, start: usize) -> Span {
    let end = line_end_at(bytes, start);
    Span::new(start, end.max(start + 1).min(text_len))
}

fn parse_value(text: &str, start: usize) -> Result<(TomlVal, usize), (String, Span)> {
    let bytes = text.as_bytes();
    if start >= bytes.len() {
        return Err(("`=` 后面缺少值".to_string(), Span::new(start, start)));
    }
    match bytes[start] {
        b'"' | b'\'' => {
            let (s, sp, end) = parse_string(text, start)?;
            Ok((
                TomlVal {
                    kind: TomlKind::Str(s),
                    span: sp,
                },
                end,
            ))
        }
        b'[' => parse_array(text, start),
        b'{' => parse_inline_table(text, start),
        b't' | b'f' => {
            if let Some((v, end)) = parse_bool(text, start) {
                Ok((
                    TomlVal {
                        kind: TomlKind::Bool(v),
                        span: Span::new(start, end),
                    },
                    end,
                ))
            } else {
                Err((
                    format!(
                        "配置值必须是字符串、数字、布尔、数组或内联表（遇到 `{}`）",
                        text[start..value_error_span(bytes, text.len(), start).end].trim()
                    ),
                    value_error_span(bytes, text.len(), start),
                ))
            }
        }
        b'+' | b'-' | b'0'..=b'9' => parse_number(text, start),
        _ => Err((
            format!(
                "配置值必须是字符串、数字、布尔、数组或内联表（遇到 `{}`）",
                text[start..value_error_span(bytes, text.len(), start).end].trim()
            ),
            value_error_span(bytes, text.len(), start),
        )),
    }
}

fn bool_boundary(bytes: &[u8], end: usize) -> bool {
    end >= bytes.len()
        || matches!(
            bytes[end],
            b' ' | b'\t' | b'\r' | b'\n' | b',' | b']' | b'}' | b'#'
        )
}

fn parse_bool(text: &str, start: usize) -> Option<(bool, usize)> {
    let bytes = text.as_bytes();
    for (word, value) in [("true", true), ("false", false)] {
        if text[start..].starts_with(word) {
            let end = start + word.len();
            if bool_boundary(bytes, end) {
                return Some((value, end));
            }
        }
    }
    None
}

fn parse_number(text: &str, start: usize) -> Result<(TomlVal, usize), (String, Span)> {
    let bytes = text.as_bytes();
    let mut i = start;
    if matches!(bytes[i], b'+' | b'-') {
        i += 1;
    }
    let int_start = i;
    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
        i += 1;
    }
    if i == int_start {
        return Err((
            "数字缺少数字部分".to_string(),
            Span::new(start, (i + 1).min(text.len())),
        ));
    }
    let mut is_float = false;
    if i < bytes.len() && bytes[i] == b'.' {
        is_float = true;
        i += 1;
        let frac_start = i;
        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
            i += 1;
        }
        if i == frac_start {
            return Err(("小数点后缺少数字".to_string(), Span::new(start, i)));
        }
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        is_float = true;
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
            i += 1;
        }
        if i == exp_start {
            return Err(("指数部分缺少数字".to_string(), Span::new(start, i)));
        }
    }
    let span = Span::new(start, i);
    for (offset, &b) in bytes[start..i].iter().enumerate() {
        if b == b'_' {
            let abs = start + offset;
            if abs == start
                || abs + 1 >= i
                || !bytes[abs - 1].is_ascii_digit()
                || !bytes[abs + 1].is_ascii_digit()
            {
                return Err((
                    "数字里的下划线只能夹在数字之间".to_string(),
                    Span::new(abs, abs + 1),
                ));
            }
        }
    }
    let clean: String = text[start..i].chars().filter(|&c| c != '_').collect();
    if is_float {
        match clean.parse::<f64>() {
            Ok(v) if v.is_finite() => Ok((
                TomlVal {
                    kind: TomlKind::Float(v),
                    span,
                },
                i,
            )),
            _ => Err(("浮点数字不合法或超出范围".to_string(), span)),
        }
    } else {
        match clean.parse::<i64>() {
            Ok(v) => Ok((
                TomlVal {
                    kind: TomlKind::Int(v),
                    span,
                },
                i,
            )),
            Err(_) => Err(("整数不合法或超出范围".to_string(), span)),
        }
    }
}

fn parse_array(text: &str, start: usize) -> Result<(TomlVal, usize), (String, Span)> {
    let bytes = text.as_bytes();
    let mut items: Vec<TomlVal> = Vec::new();
    let mut i = skip_ws_comments(text, start + 1);
    if i < bytes.len() && bytes[i] == b']' {
        return Ok((
            TomlVal {
                kind: TomlKind::Array(items),
                span: Span::new(start, i + 1),
            },
            i + 1,
        ));
    }
    loop {
        if i >= bytes.len() {
            return Err((
                "数组没有闭合（缺少 `]`）".to_string(),
                Span::new(start, bytes.len()),
            ));
        }
        let (item, next) = parse_value(text, i)?;
        items.push(item);
        i = skip_ws_comments(text, next);
        if i >= bytes.len() {
            return Err((
                "数组没有闭合（缺少 `]`）".to_string(),
                Span::new(start, bytes.len()),
            ));
        }
        match bytes[i] {
            b',' => {
                i = skip_ws_comments(text, i + 1);
                if i < bytes.len() && bytes[i] == b']' {
                    return Ok((
                        TomlVal {
                            kind: TomlKind::Array(items),
                            span: Span::new(start, i + 1),
                        },
                        i + 1,
                    ));
                }
            }
            b']' => {
                return Ok((
                    TomlVal {
                        kind: TomlKind::Array(items),
                        span: Span::new(start, i + 1),
                    },
                    i + 1,
                ));
            }
            _ => {
                return Err((
                    "数组元素之间需要用 `,` 分隔".to_string(),
                    Span::new(i, (i + 1).min(text.len())),
                ));
            }
        }
    }
}

fn parse_inline_table(text: &str, start: usize) -> Result<(TomlVal, usize), (String, Span)> {
    let bytes = text.as_bytes();
    let mut pairs: Vec<(String, TomlVal)> = Vec::new();
    let mut i = skip_ws_comments(text, start + 1);
    if i < bytes.len() && bytes[i] == b'}' {
        return Ok((
            TomlVal {
                kind: TomlKind::Table(pairs),
                span: Span::new(start, i + 1),
            },
            i + 1,
        ));
    }
    loop {
        if i >= bytes.len() {
            return Err((
                "内联表没有闭合（缺少 `}`）".to_string(),
                Span::new(start, bytes.len()),
            ));
        }
        let key_start = i;
        let key = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let (k, _sp, end) = parse_string(text, i)?;
            i = end;
            k
        } else {
            while i < bytes.len() && is_bare_key_byte(bytes[i]) {
                i += 1;
            }
            if i == key_start {
                return Err((
                    "内联表的键必须是裸键或字符串".to_string(),
                    Span::new(key_start, (key_start + 1).min(text.len())),
                ));
            }
            text[key_start..i].to_string()
        };
        let key_span = Span::new(key_start, i);
        i = skip_ws_comments(text, i);
        if i >= bytes.len() || bytes[i] != b'=' {
            return Err((
                format!("内联表键 `{key}` 后面缺少 `=`"),
                Span::new(key_start, i.min(text.len())),
            ));
        }
        i = skip_ws_comments(text, i + 1);
        let (val, next) = parse_value(text, i)?;
        if pairs.iter().any(|(k, _)| k == &key) {
            return Err((format!("内联表里键 `{key}` 重复"), key_span));
        }
        pairs.push((key, val));
        i = skip_ws_comments(text, next);
        if i >= bytes.len() {
            return Err((
                "内联表没有闭合（缺少 `}`）".to_string(),
                Span::new(start, bytes.len()),
            ));
        }
        match bytes[i] {
            b',' => {
                let comma = i;
                i = skip_ws_comments(text, i + 1);
                if i < bytes.len() && bytes[i] == b'}' {
                    return Err((
                        "内联表不允许尾随逗号".to_string(),
                        Span::new(comma, comma + 1),
                    ));
                }
            }
            b'}' => {
                return Ok((
                    TomlVal {
                        kind: TomlKind::Table(pairs),
                        span: Span::new(start, i + 1),
                    },
                    i + 1,
                ));
            }
            _ => {
                return Err((
                    "内联表成员之间需要用 `,` 分隔".to_string(),
                    Span::new(i, (i + 1).min(text.len())),
                ));
            }
        }
    }
}

fn is_bare_key_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn line_end_at(bytes: &[u8], from: usize) -> usize {
    let mut i = from;
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    i
}

fn skip_to_eol(bytes: &[u8], from: usize) -> usize {
    let mut i = from;
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'\n' {
        i += 1;
    }
    i
}

fn strip_trailing_comment(line: &str) -> &str {
    match line.find('#') {
        Some(i) => &line[..i],
        None => line,
    }
}

/// 解析一个字符串字面量，返回 `(值, span, 结束位置)`。
fn parse_string(text: &str, start: usize) -> Result<(String, Span, usize), (String, Span)> {
    let bytes = text.as_bytes();
    if start >= bytes.len() {
        return Err(("`=` 后面缺少字符串值".to_string(), Span::new(start, start)));
    }
    let q = bytes[start];
    if q != b'"' && q != b'\'' {
        let end = line_end_at(bytes, start);
        return Err((
            "配置值必须是双引号或单引号字符串".to_string(),
            Span::new(start, end.max(start + 1).min(text.len())),
        ));
    }
    let mut out = String::new();
    let mut i = start + 1;
    if q == b'\'' {
        while i < bytes.len() && bytes[i] != b'\'' && bytes[i] != b'\n' {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'\'' {
            return Err((
                "单引号字符串没有闭合".to_string(),
                Span::new(start, i.min(text.len())),
            ));
        }
        out.push_str(&text[start + 1..i]);
        return Ok((out, Span::new(start, i + 1), i + 1));
    }
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                return Ok((out, Span::new(start, i + 1), i + 1));
            }
            b'\n' => {
                return Err(("双引号字符串没有闭合".to_string(), Span::new(start, i)));
            }
            b'\\' => {
                if i + 1 >= bytes.len() {
                    return Err(("转义序列不完整".to_string(), Span::new(i, i + 1)));
                }
                let c = bytes[i + 1];
                let decoded = match c {
                    b'"' => '"',
                    b'\\' => '\\',
                    b'n' => '\n',
                    b't' => '\t',
                    b'r' => '\r',
                    b'b' => '\x08',
                    b'f' => '\x0c',
                    b'u' => {
                        if i + 6 > bytes.len() {
                            return Err((
                                "`\\u` 转义需要 4 位十六进制".to_string(),
                                Span::new(i, bytes.len()),
                            ));
                        }
                        let hex = &text[i + 2..i + 6];
                        match u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                            Some(ch) => {
                                out.push(ch);
                                i += 6;
                                continue;
                            }
                            None => {
                                return Err((
                                    format!("非法的 `\\u` 转义 `{hex}`"),
                                    Span::new(i, i + 6),
                                ));
                            }
                        }
                    }
                    _ => {
                        return Err((
                            format!("不支持的转义序列 `\\{}`", c as char),
                            Span::new(i, i + 2),
                        ));
                    }
                };
                out.push(decoded);
                i += 2;
            }
            b => {
                // 原样复制一个 UTF-8 字符
                let ch_len = utf8_len(b);
                let end = (i + ch_len).min(text.len());
                out.push_str(&text[i..end]);
                i = end;
            }
        }
    }
    Err((
        "双引号字符串没有闭合".to_string(),
        Span::new(start, bytes.len()),
    ))
}

fn utf8_len(b: u8) -> usize {
    if b < 0x80 {
        1
    } else if b >> 5 == 0b110 {
        2
    } else if b >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(text: &str) -> DslConfig {
        let (cfg, diags) = DslConfig::parse(text);
        assert!(diags.is_empty(), "不应有诊断：{diags:?}\ntext:\n{text}");
        cfg
    }

    fn parse_err(text: &str, code: &str) -> Vec<Diag> {
        let (_cfg, diags) = DslConfig::parse(text);
        assert!(
            diags.iter().any(|d| d.code == code),
            "期望 {code}，实际 {diags:?}\ntext:\n{text}"
        );
        diags
    }

    #[test]
    fn empty_and_comment_only() {
        assert!(parse_ok("").is_empty());
        assert!(parse_ok("# only comment\n   \n").is_empty());
    }

    #[test]
    fn str_and_xml_entries_parse() {
        let cfg = parse_ok(
            r#"
# 注释
[[dsl]]
prefix = "sql"
base = "str"
render = "sql_parse"

[[dsl]]
prefix = "form"
base = "xml"
roots = "fragment"
text_render = "txt"

[[dsl.node]]
tag = "Form"
render = "form_new"

[[dsl.node]]
tag = 'Item'
render = 'item_new'
"#,
        );
        assert_eq!(cfg.entries.len(), 2);
        let sql = cfg.entry("sql").unwrap();
        assert_eq!(sql.base, DslBase::Str);
        assert_eq!(sql.render.as_deref(), Some("sql_parse"));
        assert_eq!(sql.roots, Roots::Single);
        assert_eq!(sql.text_render, "text");
        assert!(sql.nodes.is_empty());
        let form = cfg.entry("form").unwrap();
        assert_eq!(form.base, DslBase::Xml);
        assert_eq!(form.roots, Roots::Fragment);
        assert_eq!(form.text_render, "txt");
        assert_eq!(form.render, None);
        assert_eq!(
            form.nodes,
            vec![
                DslNode {
                    tag: "Form".to_string(),
                    render: "form_new".to_string(),
                    attrs: None,
                },
                DslNode {
                    tag: "Item".to_string(),
                    render: "item_new".to_string(),
                    attrs: None,
                },
            ]
        );
        assert!(cfg.entry("nope").is_none());
    }

    #[test]
    fn inline_comments_and_escapes() {
        let cfg = parse_ok("[[dsl]]\nprefix = \"sql\" # 行尾注释\nbase = \"str\"\n");
        assert!(cfg.entry("sql").is_some());
        // 双引号基本转义：`\n` 解开后不满足前缀标识符规则 → LX0366
        let (_cfg, diags) = DslConfig::parse("[[dsl]]\nprefix = \"a\\nb\"\nbase = \"str\"\n");
        assert!(diags.iter().any(|d| d.code == "LX0366"), "{diags:?}");
        // 单引号字面量不处理转义
        let (_cfg, diags) = DslConfig::parse("[[dsl]]\nprefix = 'a\\nb'\nbase = 'str'\n");
        assert!(diags.iter().any(|d| d.code == "LX0366"), "{diags:?}");
        // 合法转义落在值里但前缀仍是合法标识符
        let cfg = parse_ok("[[dsl]]\nprefix = \"ok\"\nbase = \"str\"\n");
        assert!(cfg.entry("ok").is_some());
    }

    #[test]
    fn invalid_prefix_reasons() {
        for (p, want) in [
            ("fn", "关键字"),
            ("a__b", "__"),
            ("_", "保留标识符"),
            ("d", "d"),
            ("1a", "字母或下划线开头"),
            ("a-b", "字母、数字和下划线"),
            ("", "为空"),
        ] {
            let diags = parse_err(
                &format!("[[dsl]]\nprefix = \"{p}\"\nbase = \"str\"\n"),
                "LX0366",
            );
            assert!(
                diags.iter().any(|d| d.msg.contains(want)),
                "前缀 `{p}` 应提到 `{want}`：{diags:?}"
            );
        }
    }

    #[test]
    fn builtin_and_duplicate_prefix_lx0360() {
        parse_err("[[dsl]]\nprefix = \"xml\"\nbase = \"str\"\n", "LX0360");
        parse_err("[[dsl]]\nprefix = \"ui\"\nbase = \"str\"\n", "LX0360");
        parse_err(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n",
            "LX0360",
        );
    }

    #[test]
    fn str_fragment_with_sep_parses() {
        let cfg = parse_ok("[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nroots = \"single\"\n");
        assert_eq!(cfg.entry("sql").unwrap().roots, Roots::Single);
        assert_eq!(cfg.entry("sql").unwrap().sep, None);

        let cfg = parse_ok(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nroots = \"fragment\"\nsep = \";\"\nrender = \"sql_parse\"\n",
        );
        let sql = cfg.entry("sql").unwrap();
        assert_eq!(sql.roots, Roots::Fragment);
        assert_eq!(sql.sep.as_deref(), Some(";"));
        assert_eq!(sql.render.as_deref(), Some("sql_parse"));
    }

    #[test]
    fn bad_entry_does_not_drop_later_good_entry() {
        let (cfg, diags) = DslConfig::parse(
            "[[dsl]]\nprefix = \"bad\"\nbase = \"nope\"\n[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n",
        );
        assert!(diags.iter().any(|d| d.code == "LX0366"));
        assert!(cfg.entry("bad").is_none());
        assert!(cfg.entry("sql").is_some());
    }

    #[test]
    fn malformed_toml_never_panics() {
        for text in [
            "[[",
            "[[]]",
            "[[dsl",
            "[[dsl]]\n",
            "[[dsl]]\n=",
            "[[dsl]]\nprefix =",
            "[[dsl]]\nprefix = \"",
            "[[dsl]]\nprefix = \"a\\",
            "[[dsl]]\nprefix = \"a\\q\"\n",
            "[[dsl]]\nprefix = 1\n",
            "[[dsl]]\nprefix = true\n",
            "= \"x\"\n",
            "\"k\" = \"v\"\n",
            "[[dsl.node]]\n",
            "[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n",
            "[[unknown]]\nx = \"y\"\n",
            "[[dsl]]\n\n\n\n[[dsl.node]]\n\n",
            "\u{0}\u{1}\u{2}",
            "[[dsl]]\nprefix = \"a\"\nprefix = \"b\"\nbase = \"str\"\n",
        ] {
            let (_cfg, _diags) = DslConfig::parse(text);
        }
    }

    #[test]
    fn toml_shape_errors_are_lx0366() {
        parse_err("[[dsl]]\nprefix \"sql\"\nbase = \"str\"\n", "LX0366");
        parse_err("[[dsl]]\nprefix = \"sql\" base = \"str\"\n", "LX0366");
        parse_err("prefix = \"sql\"\n", "LX0366");
        parse_err("[[meta]]\nx = \"y\"\n", "LX0366");
        parse_err(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nunknown = \"x\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nbase = \"str\"\n",
            "LX0366",
        );
        parse_err("[[dsl]]\nprefix = 1\n", "LX0366");
        parse_err("[[dsl]]\nprefix = \"sql\nbase = \"str\"\n", "LX0366");
        parse_err("[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n", "LX0366");
    }

    #[test]
    fn field_validation_errors() {
        parse_err("[[dsl]]\nbase = \"str\"\n", "LX0366"); // 缺 prefix
        parse_err("[[dsl]]\nprefix = \"sql\"\n", "LX0366"); // 缺 base
        parse_err("[[dsl]]\nprefix = \"sql\"\nbase = \"json\"\n", "LX0366");
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\nroots = \"many\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nroots = \"fragment\"\n",
            "LX0366", // fragment 必须给 sep
        );
        parse_err(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nsep = \";\"\n",
            "LX0366", // sep 必须配合 fragment
        );
        parse_err(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nroots = \"fragment\"\nsep = \"\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\nsep = \";\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\ntext_render = \"text\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\nrender = \"x\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n",
            "LX0366",
        );
        parse_err("[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n", "LX0366");
        parse_err(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nrender = \"\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nrender = \"a b\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\ntext_render = \"a::\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\nrender = \"a\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"\"\nrender = \"a\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"1x\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"b\"\n",
            "LX0366",
        );
    }

    #[test]
    fn attrs_whitelist_parses_and_validates() {
        let cfg = parse_ok(
            r#"
[[dsl]]
prefix = "form"
base = "xml"

[[dsl.node]]
tag = "Button"
render = "btn"
attrs = [
    "kind", # 行内注释
    "data-id",
]
[[dsl.node]]
tag = "Empty"
render = "empty"
attrs = []
"#,
        );
        let form = cfg.entry("form").unwrap();
        assert_eq!(
            form.nodes[0].attrs.as_deref(),
            Some(&["kind".to_string(), "data-id".to_string()][..])
        );
        assert_eq!(form.nodes[1].attrs.as_deref(), Some(&[][..]));

        // 非法属性名
        for bad in ["1x", "a b", "a__b", ""] {
            let diags = parse_err(
                &format!(
                    "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\nattrs = [\"{bad}\"]\n"
                ),
                "LX0366",
            );
            assert!(
                diags.iter().any(|d| d.msg.contains("attrs")),
                "{bad}: {diags:?}"
            );
        }
        // 归一后重复
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\nattrs = [\"a-b\", \"a_b\"]\n",
            "LX0366",
        );
        // 值不是字符串数组 / 元素不是字符串
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\nattrs = \"kind\"\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\nattrs = [\"kind\", 1]\n",
            "LX0366",
        );
        // 重复键
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\nattrs = [\"kind\"]\nattrs = [\"name\"]\n",
            "LX0366",
        );
        // 数组语法错误
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\nattrs = [\"kind\" \"name\"]\n",
            "LX0366",
        );
        parse_err(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\nattrs = [\"kind\"\n",
            "LX0366",
        );
    }

    #[test]
    fn value_subset_numbers_bools_arrays_inline_tables() {
        let src = r#"
[[dsl]]
prefix = "f"
base = "xml"
[[dsl.node]]
tag = "A"
render = "a"
n = [1, -2, 3.5, 1e3, true, false, "s", { x = "y", n = 2 }, [1]]
t = { tag = "render", nested = { a = 1 } }
"#;
        let (raw, diags) = scan(src);
        // 复杂值（数组含内联表/浮点/布尔、内联表含嵌套表）都完整解析，只因键不受支持报错
        assert_eq!(diags.len(), 2, "{diags:?}");
        assert!(diags.iter().all(|x| x.code == "LX0366"));
        assert!(diags.iter().any(|x| x.msg.contains("不支持的键 `n`")));
        assert!(diags.iter().any(|x| x.msg.contains("不支持的键 `t`")));
        let node = &raw.entries[0].nodes[0];
        assert!(node.tag.is_some());
        let cfg = DslConfig::parse(src).0;
        assert!(cfg.is_empty());

        // 通过类型不匹配的报错确认各 TOML 值都能被识别
        for (val, ty) in [
            ("1", "整数"),
            ("-2", "整数"),
            ("3.5", "浮点数字"),
            ("1e3", "浮点数字"),
            ("true", "布尔值"),
            ("false", "布尔值"),
            ("[]", "数组"),
            ("[1, 2]", "数组"),
            ("{}", "内联表"),
            ("{ tag = \"render\" }", "内联表"),
        ] {
            let src = format!("[[dsl]]\nprefix = {val}\nbase = \"str\"\n");
            let diags = parse_err(&src, "LX0366");
            assert!(
                diags
                    .iter()
                    .any(|x| x.msg.contains("必须是字符串") && x.msg.contains(ty)),
                "val={val} want {ty}: {diags:?}"
            );
        }

        // 多行数组 / 尾逗号 / 注释在数组内
        let diags = parse_err(
            "[[dsl]]\nprefix = [\n  1, # 注释\n  2,\n]\nbase = \"str\"\n",
            "LX0366",
        );
        assert!(diags.iter().any(|x| x.msg.contains("数组")), "{diags:?}");

        // 数字下划线、非法数字、布尔边界、内联表尾逗号
        for bad in [
            "[[dsl]]\nprefix = 1_\nbase = \"str\"\n",
            "[[dsl]]\nprefix = 1__2\nbase = \"str\"\n",
            "[[dsl]]\nprefix = 1.\nbase = \"str\"\n",
            "[[dsl]]\nprefix = 1e\nbase = \"str\"\n",
            "[[dsl]]\nprefix = 999999999999999999999\nbase = \"str\"\n",
            "[[dsl]]\nprefix = 1_000\nbase = \"str\"\n",
            "[[dsl]]\nprefix = truex\nbase = \"str\"\n",
            "[[dsl]]\nprefix = { a = 1, }\nbase = \"str\"\n",
            "[[dsl]]\nprefix = { a = 1, a = 2 }\nbase = \"str\"\n",
            "[[dsl]]\nprefix = { a = 1\nbase = \"str\"\n",
        ] {
            parse_err(bad, "LX0366");
        }
    }

    struct MapRes {
        files: HashMap<String, String>,
    }

    impl MapRes {
        fn new(pairs: &[(&str, &str)]) -> MapRes {
            MapRes {
                files: pairs
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            }
        }
    }

    impl Resolver for MapRes {
        fn locate(&self, dir: &str, name: &str) -> Option<String> {
            let cand = paths::join(dir, &format!("{name}.lx"));
            if self.files.contains_key(&cand) {
                Some(cand)
            } else {
                None
            }
        }
        fn read(&self, path: &str) -> Option<String> {
            self.files.get(path).cloned()
        }
    }

    #[test]
    fn scopes_resolve_per_file_directory_and_dedup() {
        let res = MapRes::new(&[
            ("/app/lx.toml", "[package]\nname = \"a\"\n"),
            (
                "/app/lx.dsl.toml",
                "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n",
            ),
            (
                "/app/sub/lx.dsl.toml",
                "[[dsl]]\nprefix = \"q\"\nbase = \"str\"\n",
            ),
            ("/app/vendor/kit/lx.toml", "[package]\nname = \"k\"\n"),
            (
                "/app/vendor/kit/lx.dsl.toml",
                "[[dsl]]\nprefix = \"tag\"\nbase = \"str\"\n",
            ),
        ]);
        let files: Vec<String> = vec![
            "/app/main.lx".into(),
            "/app/sub/tool.lx".into(),
            "/app/vendor/kit/lib.lx".into(),
            "/app/vendor/kit/extra.lx".into(),
            "@core/str.lx".into(),
            "".into(),
        ];
        let scopes = DslScopes::load(&res, &files);
        assert!(scopes.config_at("/app/main.lx").entry("sql").is_some());
        assert!(scopes.config_at("/app/main.lx").entry("q").is_none());
        assert!(scopes.config_at("/app/sub/tool.lx").entry("q").is_some());
        assert!(scopes.config_at("/app/sub/tool.lx").entry("sql").is_none());
        assert!(
            scopes
                .config_at("/app/vendor/kit/lib.lx")
                .entry("tag")
                .is_some()
        );
        // 入口包配置不越过依赖包根泄漏
        assert!(
            scopes
                .config_at("/app/vendor/kit/lib.lx")
                .entry("sql")
                .is_none()
        );
        // 同一依赖包两个文件共用一份配置，按配置路径去重
        assert_eq!(scopes.loaded().len(), 3);
        // 未登记文件 / 虚拟路径不给任何配置
        assert!(scopes.config_at("/elsewhere/x.lx").is_empty());
        assert!(scopes.config_at("@core/str.lx").is_empty());
        assert!(!scopes.has_errors());
        assert_eq!(scopes.error_count(), 0);
        assert!(!scopes.cache_key().is_empty());
    }

    #[test]
    fn scopes_submodule_override_and_no_inherit() {
        let res = MapRes::new(&[
            ("/pkg/lx.toml", "[package]\nname = \"p\"\n"),
            (
                "/pkg/lx.dsl.toml",
                "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n",
            ),
            (
                "/pkg/sub/lx.dsl.toml",
                "[[dsl]]\nprefix = \"q\"\nbase = \"str\"\n",
            ),
        ]);
        let scopes = DslScopes::load(
            &res,
            &["/pkg/main.lx".to_string(), "/pkg/sub/tool.lx".to_string()],
        );
        assert!(scopes.config_at("/pkg/main.lx").entry("sql").is_some());
        assert!(scopes.config_at("/pkg/sub/tool.lx").entry("q").is_some());
        assert!(scopes.config_at("/pkg/sub/tool.lx").entry("sql").is_none());
        assert_eq!(scopes.loaded().len(), 2);
    }

    #[test]
    fn scopes_cache_key_stable_and_sorted_and_errors_counted() {
        let cfg_a = "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n";
        let cfg_b = "[[dsl]]\nprefix = \"q\"\nbase = \"str\"\n";
        let res = MapRes::new(&[
            ("/a/lx.dsl.toml", cfg_a),
            ("/b/lx.dsl.toml", cfg_b),
            (
                "/bad/lx.dsl.toml",
                "[[dsl]]\nprefix = \"x\"\nbase = \"nope\"\n",
            ),
        ]);
        // 文件顺序不同，缓存键应一致（按配置路径排序）
        let k1 = DslScopes::load(&res, &["/a/x.lx".to_string(), "/b/y.lx".to_string()]).cache_key();
        let k2 = DslScopes::load(&res, &["/b/y.lx".to_string(), "/a/x.lx".to_string()]).cache_key();
        assert_eq!(k1, k2);
        // 配置内容变化 → 缓存键变化
        let res2 = MapRes::new(&[
            (
                "/a/lx.dsl.toml",
                "[[dsl]]\nprefix = \"z\"\nbase = \"str\"\n",
            ),
            ("/b/lx.dsl.toml", cfg_b),
        ]);
        let k3 =
            DslScopes::load(&res2, &["/a/x.lx".to_string(), "/b/y.lx".to_string()]).cache_key();
        assert_ne!(k1, k3);
        // 无配置时缓存键为空串
        let empty = DslScopes::load(&MapRes::new(&[]), &["/none/x.lx".to_string()]);
        assert_eq!(empty.cache_key(), "");
        assert!(empty.loaded().is_empty());
        // 多作用域配置错误都计数
        let bad = DslScopes::load(&res, &["/a/x.lx".to_string(), "/bad/y.lx".to_string()]);
        assert!(bad.has_errors());
        assert_eq!(bad.error_count(), 1);
    }

    #[test]
    fn render_path_shapes_accepted() {
        for spec in ["f", "mod::f", "a::b::f", "Type::new", "mod::Type::new"] {
            let _cfg = parse_ok(&format!(
                "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nrender = \"{spec}\"\n"
            ));
        }
        for spec in ["text", "mod::txt", "Type::new"] {
            let _cfg = parse_ok(&format!(
                "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\ntext_render = \"{spec}\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n"
            ));
        }
    }
}
