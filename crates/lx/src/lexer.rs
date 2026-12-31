//! 词法分析（SPEC-CORE §2）。
//!
//! 约定：
//! - `(` `[` 内（最内层未闭合定界符是括号时）不产生 Newline 记号；嵌套的 `{ ... }`
//!   块里仍产生 Newline，保证括号里的闭包/块语句照常用换行分隔；
//! - 语句分隔由 Newline 或 `;` 完成，二者等价；
//! - `<<` / `>>` 不合并成单一记号：词法只产出单个 `<` / `>`，
//!   由语法分析在表达式位置按相邻性合并，避免与泛型闭合冲突。

use crate::diagnostics::{Diag, Span};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Int {
        raw: String,
        suffix: Option<String>,
    },
    Float {
        raw: String,
        suffix: Option<String>,
    },
    Str(String),
    /// 反引号模板或多行三引号字符串；保留原始内容，交由 parser 解析插值。
    ///
    /// `prefix` 是 DSL sigil 的前缀名（紧贴反引号前、不是关键字的标识符）：
    /// `Some("xml")` 表示这是 `xml`...`` 而非普通模板。DSL 字面量**不做** lx
    /// 反斜杠转义（XML 里 `\` 是普通字符），只认 `\`` 一个逃生序列；parser
    /// 见到前缀走 `dsl::expand`。内建前缀 `xml`（数据树）、`ui`（builder 调用）；
    /// 其它前缀也按 DSL sigil 收下（同样不做普通模板转义），由 `dsl::expand`
    /// 报 `LX0361`（未注册；运行时 DSL 请直接调用函数并传字符串）。
    Template {
        raw: String,
        content_start: usize,
        dedent: bool,
        prefix: Option<String>,
        /// 至少三个反引号的原始围栏（`code```...``` `）：内容原样保留，无转义、无插值。
        raw_fence: bool,
    },
    Char(char),
    /// `b'x'`：单字节字面量，值域 `0..=255`，类型 `u8`。
    Byte(u8),
    /// 正则字面量 `/pattern/flags`：`pattern` 保留原始转义（不含两侧 `/`），
    /// `flags` 为结束 `/` 之后连续的 ASCII 字母串。
    Regex {
        pattern: String,
        flags: String,
    },
    /// 循环标签 `'outer`：与字符字面量 `'x'` 靠「标识符后是否紧跟闭引号」消歧。
    Label(String),

    // 关键字
    Fn,
    Let,
    Mut,
    Struct,
    Enum,
    Impl,
    Trait,
    Copy,
    Mod,
    Use,
    Pub,
    Const,
    Defer,
    /// 错误路径专用清理：`errdefer stmt`（设计稿 §5）
    ErrDefer,
    Return,
    If,
    Else,
    Match,
    While,
    Loop,
    For,
    In,
    Break,
    Continue,
    True,
    False,
    SelfKw,
    As,
    /// `expr is pat`：Json/枚举模式判定表达式（条件位置可绑定）。
    Is,

    // 保留字（SPEC §2.3）
    Dyn,
    Move,
    Ref,
    Where,
    Async,
    Await,
    Unsafe,
    SpawnThread,
    Spawn,
    SpawnBlocking,
    TaskGroup,
    Blocking,
    /// `expr or { … }` 的后缀关键字（就地兜底，见错误路径设计稿 §6）
    Or,
    /// `expr catch { … }` 的后缀关键字（panic 边界，见错误路径设计稿 §4）
    Catch,
    /// `extern fn`：FFI 外部函数声明（FFI 稿 v1.2，P1=A）
    Extern,
    /// `raise`：可恢复错误的前缀表达式与签名错误效应（错误路径设计稿 v2）
    Raise,

    // 分隔与标点
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Semi,
    Colon,
    ColonColon,
    Dot,
    DotDot,
    DotDotEq,
    FatArrow,

    // 运算符
    Eq,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Amp,
    AmpAmp,
    Pipe,
    PipePipe,
    Caret,
    Bang,
    Question,
    /// `~`：命名参数标签（声明形参后缀与调用简写）
    Tilde,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,

    /// `#`：目前只用于 `#[test]` 这类属性前缀。
    Hash,
    /// `@`：只在路径开头出现，表示本包根。
    At,

    Underscore,
    Newline,
    Eof,
}

impl Tok {
    pub fn describe(&self) -> String {
        match self {
            Tok::Ident(s) => format!("标识符 `{s}`"),
            Tok::Int { raw, .. } => format!("整数 `{raw}`"),
            Tok::Float { raw, suffix } => match suffix {
                Some(s) => format!("浮点数 `{raw}{s}`"),
                None => format!("浮点数 `{raw}`"),
            },
            Tok::Str(_) => "字符串字面量".to_string(),
            Tok::Template { .. } => "模板字符串".to_string(),
            Tok::Char(_) => "字符字面量".to_string(),
            Tok::Byte(_) => "字节字面量".to_string(),
            Tok::Regex { .. } => "正则字面量".to_string(),
            Tok::Label(s) => format!("循环标签 `'{s}`"),
            Tok::Newline => "换行".to_string(),
            Tok::Eof => "文件结尾".to_string(),
            other => format!("`{}`", other.text()),
        }
    }

