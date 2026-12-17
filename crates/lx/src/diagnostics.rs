//! 诊断信息：错误码、位置、渲染。
//!
//! 错误码约定：LX0xxx 词法，LX1xxx 语法，LX2xxx 语义（码表见 SPEC-CORE §17）。

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Span { start, end }
    }

    pub fn merge(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Diag {
    pub code: &'static str,
    pub msg: String,
    pub span: Span,
}

impl Diag {
    pub fn new(code: &'static str, msg: impl Into<String>, span: Span) -> Self {
        Diag {
            code,
            msg: msg.into(),
            span,
        }
    }

    /// `W` 前缀是告警：只提示，不阻断构建（§6.7、§8.5）。
    ///
    /// `W0101` 这类「尽力而为」的分析若升级为错误会产生误报并卡住构建，
    /// 因此级别由码前缀决定，而不是由产生诊断的阶段决定。
    pub fn is_warning(&self) -> bool {
        self.code.starts_with('W')
    }
}

/// 统计真正会阻断构建的诊断条数（排除 `W` 前缀告警）
pub fn error_count(diags: &[Diag]) -> usize {
    diags.iter().filter(|d| !d.is_warning()).count()
}

/// 把字节偏移换算成 1 起始的行、列。
pub fn line_col(src: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(src.len());
    let mut line = 1;
    let mut line_start = 0;
    for (i, b) in src.bytes().enumerate() {
        if i >= offset {
            break;
        }
        if b == b'\n' {
            line += 1;
            line_start = i + 1;
        }
    }
    (line, offset - line_start + 1)
}

pub fn render(path: &str, src: &str, d: &Diag) -> String {
    let (line, col) = line_col(src, d.span.start);
    let text = src.lines().nth(line - 1).unwrap_or("");
    let caret_col = col.saturating_sub(1);
    let width = d.span.end.saturating_sub(d.span.start).max(1);
    let carets = "^".repeat(width.min(text.len().saturating_sub(caret_col).max(1)));
    // 行号位数决定左侧槽宽：`-->`、`|` 和行号后的 `|` 都按同一个宽度对齐，
    // 两位数（乃至上千行）时竖线不会错位。
    let num_w = line.to_string().len();
    let pad = " ".repeat(num_w);
    format!(
        "{}[{}]: {}\n{pad}--> {}:{}:{}\n{pad} |\n{line:>num_w$} | {}\n{pad} | {}{}",
        if d.is_warning() { "warning" } else { "error" },
        d.code,
        d.msg,
        path,
        line,
        col,
        text,
        " ".repeat(caret_col),
        carets,
    )
}

/// 给定输出流是否允许 ANSI 转义：必须是终端，且没被 `NO_COLOR`（非空）或
/// `TERM=dumb` 关掉。`cfg!(test)` 时直接关闭，免得单测在交互终端里跑时把转义带进断言。
pub fn ansi_allowed(is_tty: bool) -> bool {
    if cfg!(test) {
        return false;
    }
    let term_ok = std::env::var_os("TERM")
        .as_deref()
        .and_then(|t| t.to_str())
        .is_none_or(|t| t != "dumb");
    is_tty && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()) && term_ok
}

/// 终端诊断是否上色：stderr 必须是终端。
pub fn color_enabled() -> bool {
    use std::io::IsTerminal;
    ansi_allowed(std::io::stderr().is_terminal())
}

/// 按诊断级别上色：warning 黄色（33），error 红色（31）。
pub fn colorize(text: &str, d: &Diag) -> String {
    let code = if d.is_warning() { "33" } else { "31" };
    format!("\x1b[{code}m{text}\x1b[0m")
}

/// 强制上色的渲染（给测试与需要显式控制的调用方）；终端路径用 [`render_terminal`]。
pub fn render_colored(path: &str, src: &str, d: &Diag) -> String {
    colorize(&render(path, src, d), d)
}

/// 终端输出用的渲染：满足 [`color_enabled`] 时按级别上色，否则与 [`render`] 相同。
/// `render` 保持纯文本，供文档校验、测试断言与写入文件的内容使用。
pub fn render_terminal(path: &str, src: &str, d: &Diag) -> String {
    if color_enabled() {
        render_colored(path, src, d)
    } else {
        render(path, src, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_aligns_gutter_for_multidigit_line_numbers() {
        let src = "\n".repeat(33) + "    let r = 1\n";
        let d = Diag::new("W0111", "msg", Span::new(41, 42));
        let out = render("a.lx", &src, &d);
        let lines: Vec<&str> = out.lines().collect();
        let pipe = |s: &str| s.find('|').unwrap();
        assert_eq!(lines[1], "  --> a.lx:34:9");
        assert_eq!(pipe(lines[2]), pipe(lines[3]));
        assert_eq!(pipe(lines[2]), pipe(lines[4]));
        assert_eq!(lines[3], "34 |     let r = 1");
        assert_eq!(lines[4], "   |         ^");
    }

    #[test]
    fn render_aligns_gutter_for_hundreds_and_single_digit_lines() {
        let src = "x\n";
        let d = Diag::new("E0001", "msg", Span::new(0, 1));
        let out = render("a.lx", &src, &d);
        assert_eq!(out, "error[E0001]: msg\n --> a.lx:1:1\n  |\n1 | x\n  | ^");

        let long = "\n".repeat(999) + "x\n";
        let d = Diag::new("E0001", "msg", Span::new(999, 1000));
        let out = render("a.lx", &long, &d);
        let lines: Vec<&str> = out.lines().collect();
        let pipe = |s: &str| s.find('|').unwrap();
        assert_eq!(lines[1], "    --> a.lx:1000:1");
        assert_eq!(pipe(lines[2]), pipe(lines[3]));
        assert_eq!(pipe(lines[2]), pipe(lines[4]));
        assert_eq!(lines[3], "1000 | x");
    }

    #[test]
    fn render_colored_uses_yellow_for_warnings_and_red_for_errors() {
        let src = "let x = 1\n";
        let w = Diag::new("W0111", "msg", Span::new(4, 5));
        let out = render_colored("a.lx", src, &w);
        assert!(out.starts_with("\x1b[33mwarning[W0111]"), "{out:?}");
        assert!(out.ends_with("\x1b[0m"), "{out:?}");
        assert!(out.contains("^\x1b[0m"), "{out:?}");

        let e = Diag::new("E0001", "msg", Span::new(4, 5));
        let out = render_colored("a.lx", src, &e);
        assert!(out.starts_with("\x1b[31merror[E0001]"), "{out:?}");
        assert!(out.ends_with("\x1b[0m"), "{out:?}");

        // 纯文本渲染不带任何转义
        assert!(!render("a.lx", src, &w).contains('\x1b'));
    }
}
