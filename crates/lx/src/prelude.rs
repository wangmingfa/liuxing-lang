//! 进程级 prelude 基线：全量 `mod core { … }` 只 lex/parse/sema 一次，
//! 冻结成 [`sema::PreludeEnv`]；之后每个检查单元（`.md` 的一个块、一个 `.lx` 文件）
//! 在基线上 clone 一份 `Checker`，只查自己新增的项。直接检查 `core/*.lx` 时使用
//! 独立 `check_std` 基线，普通文件与标准库内部豁免互不泄漏。
//!
//! 设计稿：`docs/design/流星语言文档块检查prelude复用设计-v1.md`（md 块，S1/S2 已落地）
//! 与 `docs/design/流星语言检查prelude复用推广到-lx-设计-v1.md`（`.lx` 推广）。
//!
//! 为什么按「单元数」决定而不是无条件启用：基线构建约 140 ms（release）/ 550 ms（debug），
//! 单文件检查自己整段查 core 也不过这个量级，少于 [`MIN_UNITS`] 个单元时白付基线成本。

use crate::{dslcfg, lexer, module, parser, sema};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// 启用复用的最小检查单元数（md 块 + 全部 `.lx` 文件，core 源也计入）。
const MIN_UNITS: usize = 8;

static ELIGIBLE: AtomicBool = AtomicBool::new(false);
static ENV: OnceLock<Option<Arc<sema::PreludeEnv>>> = OnceLock::new();
/// 直接检查 `core/*.lx` 时使用 `check_std` 口径的独立基线。
static STD_ENV: OnceLock<Option<Arc<sema::PreludeEnv>>> = OnceLock::new();
/// 直接检查 `core/hot.lx` 的基线：不含 `mod lx::hot`，避免同源双份定义。
static STD_HOT_ENV: OnceLock<Option<Arc<sema::PreludeEnv>>> = OnceLock::new();
/// 全量 prelude 的记号数：复用路径下程序里没有 core，`--verbose` 报告的
/// 「N 个记号」要把它加回来，输出才与拼接路径逐字一致。
static CORE_TOKENS: OnceLock<usize> = OnceLock::new();

/// 由 `check` 在开始检查前设置：本次要查的单元总数够不够摊平基线成本。
/// 普通文件与 core 源分别建普通/标准库基线，按需各建一次。
pub fn configure(units: usize) {
    ELIGIBLE.store(units >= MIN_UNITS, Ordering::Relaxed);
}

/// 逃生开关 `LX_FULL_PRELUDE=1`（旧名 `LX_DOC_FULL_PRELUDE`）：每个单元都把全量 core
/// 拼进程序，即优化前行为，用于对拍与排障。
pub fn full_requested() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| env_flag(&["LX_FULL_PRELUDE", "LX_DOC_FULL_PRELUDE"]))
}

/// `LX_PRELUDE_REUSE=1/0` 显式强制（旧名 `LX_DOC_PRELUDE_REUSE`），未设置时看单元数阈值。
pub fn reuse_enabled() -> bool {
    static FORCED: OnceLock<Option<bool>> = OnceLock::new();
    match *FORCED.get_or_init(|| env_switch(&["LX_PRELUDE_REUSE", "LX_DOC_PRELUDE_REUSE"])) {
        Some(v) => v,
        None => ELIGIBLE.load(Ordering::Relaxed),
    }
}

/// 本单元能否走复用：两个逃生开关都放行、且基线可用（core 自己不干净时返回 `None`，
/// 调用方退回「整段 core 拼进程序」的路径）。
pub fn baseline() -> Option<&'static Arc<sema::PreludeEnv>> {
    if full_requested() || !reuse_enabled() {
        return None;
    }
    ENV.get_or_init(|| build_env(false, module::expand_core_only))
        .as_ref()
}

/// `core/*.lx` 的标准库口径基线。与普通基线分开，避免把 `force_std` 泄漏给用户文件。
pub fn std_baseline() -> Option<&'static Arc<sema::PreludeEnv>> {
    if full_requested() || !reuse_enabled() {
        return None;
    }
    STD_ENV
        .get_or_init(|| build_env(true, module::expand_core_only))
        .as_ref()
}

/// 直接检查 `core/hot.lx` 的基线：不注入 `mod lx::hot`，避免同一份源码在
/// 待查根模块与基线里各出现一次造成类型名解析分裂。
pub fn std_baseline_for_hot() -> Option<&'static Arc<sema::PreludeEnv>> {
    if full_requested() || !reuse_enabled() {
        return None;
    }
    STD_HOT_ENV
        .get_or_init(|| build_env(true, module::expand_core_only_without_hot))
        .as_ref()
}

/// 构建一份冻结基线；core 自身前端/检查有诊断时返回 `None`，调用方退回拼接路径。
fn build_env(
    force_std: bool,
    expand: fn() -> (String, module::SourceMap),
) -> Option<Arc<sema::PreludeEnv>> {
    // 用「与拼接路径逐字相同」的 core 文本建基线（多出的只有来源注释行）
    let text = expand().0;
    let mut diags = Vec::new();
    let tokens = lexer::lex(&text, &mut diags);
    CORE_TOKENS.get_or_init(|| tokens.iter().filter(|t| t.tok != lexer::Tok::Eof).count());
    let prog = parser::parse_program_with_dsl(&tokens, &mut diags, &dslcfg::DslConfig::default());
    if !diags.is_empty() {
        eprintln!(
            "warning: 预置标准库 prelude 自身前端报错（{}），检查退回拼接路径",
            diags[0].code
        );
        return None;
    }
    let built = if force_std {
        sema::PreludeEnv::build_std(&prog)
    } else {
        sema::PreludeEnv::build(&prog)
    };
    match built {
        Some(env) => Some(Arc::new(env)),
        None => {
            eprintln!("warning: 预置标准库 prelude 自身检查未通过，检查退回拼接路径");
            None
        }
    }
}

/// 全量 prelude 的记号数（基线构建时顺带记下；没建基线时现算一次）。
/// **不含** EOF：拼接路径只有一份 EOF，复用路径的用户源码自己带一份，
/// 这里只数 core 的真实记号，两条路径的 `--verbose` 计数才相等。
pub fn core_token_count() -> usize {
    *CORE_TOKENS.get_or_init(|| {
        let mut diags = Vec::new();
        lexer::lex(&module::expand_core_only().0, &mut diags)
            .iter()
            .filter(|t| t.tok != lexer::Tok::Eof)
            .count()
    })
}

/// 只要有一个变量是非空非 `0` 就算开（逃生开关的安全侧）。
fn env_flag(names: &[&str]) -> bool {
    names.iter().any(|n| {
        std::env::var(n)
            .map(|v| {
                let v = v.trim();
                !v.is_empty() && v != "0" && v != "false"
            })
            .unwrap_or(false)
    })
}

/// 第一个有定义的变量按布尔解析（`1/true` 开，`0/false` 关），都没有则 `None`。
fn env_switch(names: &[&str]) -> Option<bool> {
    for n in names {
        match std::env::var(n).ok().as_deref() {
            Some("1") | Some("true") => return Some(true),
            Some("0") | Some("false") => return Some(false),
            Some(_) => continue,
            None => continue,
        }
    }
    None
}
