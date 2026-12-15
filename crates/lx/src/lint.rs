//! 行内豁免（`// ok-to-drop: <原因>`）与丢弃审计。
//!
//! 口径：错误路径设计稿 §7.3、看板「工具链 lint 线②」。
//!
//! 为什么标记要跟语句走：集中白名单（`ownership.v:288`）里的行号会漂——
//! 任何人插一行就指向别处；而且「删一条豁免」与「新增一处丢弃」会互相掩盖，
//! 谁也看不出白名单是不是还在用。行内标记跟着语句挪，语句挪了标记跟着挪。
//!
//! 三层机制：
//!
//! 1. **行内标记**：丢弃语句同一行末尾写 `// ok-to-drop: <原因>`，原因限
//!    `cleanup` / `error-slot-taken` / `no-channel` / `logging` 四值；
//! 2. **判据文件零容忍**：测试文件（`X_test.lx` / `X_wbtest.lx`）与 `tests/`
//!    目录下的文件不许写标记——带标记也报，测试里的丢弃必须显式处理；
//! 3. **计数阈值**：单文件豁免数超上限就报——成片出现说明错误处理被系统性
//!    绕过，那就不再是例外。
//!
//! 本模块只做**审计**：它拿到语义阶段已经发出的诊断，按源码里的标记决定
//! `W0121` 该不该保留。语义阶段看不到源码（`sema::check` 只拿 AST），所以
//! 这里做的是源码侧的后置处理，由各入口（`lx check` / `build` / `test` /
//! 文档块 / LSP）在拿到源码后调用。

use crate::diagnostics::{Diag, Span};
use crate::module::SourceMap;
use std::collections::HashMap;

/// 豁免原因四值（设计稿 §7.3）。
pub const OK_TO_DROP_KINDS: [&str; 4] = ["cleanup", "error-slot-taken", "no-channel", "logging"];

/// 单文件豁免数上限：成片出现就不再是例外。
pub const EXEMPTION_LIMIT: usize = 3;

/// 标记的键。
const MARKER_KEY: &str = "ok-to-drop:";

/// 「上报调用」的名字里要出现的词（lx 还没有日志 API，先用命名约定兜住）。
const REPORT_WORDS: [&str; 3] = ["report", "log", "warn"];

/// 判据文件：测试文件（`X_test.lx` / `X_wbtest.lx`）与 `tests/` 目录下的文件。
/// 这些地方的丢弃必须显式处理，不许行内豁免。
pub fn is_criterion_file(path: &str) -> bool {
    let p = path.replace('\\', "/");
    let name = p.rsplit('/').next().unwrap_or("");
    let stem = name.strip_suffix(".lx").unwrap_or(name);
    if stem.ends_with("_test") || stem.ends_with("_wbtest") {
        return true;
    }
    p.split('/').any(|seg| seg == "tests")
}

/// 找出一行末尾的 `// ok-to-drop: <原因>` 标记，返回原因原文（未校验是否合法）。
pub fn parse_marker(line: &str) -> Option<&str> {
    let comment = last_comment(line)?;
    let idx = comment.find(MARKER_KEY)?;
    let kind = comment[idx + MARKER_KEY.len()..].trim();
    if kind.is_empty() {
        return None;
    }
    Some(kind)
}

/// 审计（局部坐标）：`diags` 的 span 与 `src` 同坐标系。
///
/// 文档代码块、LSP 单文件分析这类「源码就是这一份」的入口走这里。
pub fn audit(diags: &mut Vec<Diag>, src: &str, path: &str) {
    let fa = FileAudit::new(src, path);
    if fa.markers.is_empty() {
        return;
    }
    let starts = line_starts(src);
    let mut kept: Vec<Diag> = Vec::with_capacity(diags.len() + 4);
    let mut anchor: Option<Span> = None;
    for d in diags.drain(..) {
        if d.code != "W0121" {
            kept.push(d);
            continue;
        }
        let l1 = line_index(&starts, d.span.start) + 1;
        let l2 = line_index(&starts, d.span.end.saturating_sub(1)) + 1;
        let Some(kind) = fa.kind_at(l1, l2) else {
            kept.push(d);
            continue;
        };
        anchor.get_or_insert(d.span);
        match fa.verdict(kind) {
            Verdict::Ok => {}
            Verdict::BadKind => {
                let span = d.span;
                kept.push(d);
                kept.push(Diag::new(
                    "W0123",
                    format!(
                        "`ok-to-drop` 的原因无效：`{kind}`；只允许 {}",
                        OK_TO_DROP_KINDS.join(" / ")
                    ),
                    span,
                ));
            }
            Verdict::Criterion => {
                let span = d.span;
                kept.push(d);
                kept.push(Diag::new(
                    "W0124",
                    "判据文件（测试文件 / `tests/` 目录）不许写行内豁免：测试里的丢弃必须显式处理",
                    span,
                ));
            }
            Verdict::NoReport => {
                let span = d.span;
                kept.push(d);
                kept.push(Diag::new(
                    "W0126",
                    "`ok-to-drop: no-channel` 要求同文件有上报调用作补偿（函数名含 report / log / warn）",
                    span,
                ));
            }
        }
    }
    if fa.count > EXEMPTION_LIMIT {
        if let Some(span) = anchor {
            kept.push(Diag::new(
                "W0125",
                format!(
                    "本文件有 {} 处行内豁免（上限 {EXEMPTION_LIMIT}）：成片出现说明错误处理被系统性绕过，不是例外",
                    fa.count
                ),
                span,
            ));
        }
    }
    *diags = kept;
}