    /// 源码中的文本形式，供报错使用。
    pub fn text(&self) -> &'static str {
        use Tok::*;
        match self {
            Fn => "fn",
            Let => "let",
            Mut => "mut",
            Struct => "struct",
            Enum => "enum",
            Impl => "impl",
            Trait => "trait",
            Copy => "copy",
            Mod => "mod",
            Use => "use",
            Pub => "pub",
            Const => "const",
            Defer => "defer",
            ErrDefer => "errdefer",
            Return => "return",
            If => "if",
            Else => "else",
            Match => "match",
            While => "while",
            Loop => "loop",
            For => "for",
            In => "in",
            Break => "break",
            Continue => "continue",
            True => "true",
            False => "false",
            SelfKw => "self",
            As => "as",
            Is => "is",
            Dyn => "dyn",
            Move => "move",
            Ref => "ref",
            Where => "where",
            Async => "async",
            Await => "await",
            Unsafe => "unsafe",
            SpawnThread => "spawn_thread",
            Spawn => "spawn",
            SpawnBlocking => "spawn_blocking",
            TaskGroup => "task_group",
            Blocking => "blocking",
            Or => "or",
            Catch => "catch",
            Extern => "extern",
            Raise => "raise",
            Label(_) => "标签",
            LParen => "(",
            RParen => ")",
            LBrace => "{",
            RBrace => "}",
            LBracket => "[",
            RBracket => "]",
            Comma => ",",
            Semi => ";",
            Colon => ":",
            ColonColon => "::",
            Dot => ".",
            DotDot => "..",
            DotDotEq => "..=",
            FatArrow => "=>",
            Eq => "=",
            EqEq => "==",
            Ne => "!=",
            Lt => "<",
            Le => "<=",
            Gt => ">",
            Ge => ">=",
            Plus => "+",
            Minus => "-",
            Star => "*",
            Slash => "/",
            Percent => "%",
            Amp => "&",
            AmpAmp => "&&",
            Pipe => "|",
            PipePipe => "||",
            Caret => "^",
            Bang => "!",
            Question => "?",
            Tilde => "~",
            PlusEq => "+=",
            MinusEq => "-=",
            StarEq => "*=",
            SlashEq => "/=",
            Hash => "#",
            At => "@",
            Underscore => "_",
            Newline => "换行",
            Eof => "文件结尾",
            Ident(_) => "标识符",
            Int { .. } => "整数",
            Float { .. } => "浮点数",
            Str(_) => "字符串",
            Template { .. } => "模板字符串",
            Char(_) => "字符",
            Byte(_) => "字节",
            Regex { .. } => "正则字面量",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

pub(crate) fn keyword(s: &str) -> Option<Tok> {
    Some(match s {
        "fn" => Tok::Fn,
        "let" => Tok::Let,
        "mut" => Tok::Mut,
        "struct" => Tok::Struct,
        "enum" => Tok::Enum,
        "impl" => Tok::Impl,
        "trait" => Tok::Trait,
        "copy" => Tok::Copy,
        "mod" => Tok::Mod,
        "use" => Tok::Use,
        "pub" => Tok::Pub,
        "const" => Tok::Const,
        "defer" => Tok::Defer,
        "errdefer" => Tok::ErrDefer,
        "return" => Tok::Return,
        "if" => Tok::If,
        "else" => Tok::Else,
        "match" => Tok::Match,
        "while" => Tok::While,
        "loop" => Tok::Loop,
        "for" => Tok::For,
        "in" => Tok::In,
        "break" => Tok::Break,
        "continue" => Tok::Continue,
        "true" => Tok::True,
        "false" => Tok::False,
        "self" => Tok::SelfKw,
        "as" => Tok::As,
        "is" => Tok::Is,
        "dyn" => Tok::Dyn,
        "move" => Tok::Move,
        "ref" => Tok::Ref,
        "where" => Tok::Where,
        "async" => Tok::Async,
        "await" => Tok::Await,
        "unsafe" => Tok::Unsafe,
        "spawn_thread" => Tok::SpawnThread,
        "spawn" => Tok::Spawn,
        "spawn_blocking" => Tok::SpawnBlocking,
        "task_group" => Tok::TaskGroup,
        "blocking" => Tok::Blocking,
        "or" => Tok::Or,
        "catch" => Tok::Catch,
        "extern" => Tok::Extern,
        "raise" => Tok::Raise,
        _ => return None,
    })
}

const INT_SUFFIXES: &[&str] = &[
    "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "isize", "usize",
];
const FLOAT_SUFFIXES: &[&str] = &["f32", "f64"];

pub fn lex(src: &str, diags: &mut Vec<Diag>) -> Vec<Token> {
    lex_at(src, 0, diags)
}

/// 从 `src` 的词法片段生成 token，span 统一加上 `base` 偏移。
/// 用于模板字符串里 `${ ... }` 子表达式的独立词法分析。
pub fn lex_at(src: &str, base: usize, diags: &mut Vec<Diag>) -> Vec<Token> {
    let mut lx = Lexer {
        src,
        base,
        pos: 0,
        delims: Vec::new(),
        tokens: Vec::new(),
        diags,
    };
    lx.run();
    lx.tokens
}

struct Lexer<'a, 'd> {
    src: &'a str,
    base: usize,
    pos: usize,
    delims: Vec<u8>,
    tokens: Vec<Token>,
    diags: &'d mut Vec<Diag>,
}

impl Lexer<'_, '_> {
    fn bytes(&self) -> &[u8] {
        self.src.as_bytes()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes().get(self.pos).copied()
    }

    fn peek_at(&self, n: usize) -> Option<u8> {
        self.bytes().get(self.pos + n).copied()
    }

    /// fmt 会把长链式调用折成下一行以 `.method` 开头；当上一枚 token 能结束
    /// 一个表达式时，这种换行视为链式调用的续行而不是语句分隔符。
    fn prev_can_end_expr(&self) -> bool {
        matches!(
            self.tokens.last().map(|t| &t.tok),
            Some(
                Tok::Ident(_)
                    | Tok::SelfKw
                    | Tok::True
                    | Tok::False
                    | Tok::RParen
                    | Tok::RBracket
                    | Tok::RBrace
                    | Tok::Question
                    | Tok::Str(_)
                    | Tok::Template { .. }
                    | Tok::Char(_)
                    | Tok::Byte(_)
                    | Tok::Regex { .. }
                    | Tok::Int { .. }
                    | Tok::Float { .. }
            )
        )
    }

    fn can_start_regex(&self) -> bool {
        !self.prev_can_end_expr()
    }

    fn leading_dot_chain_continues(&self) -> bool {
        let prev_can_end_expr = matches!(
            self.tokens.last().map(|t| &t.tok),
            Some(
                Tok::Ident(_)
                    | Tok::SelfKw
                    | Tok::True
                    | Tok::False
                    | Tok::RParen
                    | Tok::RBracket
                    | Tok::Question
                    | Tok::Str(_)
                    | Tok::Template { .. }
                    | Tok::Char(_)
                    | Tok::Byte(_)
                    | Tok::Regex { .. }
                    | Tok::Int { .. }
                    | Tok::Float { .. }
            )
        );
        if !prev_can_end_expr {
            return false;
        }
        let bytes = self.bytes();
        let mut i = self.pos;
        while matches!(bytes.get(i), Some(b' ' | b'\t' | b'\r')) {
            i += 1;
        }
        if bytes.get(i) != Some(&b'.') || bytes.get(i + 1) == Some(&b'.') {
            return false;
        }
        matches!(bytes.get(i + 1), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn sp(&self, start: usize, end: usize) -> Span {
        Span::new(self.base + start, self.base + end)
    }

    fn add(&mut self, tok: Tok, start: usize) {
        let span = self.sp(start, self.pos);
        self.tokens.push(Token { tok, span });
    }

    fn run(&mut self) {
        loop {
            // 空白与注释
            loop {
                match self.peek() {
                    Some(b' ' | b'\t' | b'\r') => {
                        self.pos += 1;
                    }
                    Some(b'\n') => {
                        let start = self.pos;
                        self.pos += 1;
                        if !matches!(self.delims.last(), Some(b'(' | b'['))
                            && !self.leading_dot_chain_continues()
                        {
                            self.add(Tok::Newline, start);
                        }
                    }
                    Some(b'/') if self.peek_at(1) == Some(b'/') => {
                        while let Some(b) = self.peek() {
                            if b == b'\n' {
                                break;
                            }
                            self.pos += 1;
                        }
                    }
                    Some(b'/') if self.peek_at(1) == Some(b'*') => {
                        self.block_comment();
                    }
                    _ => break,
                }
            }

            let Some(b) = self.peek() else {
                let span = self.sp(self.pos, self.pos);
                self.tokens.push(Token {
                    tok: Tok::Eof,
                    span,
                });
                break;
            };

            let start = self.pos;
            if b == b'/' && self.peek_at(1) != Some(b'=') && self.can_start_regex() {
                self.regex_lit(start);
                continue;
            }
            match b {
                b'"' => {
                    if self.peek_at(1) == Some(b'"') && self.peek_at(2) == Some(b'"') {
                        self.triple_string(start)
                    } else {
                        self.string_lit(start)
                    }
                }
                // `b'x'`：`b` 只是前缀标记，值仍由 `char_lit` 解（含转义），再按 0..=255 收窄
                b'b' if self.peek_at(1) == Some(b'\'') => {
                    self.pos += 1;
                    self.char_lit(start, true)
                }
                b'd' if self.peek_at(1) == Some(b'`') => {
                    self.pos += 1; // 跳过前缀 `d`，让 template_lit 统一停在反引号上
                    self.template_lit(start, true, None)
                }
                b'`' => self.template_lit(start, false, None),
                b'\'' => self.char_or_label_lit(start),
                b'0'..=b'9' => self.number(start),
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => self.ident(start),
                _ => self.punct(start),
            }
        }
    }

    fn regex_lit(&mut self, start: usize) {
        // 起始 `/` 已由 `peek` 确认，pos 停在 `/` 上（`start == pos`）。
        self.pos += 1;
        let body_start = self.pos;
        let mut in_class = false;
        let mut escaped = false;
        loop {
            match self.peek() {
                None | Some(b'\n') | Some(b'\r') => {
                    let span = self.sp(start, self.pos);
                    self.diags.push(Diag::new(
                        "LX1011",
                        "正则字面量未闭合（缺少结束的 `/`）",
                        span,
                    ));
                    // 已经报过未闭合错误；用空模式恢复，避免校验器再刷一条模式诊断。
                    self.add(
                        Tok::Regex {
                            pattern: String::new(),
                            flags: String::new(),
                        },
                        start,
                    );
                    return;
                }
                Some(b'\\') => {
                    if escaped {
                        escaped = false;
                    } else {
                        escaped = true;
                    }
                    self.pos += 1;
                }
                Some(b'/') => {
                    if escaped {
                        escaped = false;
                        self.pos += 1;
                    } else if in_class {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                Some(b'[') => {
                    if !escaped && !in_class {
                        in_class = true;
                    }
                    escaped = false;
                    self.pos += 1;
                }
                Some(b']') => {
                    if !escaped && in_class {
                        in_class = false;
                    }
                    escaped = false;
                    self.pos += 1;
                }
                Some(_) => {
                    escaped = false;
                    self.pos += 1;
                }
            }
        }
        let pattern = self.src[body_start..self.pos].to_string();
        self.pos += 1; // 结束 `/`
        let flags_start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphabetic() {
                self.pos += 1;
            } else {
                break;
            }
        }
        let flags = self.src[flags_start..self.pos].to_string();
        self.add(Tok::Regex { pattern, flags }, start);
    }

    fn block_comment(&mut self) {
        let start = self.pos;
        self.pos += 2;
        let mut level = 1;
        while level > 0 {
            match (self.peek(), self.peek_at(1)) {
                (Some(b'/'), Some(b'*')) => {
                    self.pos += 2;
                    level += 1;
                }
                (Some(b'*'), Some(b'/')) => {
                    self.pos += 2;
                    level -= 1;
                }
                (Some(_), _) => {
                    self.pos += 1;
                }
                (None, _) => {
                    let span = self.sp(start, self.pos);
                    self.diags.push(Diag::new("LX0002", "块注释没有闭合", span));
                    return;
                }
            }
        }
    }

    fn ident(&mut self, start: usize) {
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = &self.src[start..self.pos];
        // C 符号 mangle 用 `__` 连接模块段（`@a::b::f` → `lx_a__b__f`），
        // 源码里再出现 `__` 就可能与 mangle 结果撞名，所以在词法层直接禁掉。
        if text.contains("__") {
            let span = self.sp(start, self.pos);
            self.diags.push(Diag::new(
                "LX0275",
                "标识符不能包含 `__`（双下划线留给编译器拼接模块路径）",
                span,
            ));
        }
        // DSL sigil：标识符后**直接**跟反引号（`xml`…``、`ui`…``，以及任意
        // 未注册前缀 `foo`…``）一律收成一个带前缀的模板记号，交给 parser 产出
        // `ExprKind::Dsl`，再由 `dsl::expand` 区分内建前缀 / 未注册前缀
        // （`LX0361`）。单字节特例 `d` 在前面已单独处理；关键字（`if` 等）、
        // `_` 和中间有空格的标识符都不算前缀，仍走普通标识符 + 模板字面量。
        let is_ident = text != "_" && keyword(text).is_none();
        if self.peek() == Some(b'`') && is_ident {
            let prefix = text.to_string();
            let mut fence = 1usize;
            while self.peek_at(fence) == Some(b'`') {
                fence += 1;
            }
            if fence >= 3 {
                self.raw_template_lit(start, fence, Some(prefix));
            } else {
                self.template_lit(start, false, Some(prefix));
            }
            return;
        }
        let tok = if text == "_" {
            Tok::Underscore
        } else {
            keyword(text).unwrap_or_else(|| Tok::Ident(text.to_string()))
        };
        self.add(tok, start);
    }

    fn number(&mut self, start: usize) {
        let mut is_float = false;

        if self.peek() == Some(b'0') {
            match self.peek_at(1) {
                Some(b'x' | b'X') => {
                    self.pos += 2;
                    self.digits(16);
                    self.int_tail(start);
                    return;
                }
                Some(b'o' | b'O') => {
                    self.pos += 2;
                    self.digits(8);
                    self.int_tail(start);
                    return;
                }
                Some(b'b' | b'B') => {
                    self.pos += 2;
                    self.digits(2);
                    self.int_tail(start);
                    return;
                }
                _ => {}
            }
        }

        self.digits(10);

        // 小数点：仅当后面紧跟数字，避免把 `1..3` 吃成浮点
        if self.peek() == Some(b'.') && self.peek_at(1).is_some_and(|b| b.is_ascii_digit()) {
            is_float = true;
            self.pos += 1;
            self.digits(10);
        }

        // 指数
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let next = self.peek_at(1);
            let next2 = self.peek_at(2);
            let signed = matches!(next, Some(b'+' | b'-'));
            let has_digit = if signed {
                next2.is_some_and(|b| b.is_ascii_digit())
            } else {
                next.is_some_and(|b| b.is_ascii_digit())
            };
            if has_digit {
                is_float = true;
                self.pos += 1;
                if signed {
                    self.pos += 1;
                }
                self.digits(10);
            }
        }

        let raw = self.src[start..self.pos].to_string();
        let suffix = self.suffix();

        if let Some(ref s) = suffix
            && FLOAT_SUFFIXES.contains(&s.as_str())
        {
            is_float = true;
        }

        let tok = if is_float {
            Tok::Float { raw, suffix }
        } else {
            Tok::Int { raw, suffix }
        };
        self.add(tok, start);
    }

    fn int_tail(&mut self, start: usize) {
        let raw = self.src[start..self.pos].to_string();
        let suffix = self.suffix();
        self.add(Tok::Int { raw, suffix }, start);
    }

    fn suffix(&mut self) -> Option<String> {
        let sstart = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        if sstart == self.pos {
            return None;
        }
        let s = self.src[sstart..self.pos].to_string();
        if !INT_SUFFIXES.contains(&s.as_str()) && !FLOAT_SUFFIXES.contains(&s.as_str()) {
            let span = self.sp(sstart, self.pos);
            self.diags
                .push(Diag::new("LX0001", format!("未知的字面量后缀 `{s}`"), span));
        }
        Some(s)
    }

    fn digits(&mut self, radix: u32) {
        while let Some(b) = self.peek() {
            let ok = match radix {
                2 => (b'0'..=b'1').contains(&b),
                8 => (b'0'..=b'7').contains(&b),
                16 => b.is_ascii_hexdigit(),
                _ => b.is_ascii_digit(),
            };
            if ok || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn string_lit(&mut self, start: usize) {
        self.pos += 1;
        let mut value = String::new();
        let mut closed = false;
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    self.pos += 1;
                    closed = true;
                    break;
                }
                b'\\' => {
                    self.pos += 1;
                    match self.escape() {
                        Some(c) => value.push(c),
                        None => break,
                    }
                }
                b'\n' => break,
                _ => {
                    let (c, len) = self.next_char();
                    value.push(c);
                    self.pos += len;
                }
            }
        }
        if !closed {
            let span = self.sp(start, self.pos);
            self.diags
                .push(Diag::new("LX0003", "字符串字面量没有闭合", span));
        }
        self.add(Tok::Str(value), start);
    }

    /// 三引号多行字符串：保留原始内容（不处理反斜杠转义），可包含换行与单个/两个引号。
    fn triple_string(&mut self, start: usize) {
        self.pos += 3;
        let content_start = self.base + self.pos;
        let mut raw = String::new();
        let mut closed = false;
        while self.peek().is_some() {
            if self.peek() == Some(b'"')
                && self.peek_at(1) == Some(b'"')
                && self.peek_at(2) == Some(b'"')
            {
                self.pos += 3;
                closed = true;
                break;
            }
            let (c, len) = self.next_char();
            raw.push(c);
            self.pos += len;
        }
        if !closed {
            let span = self.sp(start, self.pos);
            self.diags
                .push(Diag::new("LX0003", "多行字符串没有闭合", span));
        }
        self.add(
            Tok::Template {
                raw,
                content_start,
                dedent: false,
                prefix: None,
                raw_fence: false,
            },
            start,
        );
    }

    /// 反引号模板：调用时 `self.pos` 必须停在开反引号上。
    ///
    /// `raw` 始终是源码原样的字节切片（反斜杠不在这里剥），这样 DSL 里
    /// `content_start + 相对偏移` 能精确定位回宿主源码；普通模板的转义由
    /// parser 的 `template_expr` 处理，DSL 的 `\`` 逃生由 `dsl` 解析器处理。
    fn template_lit(&mut self, start: usize, dedent: bool, prefix: Option<String>) {
        self.pos += 1;
        let content_start = self.base + self.pos;
        let mut raw = String::new();
        let mut closed = false;
        while let Some(b) = self.peek() {
            match b {
                b'`' => {
                    self.pos += 1;
                    closed = true;
                    break;
                }
                b'\\' => {
                    raw.push('\\');
                    self.pos += 1;
                    if self.peek().is_some() {
                        let (c, len) = self.next_char();
                        raw.push(c);
                        self.pos += len;
                    }
                }
                // `${ ... }` 区间整体原样收下：里面的字符串/嵌套模板（含反引号）
                // 属于插值表达式，不能把外层模板提前闭合。区间内容由 parser 的
                // `template_expr_end` / DSL 解析器再按同一口径扫描。
                b'$' if self.peek_at(1) == Some(b'{') => {
                    let rest = &self.src[self.pos..];
                    if let Some(end_rel) = crate::parser::template_expr_end(rest, 2) {
                        let take = end_rel + 1;
                        raw.push_str(&self.src[self.pos..self.pos + take]);
                        self.pos += take;
                    } else {
                        let (c, len) = self.next_char();
                        raw.push(c);
                        self.pos += len;
                    }
                }
                _ => {
                    let (c, len) = self.next_char();
                    raw.push(c);
                    self.pos += len;
                }
            }
        }
        if !closed {
            let span = self.sp(start, self.pos);
            self.diags
                .push(Diag::new("LX0003", "模板字符串没有闭合", span));
        }
        self.add(
            Tok::Template {
                raw,
                content_start,
                dedent,
                prefix,
                raw_fence: false,
            },
            start,
        );
    }

    /// 原始围栏字面量：`prefix```...``` `（至少 3 个反引号）。
    ///
    /// 内容不做反斜杠转义、不解析 `${...}` 插值；紧跟开围栏的一个换行和紧贴闭围栏前
    /// 的最后一个换行/缩进空白不计入正文。调用时 `self.pos` 停在第一个反引号上。
    fn raw_template_lit(&mut self, start: usize, fence_len: usize, prefix: Option<String>) {
        self.pos += fence_len;
        // 跳过开围栏后的第一个换行，方便多行代码直接顶格书写
        if self.peek() == Some(b'\r') && self.peek_at(1) == Some(b'\n') {
            self.pos += 2;
        } else if self.peek() == Some(b'\n') {
            self.pos += 1;
        }
        let content_start = self.base + self.pos;
        let mut raw = String::new();
        let mut closed = false;
        while let Some(b) = self.peek() {
            if b == b'`' {
                let mut run = 0usize;
                while self.peek_at(run) == Some(b'`') {
                    run += 1;
                }
                if run >= fence_len {
                    self.pos += run;
                    closed = true;
                    break;
                }
                for _ in 0..run {
                    raw.push('`');
                }
                self.pos += run;
                continue;
            }
            let (c, len) = self.next_char();
            raw.push(c);
            self.pos += len;
        }
        if !closed {
            let span = self.sp(start, self.pos);
            self.diags
                .push(Diag::new("LX0003", "原始围栏字符串没有闭合", span));
        } else {
            // 去掉紧贴闭围栏前的最后一个换行（以及其所在行的缩进空白）
            if let Some(nl) = raw.rfind('\n') {
                let tail = &raw[nl + 1..];
                if tail.chars().all(|c| c == ' ' || c == '\t' || c == '\r') {
                    raw.truncate(nl);
                    if raw.ends_with('\r') {
                        raw.pop();
                    }
                }
            }
        }
        self.add(
            Tok::Template {
                raw,
                content_start,
                dedent: false,
                prefix,
                raw_fence: true,
            },
            start,
        );
    }

    /// 区分 `'x'` 字符字面量与 `'outer` 循环标签：单引号后若为 ASCII 标识符开头，
    /// 再看标识符后是否紧跟闭引号；只有紧贴闭引号（如 `'x'`）才按字符字面量走，
    /// 其余（`'outer:` / `break 'outer`）产出 `Tok::Label`。多字符加闭引号仍交给
    /// `char_lit` 报「字符字面量不合法」，避免 `'ab'` 被误当成标签。
    fn char_or_label_lit(&mut self, start: usize) {
        let mut j = 1usize;
        if let Some(b) = self.peek_at(j) {
            if b.is_ascii_alphabetic() || b == b'_' {
                j += 1;
                while let Some(c) = self.peek_at(j) {
                    if c.is_ascii_alphanumeric() || c == b'_' {
                        j += 1;
                    } else {
                        break;
                    }
                }
                if self.peek_at(j) != Some(b'\'') {
                    let name = self.src[start + 1..start + j].to_string();
                    self.pos = start + j;
                    self.add(Tok::Label(name), start);
                    return;
                }
            }
        }
        self.char_lit(start, false);
    }

    fn char_lit(&mut self, start: usize, is_byte: bool) {
        self.pos += 1;
        let mut value: Option<char> = None;
        let mut closed = false;
        loop {
            let Some(b) = self.peek() else { break };
            match b {
                b'\'' => {
                    self.pos += 1;
                    closed = true;
                    break;
                }
                b'\\' => {
                    self.pos += 1;
                    match self.escape() {
                        Some(c) if value.is_none() => value = Some(c),
                        _ => {
                            value = None;
                            break;
                        }
                    }
                }
                b'\n' => break,
                _ => {
                    let (c, len) = self.next_char();
                    if value.is_some() {
                        value = None;
                        break;
                    }
                    value = Some(c);
                    self.pos += len;
                }
            }
        }
        let span = self.sp(start, self.pos);
        match value {
            Some(c) if closed => {
                if is_byte {
                    // 字节字面量只收 0..=255：`b'中'` 是码点 0x4E2D，装不进一个字节
                    let cp = c as u32;
                    if cp > 0xFF {
                        self.diags.push(Diag::new(
                            "LX0004",
                            format!("字节字面量只能是 0..=255，`b'{c}'` 是 U+{cp:04X}"),
                            span,
                        ));
                        self.add(Tok::Byte(0), start);
                    } else {
                        self.add(Tok::Byte(cp as u8), start);
                    }
                } else {
                    self.add(Tok::Char(c), start)
                }
            }
            _ => {
                self.diags
                    .push(Diag::new("LX0004", "字符字面量不合法", span));
                let end = self.pos;
                self.tokens.push(Token {
                    tok: if is_byte {
                        Tok::Byte(0)
                    } else {
                        Tok::Char('\0')
                    },
                    span: self.sp(start, end),
                });
            }
        }
    }

    fn escape(&mut self) -> Option<char> {
        let b = self.bump()?;
        let c = match b {
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'\\' => '\\',
            b'"' => '"',
            b'\'' => '\'',
            b'0' => '\0',
            b'u' => {
                if self.bump() != Some(b'{') {
                    let span = self.sp(self.pos, self.pos);
                    self.diags
                        .push(Diag::new("LX0005", "`\\u` 后应为 `{十六进制}`", span));
                    return None;
                }
                let mut hex = String::new();
                while let Some(b) = self.peek() {
                    if b == b'}' {
                        self.pos += 1;
                        break;
                    }
                    hex.push(b as char);
                    self.pos += 1;
                }
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(c) => c,
                    None => {
                        let span = self.sp(self.pos, self.pos);
                        self.diags.push(Diag::new(
                            "LX0005",
                            format!("无效的 Unicode 转义 `\\u{{{hex}}}`"),
                            span,
                        ));
                        return None;
                    }
                }
            }
            other => {
                let span = self.sp(self.pos - 1, self.pos);
                self.diags.push(Diag::new(
                    "LX0005",
                    format!("未知的转义 `\\{}`", other as char),
                    span,
                ));
                return None;
            }
        };
        Some(c)
    }

    fn next_char(&self) -> (char, usize) {
        let rest = &self.src[self.pos..];
        let c = rest.chars().next().unwrap_or('\0');
        (c, c.len_utf8())
    }

    fn close_delim(&mut self, open: u8) {
        if self.delims.last() == Some(&open) {
            self.delims.pop();
        }
    }

    fn punct(&mut self, start: usize) {
        let b = self.bump().expect("punct 至少一个字节");
        let n = self.peek();
        let tok = match b {
            b'(' => {
                self.delims.push(b'(');
                Tok::LParen
            }
            b')' => {
                self.close_delim(b'(');
                Tok::RParen
            }
            b'[' => {
                self.delims.push(b'[');
                Tok::LBracket
            }
            b']' => {
                self.close_delim(b'[');
                Tok::RBracket
            }
            b'{' => {
                self.delims.push(b'{');
                Tok::LBrace
            }
            b'}' => {
                self.close_delim(b'{');
                Tok::RBrace
            }
            b',' => Tok::Comma,
            b';' => Tok::Semi,
            b':' => {
                if n == Some(b':') {
                    self.pos += 1;
                    Tok::ColonColon
                } else {
                    Tok::Colon
                }
            }
            b'.' => {
                if n == Some(b'.') && self.peek_at(1) == Some(b'=') {
                    self.pos += 2;
                    Tok::DotDotEq
                } else if n == Some(b'.') {
                    self.pos += 1;
                    Tok::DotDot
                } else {
                    Tok::Dot
                }
            }
            b'=' => match n {
                Some(b'=') => {
                    self.pos += 1;
                    Tok::EqEq
                }
                Some(b'>') => {
                    self.pos += 1;
                    Tok::FatArrow
                }
                _ => Tok::Eq,
            },
            b'!' => {
                if n == Some(b'=') {
                    self.pos += 1;
                    Tok::Ne
                } else {
                    Tok::Bang
                }
            }
            b'<' => {
                if n == Some(b'=') {
                    self.pos += 1;
                    Tok::Le
                } else {
                    Tok::Lt
                }
            }
            b'>' => {
                if n == Some(b'=') {
                    self.pos += 1;
                    Tok::Ge
                } else {
                    Tok::Gt
                }
            }
            b'+' => {
                if n == Some(b'=') {
                    self.pos += 1;
                    Tok::PlusEq
                } else {
                    Tok::Plus
                }
            }
            b'-' => {
                if n == Some(b'=') {
                    self.pos += 1;
                    Tok::MinusEq
                } else {
                    Tok::Minus
                }
            }
            b'*' => {
                if n == Some(b'=') {
                    self.pos += 1;
                    Tok::StarEq
                } else {
                    Tok::Star
                }
            }
            b'/' => {
                if n == Some(b'=') {
                    self.pos += 1;
                    Tok::SlashEq
                } else {
                    Tok::Slash
                }
            }
            b'%' => Tok::Percent,
            b'#' => Tok::Hash,
            b'@' => Tok::At,
            b'&' => {
                if n == Some(b'&') {
                    self.pos += 1;
                    Tok::AmpAmp
                } else {
                    Tok::Amp
                }
            }
            b'|' => {
                if n == Some(b'|') {
                    self.pos += 1;
                    Tok::PipePipe
                } else {
                    Tok::Pipe
                }
            }
            b'^' => Tok::Caret,
            b'?' => Tok::Question,
            b'~' => Tok::Tilde,
            other => {
                let span = self.sp(start, self.pos);
                self.diags.push(Diag::new(
                    "LX0006",
                    format!("无法识别的字符 `{}`", other as char),
                    span,
                ));
                return;
            }
        };
        self.add(tok, start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex_all(src: &str) -> (Vec<Token>, Vec<Diag>) {
        let mut d = Vec::new();
        let toks = lex(src, &mut d);
        (toks, d)
    }

    #[test]
    fn lexes_keywords_and_ops() {
        let (toks, diags) = lex_all("fn main() { let mut x = 1 }\n");
        assert!(diags.is_empty());
        assert!(toks.iter().any(|t| t.tok == Tok::Fn));
        assert!(toks.iter().any(|t| t.tok == Tok::Mut));
        assert!(toks.iter().any(|t| t.tok == Tok::Newline));
        assert_eq!(toks.last().unwrap().tok, Tok::Eof);
    }

    #[test]
    fn leading_dot_chain_suppresses_newline() {
        // fmt 折行的前置点链式调用：上一行表达式后的换行不产生 Newline 分隔符
        let (toks, diags) = lex_all("let x = foo()\n    .a()\nlet y = 1\n");
        assert!(diags.is_empty(), "{diags:?}");
        let newlines = toks.iter().filter(|t| t.tok == Tok::Newline).count();
        assert_eq!(newlines, 2, "foo() 后的换行应被抑制：{toks:?}");
        assert!(
            toks.windows(2)
                .all(|w| !(w[0].tok == Tok::Newline && w[1].tok == Tok::Dot)),
            "Newline 后不应出现链式续行点号：{toks:?}"
        );
    }

    #[test]
    fn suppresses_newline_inside_parens() {
        let (toks, _) = lex_all("f(\n1,\n2\n)\n");
        let newlines = toks.iter().filter(|t| t.tok == Tok::Newline).count();
        assert_eq!(newlines, 1, "只有参数表之后那一个换行");
    }

    #[test]
    fn keeps_newlines_inside_block_nested_in_parens() {
        let (toks, _) = lex_all("each((x) => {\n    println(x)\n    println(x)\n})\n");
        let newlines = toks.iter().filter(|t| t.tok == Tok::Newline).count();
        assert_eq!(newlines, 4, "块内外四行换行都要保留");
    }

    #[test]
    fn lexes_numbers() {
        let (toks, diags) = lex_all("0xFF 1_000 42i64 1.5 1e9 1..3 1.5f32");
        assert!(diags.is_empty(), "{diags:?}");
        assert!(matches!(toks[0].tok, Tok::Int { ref raw, .. } if raw == "0xFF"));
        assert!(toks.iter().any(|t| t.tok == Tok::DotDot));
    }

    #[test]
    fn lexes_escaped_string() {
        let (toks, diags) = lex_all(r#""a\nb\u{1F600}""#);
        assert!(diags.is_empty());
        match &toks[0].tok {
            Tok::Str(s) => assert_eq!(s, "a\nb😀"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn lexes_template_and_multiline_string() {
        let (toks, diags) = lex_all("`hi ${name}`\n\"\"\"a\nb\"\"\"");
        assert!(diags.is_empty(), "{diags:?}");
        match &toks[0].tok {
            Tok::Template { raw, .. } => assert_eq!(raw, "hi ${name}"),
            other => panic!("{other:?}"),
        }
        assert!(
            toks.iter().any(|t| matches!(
                &t.tok,
                Tok::Template { raw, .. } if raw == "a\nb"
            )),
            "应保留三引号内的换行：{toks:?}"
        );
    }

    #[test]
    fn lexes_dsl_prefixes_including_unknown() {
        // 内建前缀与未注册前缀都收成带前缀的模板；`d` 仍是 dedent（无前缀）；
        // 空格隔开、关键字、`_` 不算前缀。
        let (toks, diags) = lex_all("xml`<a/>` ui`<X/>` foo`a ${x}` d`\n  y`");
        assert!(diags.is_empty(), "{diags:?}");
        let tmpl: Vec<(&str, Option<&str>, bool)> = toks
            .iter()
            .filter_map(|t| match &t.tok {
                Tok::Template {
                    prefix,
                    dedent,
                    raw,
                    ..
                } => Some((raw.as_str(), prefix.as_deref(), *dedent)),
                _ => None,
            })
            .collect();
        assert_eq!(
            tmpl,
            vec![
                ("<a/>", Some("xml"), false),
                ("<X/>", Some("ui"), false),
                ("a ${x}", Some("foo"), false),
                ("\n  y", None, true),
            ]
        );

        let (toks, diags) = lex_all("foo `a` _`b` if`c`");
        assert!(diags.is_empty(), "{diags:?}");
        assert!(matches!(&toks[0].tok, Tok::Ident(s) if s == "foo"));
        assert!(matches!(&toks[1].tok, Tok::Template { prefix: None, .. }));
        assert_eq!(toks[2].tok, Tok::Underscore);
        assert!(matches!(&toks[3].tok, Tok::Template { prefix: None, .. }));
        assert_eq!(toks[4].tok, Tok::If);
        assert!(matches!(&toks[5].tok, Tok::Template { prefix: None, .. }));
    }

    #[test]
    fn lexes_hash_for_attributes() {
        let (toks, diags) = lex_all("#[test]\nfn t() {}\n");
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(toks[0].tok, Tok::Hash);
        assert_eq!(toks[1].tok, Tok::LBracket);
    }

    #[test]
    fn rejects_double_underscore_in_identifiers() {
        let (_, diags) = lex_all("fn my__f() { let a_b = 1 }\n");
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].code, "LX0275");
    }

    #[test]
    fn reports_unterminated_string() {
        let (_, diags) = lex_all("\"abc");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].code, "LX0003");
    }
}
