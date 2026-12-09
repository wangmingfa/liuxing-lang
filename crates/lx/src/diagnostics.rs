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
    format!(
        "error[{}]: {}\n  --> {}:{}:{}\n   |\n{:>3} | {}\n   | {}{}",
        d.code,
        d.msg,
        path,
        line,
        col,
        line,
        text,
        " ".repeat(caret_col),
        carets,
    )
}