/// 审计（展开坐标）：多模块程序按**原文件**判豁免。
///
/// `diags` 的 span 在模块展开后的合并源码里；每条 `W0121` 先归位到它所在
/// 的原文件（路径 + 行号），再按那个文件自己的标记与规则判。判据文件与
/// 计数阈值都按原文件算，不是按合并后的整体算。
pub fn audit_expanded(diags: &mut Vec<Diag>, sm: &SourceMap) {
    if !diags.iter().any(|d| d.code == "W0121") {
        return;
    }
    // 每个文件一份审计信息（文件少，线性找就行，顺序也确定）
    let mut files: Vec<(String, FileAudit)> = Vec::new();
    let mut anchors: HashMap<String, Span> = HashMap::new();
    let mut kept: Vec<Diag> = Vec::with_capacity(diags.len() + 4);

    for d in diags.drain(..) {
        if d.code != "W0121" {
            kept.push(d);
            continue;
        }
        let (path, fsrc) = sm.origin(d.span.start);
        let pos = files.iter().position(|(p, _)| p == path);
        let idx = match pos {
            Some(i) => i,
            None => {
                files.push((path.to_string(), FileAudit::new(fsrc, path)));
                files.len() - 1
            }
        };
        let fa = &files[idx].1;
        if fa.markers.is_empty() {
            kept.push(d);
            continue;
        }
        let l1 = sm.locate(d.span.start).1;
        let l2 = sm.locate(d.span.end.saturating_sub(1)).1;
        let Some(kind) = fa.kind_at(l1, l2) else {
            kept.push(d);
            continue;
        };
        anchors.entry(path.to_string()).or_insert(d.span);
        match fa.verdict(kind) {
            Verdict::Ok => {}
            Verdict::BadKind => {
                let span = d.span;
                kept.push(d);
                kept.push(Diag::new(
                    "W0123",
                    format!(
                        "`ok-to-drop` 的原因无效：`{kind}`；只允许 {}",
                        OK_TO_DROP_KINDS.join(" / ")
                    ),
                    span,
                ));
            }
            Verdict::Criterion => {
                let span = d.span;
                kept.push(d);
                kept.push(Diag::new(
                    "W0124",
                    "判据文件（测试文件 / `tests/` 目录）不许写行内豁免：测试里的丢弃必须显式处理",
                    span,
                ));
            }
            Verdict::NoReport => {
                let span = d.span;
                kept.push(d);
                kept.push(Diag::new(
                    "W0126",
                    "`ok-to-drop: no-channel` 要求同文件有上报调用作补偿（函数名含 report / log / warn）",
                    span,
                ));
            }
        }
    }

    for (path, fa) in &files {
        if fa.count > EXEMPTION_LIMIT {
            if let Some(span) = anchors.get(path) {
                kept.push(Diag::new(
                    "W0125",
                    format!(
                        "本文件有 {} 处行内豁免（上限 {EXEMPTION_LIMIT}）：成片出现说明错误处理被系统性绕过，不是例外",
                        fa.count
                    ),
                    *span,
                ));
            }
        }
    }
    *diags = kept;
}

/// 一个文件的豁免信息：标记表 + 判据判定 + 上报调用判定。
struct FileAudit<'a> {
    /// 是不是判据文件（豁免一律无效）
    criterion: bool,
    /// 同文件有没有上报调用
    has_report: bool,
    /// 行号（1 起始）→ 原因原文
    markers: HashMap<usize, &'a str>,
    /// 标记总数
    count: usize,
}

/// 标记的判定结果。
enum Verdict {
    /// 合法豁免：抑制 `W0121`
    Ok,
    /// 原因不在四值里
    BadKind,
    /// 判据文件里不许写标记
    Criterion,
    /// `no-channel` 但同文件没有上报调用
    NoReport,
}

impl<'a> FileAudit<'a> {
    fn new(src: &'a str, path: &str) -> Self {
        let mut markers: HashMap<usize, &'a str> = HashMap::new();
        for (i, line) in src.lines().enumerate() {
            if let Some(kind) = parse_marker(line) {
                markers.insert(i + 1, kind);
            }
        }
        let count = markers.len();
        FileAudit {
            criterion: is_criterion_file(path),
            has_report: has_report_call(src),
            markers,
            count,
        }
    }

    /// 语句首行或末行有标记都算（多行语句的标记通常写在末行）。
    fn kind_at(&self, l1: usize, l2: usize) -> Option<&'a str> {
        self.markers
            .get(&l1)
            .or_else(|| self.markers.get(&l2))
            .copied()
    }

    fn verdict(&self, kind: &str) -> Verdict {
        if self.criterion {
            return Verdict::Criterion;
        }
        if !OK_TO_DROP_KINDS.contains(&kind) {
            return Verdict::BadKind;
        }
        if kind == "no-channel" && !self.has_report {
            return Verdict::NoReport;
        }
        Verdict::Ok
    }
}

/// 每行的起始字节偏移。
fn line_starts(src: &str) -> Vec<usize> {
    let mut v = vec![0usize];
    for (i, b) in src.bytes().enumerate() {
        if b == b'\n' {
            v.push(i + 1);
        }
    }
    v
}

/// 偏移落在第几行（0 起始）。
fn line_index(starts: &[usize], offset: usize) -> usize {
    match starts.binary_search(&offset) {
        Ok(i) => i,
        Err(0) => 0,
        Err(i) => i - 1,
    }
}

/// 找出一行里最后一个 `//` 注释（跳过字符串字面量里的 `//`）。
fn last_comment(line: &str) -> Option<&str> {
    let b = line.as_bytes();
    let mut i = 0;
    let mut found: Option<&str> = None;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' | b'`' => {
                let q = b[i];
                i += 1;
                while i < b.len() {
                    if b[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if b[i] == q {
                        break;
                    }
                    i += 1;
                }
                i += 1;
            }
            b'/' if i + 1 < b.len() && b[i + 1] == b'/' => {
                found = Some(&line[i + 2..]);
                i = b.len();
            }
            _ => i += 1,
        }
    }
    found
}

/// 同文件有没有「上报调用」。
///
/// lx 还没有日志 API（没有 `eprintln` / `log`），先用命名约定兜住：函数名
/// 按下划线与驼峰切成词后含 `report` / `log` / `warn` 之一，且后面紧跟
/// `(`。约定写进文档，将来有正式 API 再换成真判定。
fn has_report_call(src: &str) -> bool {
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' | b'`' => {
                let q = b[i];
                i += 1;
                while i < b.len() {
                    if b[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if b[i] == q {
                        break;
                    }
                    i += 1;
                }
                i += 1;
            }
            c if c == b'_' || c.is_ascii_alphabetic() => {
                let start = i;
                while i < b.len() && (b[i] == b'_' || b[i].is_ascii_alphanumeric()) {
                    i += 1;
                }
                let name = &src[start..i];
                let mut j = i;
                while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                    j += 1;
                }
                if j < b.len() && b[j] == b'(' && is_report_name(name) {
                    return true;
                }
            }
            _ => i += 1,
        }
    }
    false
}

/// 名字像不像「上报调用」。
fn is_report_name(name: &str) -> bool {
    words(name)
        .iter()
        .any(|w| REPORT_WORDS.contains(&w.to_ascii_lowercase().as_str()))
}

/// 按下划线与驼峰把标识符切成词。
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in name.chars() {
        if ch == '_' {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if ch.is_uppercase() && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(line: &str) -> Option<&str> {
        parse_marker(line)
    }

    /// 语句在源码里的 span（按文本定位，免得手算偏移）。
    fn span_of(src: &str, needle: &str) -> Span {
        let start = src.find(needle).expect("找不到语句");
        Span::new(start, start + needle.len())
    }

    #[test]
    fn parses_marker_at_line_end() {
        assert_eq!(marker("f(); // ok-to-drop: cleanup"), Some("cleanup"));
        assert_eq!(marker("f(); //ok-to-drop:cleanup"), Some("cleanup"));
        assert_eq!(
            marker("f(); // ok-to-drop:   no-channel  "),
            Some("no-channel")
        );
    }

    #[test]
    fn ignores_lines_without_marker() {
        assert_eq!(marker("f();"), None);
        assert_eq!(marker("// 普通注释"), None);
        assert_eq!(marker("// ok-to-drop:"), None);
    }

    #[test]
    fn ignores_marker_inside_string() {
        assert_eq!(marker("println(\"// ok-to-drop: cleanup\");"), None);
    }

    #[test]
    fn criterion_files_are_detected() {
        assert!(is_criterion_file("tests/core/foo.lx"));
        assert!(is_criterion_file("/repo/tests/core/foo.lx"));
        assert!(is_criterion_file("foo_test.lx"));
        assert!(is_criterion_file("foo_wbtest.lx"));
        assert!(!is_criterion_file("core/foo.lx"));
        assert!(!is_criterion_file("src/testing.lx"));
        assert!(!is_criterion_file("latest.lx"));
    }

    #[test]
    fn report_calls_are_detected_by_naming_convention() {
        assert!(has_report_call("fn main() { log_error(\"x\"); }"));
        assert!(has_report_call("fn main() { report_it(); }"));
        assert!(has_report_call("fn main() { warnUser(); }"));
        assert!(!has_report_call("fn main() { println(\"x\"); }"));
        assert!(!has_report_call("fn main() { logger(); }"));
        assert!(!has_report_call("fn main() { error_code(); }"));
    }

    #[test]
    fn audit_suppresses_w0121_with_valid_marker() {
        let src = "fn f() {}\nfn main() {\n    f(); // ok-to-drop: cleanup\n}\n";
        let mut ds = vec![Diag::new("W0121", "丢弃了", span_of(src, "f();"))];
        audit(&mut ds, src, "main.lx");
        assert!(ds.is_empty(), "合法豁免应压掉 W0121：{ds:?}");
    }

    #[test]
    fn audit_keeps_w0121_without_marker() {
        let src = "fn f() {}\nfn main() {\n    f();\n}\n";
        let mut ds = vec![Diag::new("W0121", "丢弃了", span_of(src, "f();"))];
        audit(&mut ds, src, "main.lx");
        assert_eq!(ds.len(), 1, "没有标记就不该豁免：{ds:?}");
        assert_eq!(ds[0].code, "W0121");
    }

    #[test]
    fn audit_reports_invalid_kind() {
        let src = "fn f() {}\nfn main() {\n    f(); // ok-to-drop: whatever\n}\n";
        let mut ds = vec![Diag::new("W0121", "丢弃了", span_of(src, "f();"))];
        audit(&mut ds, src, "main.lx");
        assert_eq!(ds.len(), 2, "{ds:?}");
        assert_eq!(ds[0].code, "W0121");
        assert_eq!(ds[1].code, "W0123");
    }

    #[test]
    fn audit_reports_marker_in_criterion_file() {
        let src = "fn f() {}\nfn main() {\n    f(); // ok-to-drop: cleanup\n}\n";
        let mut ds = vec![Diag::new("W0121", "丢弃了", span_of(src, "f();"))];
        audit(&mut ds, src, "tests/core/foo.lx");
        assert_eq!(ds.len(), 2, "{ds:?}");
        assert_eq!(ds[1].code, "W0124");
    }

    #[test]
    fn audit_reports_no_channel_without_report_call() {
        let src = "fn f() {}\nfn main() {\n    f(); // ok-to-drop: no-channel\n}\n";
        let mut ds = vec![Diag::new("W0121", "丢弃了", span_of(src, "f();"))];
        audit(&mut ds, src, "main.lx");
        assert_eq!(ds.len(), 2, "{ds:?}");
        assert_eq!(ds[1].code, "W0126");
    }

    #[test]
    fn audit_accepts_no_channel_with_report_call() {
        let src = "fn log_error(m: str) {}\nfn f() {}\nfn main() {\n    log_error(\"x\");\n    f(); // ok-to-drop: no-channel\n}\n";
        let mut ds = vec![Diag::new("W0121", "丢弃了", span_of(src, "f();"))];
        audit(&mut ds, src, "main.lx");
        assert!(ds.is_empty(), "{ds:?}");
    }

    #[test]
    fn audit_warns_when_too_many_exemptions() {
        let mut src = String::from("fn f() {}\nfn main() {\n");
        for _ in 0..4 {
            src.push_str("    f(); // ok-to-drop: cleanup\n");
        }
        src.push_str("}\n");
        let mut ds = Vec::new();
        let mut at = 0;
        while let Some(p) = src[at..].find("f();") {
            let start = at + p;
            ds.push(Diag::new("W0121", "丢弃了", Span::new(start, start + 4)));
            at = start + 4;
        }
        audit(&mut ds, &src, "main.lx");
        // 四条 W0121 都被合法豁免压掉，只剩一条「豁免成片出现」的审计告警
        assert_eq!(ds.len(), 1, "{ds:?}");
        assert_eq!(ds[0].code, "W0125");
    }

    #[test]
    fn audit_leaves_other_codes_alone() {
        let src = "fn f() {}\nfn main() {\n    f(); // ok-to-drop: cleanup\n}\n";
        let mut ds = vec![Diag::new("W0101", "别的告警", span_of(src, "f();"))];
        audit(&mut ds, src, "main.lx");
        assert_eq!(ds.len(), 1, "{ds:?}");
        assert_eq!(ds[0].code, "W0101");
    }
}
