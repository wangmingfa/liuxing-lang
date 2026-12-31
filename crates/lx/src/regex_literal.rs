//! 正则字面量 `/pattern/flags` 的编译期语法校验。
//!
//! 这里只做「模式是否合法」的轻量检查（不生成字节码），让非法字面量在
//! `lx check`/`lx build` 阶段就报 `LX1011`；真正执行由 `core/regex.lx` 的
//! 运行时解析器 + Thompson NFA + Pike VM 完成。两套解析器共享同一语法口径，
//! 错误消息与字节偏移保持一致（见 `docs/design/流星语言正则表达式设计-v2.md`）。

/// 校验结果错误：`in_flags` 为真时 `offset` 是 flags 串内字节偏移，
/// 否则是 pattern 模式体内字节偏移。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegexLiteralError {
    pub offset: usize,
    pub message: String,
    pub in_flags: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AtomKind {
    Anchor,
    Other,
}

struct Validator<'a> {
    pattern: &'a str,
    chars: Vec<char>,
    starts: Vec<usize>,
    pos: usize,
    groups: usize,
    depth: usize,
    expansions: usize,
}

impl<'a> Validator<'a> {
    fn offset_at(&self, pos: usize) -> usize {
        if pos < self.starts.len() {
            self.starts[pos]
        } else {
            self.pattern.len()
        }
    }

    fn err<T>(&self, pos: usize, msg: impl Into<String>) -> Result<T, RegexLiteralError> {
        Err(RegexLiteralError {
            offset: self.offset_at(pos),
            message: msg.into(),
            in_flags: false,
        })
    }

    fn parse_alt(&mut self) -> Result<(), RegexLiteralError> {
        self.parse_seq()?;
        while self.pos < self.chars.len() && self.chars[self.pos] == '|' {
            self.pos += 1;
            self.parse_seq()?;
        }
        Ok(())
    }

    fn parse_seq(&mut self) -> Result<(), RegexLiteralError> {
        while self.pos < self.chars.len() {
            let c = self.chars[self.pos];
            if c == '|' || c == ')' {
                break;
            }
            self.parse_repeat()?;
        }
        Ok(())
    }

    fn parse_repeat(&mut self) -> Result<(), RegexLiteralError> {
        let kind = self.parse_atom()?;
        if self.pos >= self.chars.len() {
            return Ok(());
        }
        let q = self.chars[self.pos];
        let qpos = self.pos;
        let mut minv: usize = 0;
        let mut maxv: i64 = -1;
        let mut has_q = true;
        match q {
            '*' => {
                minv = 0;
                maxv = -1;
                self.pos += 1;
            }
            '+' => {
                minv = 1;
                maxv = -1;
                self.pos += 1;
            }
            '?' => {
                minv = 0;
                maxv = 1;
                self.pos += 1;
            }
            '{' => {
                let (a, b) = self.parse_bounds()?;
                minv = a;
                maxv = b;
            }
            _ => {
                has_q = false;
            }
        }
        if !has_q {
            return Ok(());
        }
        if kind == AtomKind::Anchor {
            return self.err(qpos, "锚点不能使用量词");
        }
        if self.pos < self.chars.len() && self.chars[self.pos] == '?' {
            self.pos += 1;
        }
        if self.pos < self.chars.len() {
            let nxt = self.chars[self.pos];
            if matches!(nxt, '*' | '+' | '?' | '{') {
                return self.err(self.pos, "量词后不能再接量词");
            }
        }
        let add: usize = if maxv < 0 { minv + 1 } else { maxv as usize };
        self.expansions += add;
        if self.expansions > 32768 {
            return self.err(qpos, "正则程序过长：量词展开超过上限 32768");
        }
        Ok(())
    }

    fn parse_bounds(&mut self) -> Result<(usize, i64), RegexLiteralError> {
        let start_pos = self.pos;
        self.pos += 1;
        if self.pos >= self.chars.len() || !self.chars[self.pos].is_ascii_digit() {
            return self.err(start_pos, "非法量词：{ 后需要数字");
        }
        let mut m: usize = 0;
        while self.pos < self.chars.len() && self.chars[self.pos].is_ascii_digit() {
            m = m * 10 + (self.chars[self.pos] as u32 - 48) as usize;
            if m > 1024 {
                return self.err(start_pos, "量词上界不能超过 1024");
            }
            self.pos += 1;
        }
        let mut nval: i64 = m as i64;
        if self.pos < self.chars.len() && self.chars[self.pos] == ',' {
            self.pos += 1;
            if self.pos < self.chars.len() && self.chars[self.pos].is_ascii_digit() {
                let mut n: i64 = 0;
                while self.pos < self.chars.len() && self.chars[self.pos].is_ascii_digit() {
                    n = n * 10 + (self.chars[self.pos] as u32 - 48) as i64;
                    if n > 1024 {
                        return self.err(start_pos, "量词上界不能超过 1024");
                    }
                    self.pos += 1;
                }
                nval = n;
            } else {
                nval = -1;
            }
        }
        if self.pos >= self.chars.len() || self.chars[self.pos] != '}' {
            return self.err(start_pos, "非法量词：缺少 }");
        }
        self.pos += 1;
        if nval >= 0 && (m as i64) > nval {
            return self.err(start_pos, "量词下界不能大于上界");
        }
        Ok((m, nval))
    }

    fn parse_atom(&mut self) -> Result<AtomKind, RegexLiteralError> {
        if self.pos >= self.chars.len() {
            return Ok(AtomKind::Other);
        }
        let c = self.chars[self.pos];
        let start_pos = self.pos;
        match c {
            '(' => {
                self.pos += 1;
                self.depth += 1;
                if self.depth > 64 {
                    return self.err(start_pos, "括号嵌套超过上限 64");
                }
                if self.pos < self.chars.len() && self.chars[self.pos] == '?' {
                    if self.pos + 1 < self.chars.len() && self.chars[self.pos + 1] == ':' {
                        self.pos += 2;
                    } else {
                        return self.err(start_pos, "不支持的正则扩展语法");
                    }
                } else {
                    self.groups += 1;
                    if self.groups > 64 {
                        return self.err(start_pos, "捕获组数量超过上限 64");
                    }
                }
                self.parse_alt()?;
                if self.pos >= self.chars.len() || self.chars[self.pos] != ')' {
                    return self.err(start_pos, "缺少匹配的 ')'");
                }
                self.pos += 1;
                self.depth -= 1;
                Ok(AtomKind::Other)
            }
            '[' => {
                self.parse_class()?;
                Ok(AtomKind::Other)
            }
            '\\' => self.parse_escape(),
            '^' => {
                self.pos += 1;
                Ok(AtomKind::Anchor)
            }
            '$' => {
                self.pos += 1;
                Ok(AtomKind::Anchor)
            }
            '.' => {
                self.pos += 1;
                Ok(AtomKind::Other)
            }
            '*' | '+' | '?' => self.err(start_pos, "量词前面缺少可重复的表达式"),
            '{' | '}' => self.err(start_pos, "非法量词或未转义的 '}'"),
            ']' => self.err(start_pos, "未匹配的 ']'"),
            _ => {
                self.pos += 1;
                Ok(AtomKind::Other)
            }
        }
    }

    fn parse_escape(&mut self) -> Result<AtomKind, RegexLiteralError> {
        let esc_pos = self.pos;
        self.pos += 1;
        if self.pos >= self.chars.len() {
            return self.err(esc_pos, "转义符后缺少字符");
        }
        let e = self.chars[self.pos];
        self.pos += 1;
        match e {
            'd' | 'D' | 'w' | 'W' | 's' | 'S' => Ok(AtomKind::Other),
            'b' | 'B' => Ok(AtomKind::Other),
            'n' | 'r' | 't' | 'f' | 'v' | '0' => Ok(AtomKind::Other),
            'x' => {
                self.parse_hex(2, esc_pos)?;
                Ok(AtomKind::Other)
            }
            'u' => {
                self.parse_u(esc_pos)?;
                Ok(AtomKind::Other)
            }
            '1'..='9' => self.err(esc_pos, "不支持反向引用"),
            'a'..='z' | 'A'..='Z' => self.err(esc_pos, format!("未知转义序列: \\{e}")),
            _ => Ok(AtomKind::Other),
        }
    }

    fn parse_hex(&mut self, count: usize, esc_pos: usize) -> Result<u32, RegexLiteralError> {
        let mut v: u32 = 0;
        for _ in 0..count {
            if self.pos >= self.chars.len() {
                return self.err(esc_pos, "十六进制转义长度不足");
            }
            let d = self.chars[self.pos].to_digit(16);
            let Some(d) = d else {
                return self.err(self.pos, "非法十六进制数字");
            };
            v = v * 16 + d;
            self.pos += 1;
        }
        Ok(v)
    }

    fn parse_u(&mut self, esc_pos: usize) -> Result<u32, RegexLiteralError> {
        let mut v: u32 = 0;
        if self.pos < self.chars.len() && self.chars[self.pos] == '{' {
            self.pos += 1;
            let mut ndig = 0usize;
            while self.pos < self.chars.len() && self.chars[self.pos] != '}' {
                let d = self.chars[self.pos].to_digit(16);
                let Some(d) = d else {
                    return self.err(self.pos, "非法十六进制数字");
                };
                v = v * 16 + d;
                ndig += 1;
                if ndig > 6 || v > 0x10FFFF {
                    return self.err(esc_pos, "Unicode 码点超出范围");
                }
                self.pos += 1;
            }
            if ndig == 0 || self.pos >= self.chars.len() || self.chars[self.pos] != '}' {
                return self.err(esc_pos, "非法 \\u{...} 转义");
            }
            self.pos += 1;
        } else {
            v = self.parse_hex(4, esc_pos)?;
        }
        if v > 0x10FFFF || (0xD800..=0xDFFF).contains(&v) {
            return self.err(esc_pos, "Unicode 码点超出范围");
        }
        Ok(v)
    }

    fn parse_class(&mut self) -> Result<(), RegexLiteralError> {
        let start_pos = self.pos;
        self.pos += 1;
        if self.pos < self.chars.len() && self.chars[self.pos] == '^' {
            self.pos += 1;
        }
        let mut first = true;
        let mut closed = false;
        while self.pos < self.chars.len() {
            let c = self.chars[self.pos];
            if c == ']' && !first {
                self.pos += 1;
                closed = true;
                break;
            }
            first = false;
            let (lo, special) = self.class_endpoint()?;
            if special {
                continue;
            }
            if self.pos < self.chars.len()
                && self.chars[self.pos] == '-'
                && self.pos + 1 < self.chars.len()
                && self.chars[self.pos + 1] != ']'
            {
                self.pos += 1;
                let (hi, hspecial) = self.class_endpoint()?;
                if hspecial {
                    return self.err(self.pos - 1, "字符类范围的端点不能是特殊类");
                }
                if hi < lo {
                    return self.err(self.pos - 1, "字符类范围反转");
                }
            }
        }
        if !closed {
            return self.err(start_pos, "字符类未闭合");
        }
        Ok(())
    }

    /// 返回 (码点值, 是否为特殊类转义 \d/\w/\s 等)。
    fn class_endpoint(&mut self) -> Result<(u32, bool), RegexLiteralError> {
        let c = self.chars[self.pos];
        if c != '\\' {
            self.pos += 1;
            return Ok((c as u32, false));
        }
        let esc_pos = self.pos;
        self.pos += 1;
        if self.pos >= self.chars.len() {
            return self.err(esc_pos, "转义符后缺少字符");
        }
        let e = self.chars[self.pos];
        self.pos += 1;
        match e {
            'd' | 'D' | 'w' | 'W' | 's' | 'S' => Ok((0, true)),
            'n' => Ok((10, false)),
            'r' => Ok((13, false)),
            't' => Ok((9, false)),
            'f' => Ok((12, false)),
            'v' => Ok((11, false)),
            '0' => Ok((0, false)),
            'x' => Ok((self.parse_hex(2, esc_pos)?, false)),
            'u' => Ok((self.parse_u(esc_pos)?, false)),
            '1'..='9' => self.err(esc_pos, "不支持反向引用"),
            'a'..='z' | 'A'..='Z' => self.err(esc_pos, format!("未知转义序列: \\{e}")),
            _ => Ok((e as u32, false)),
        }
    }
}

/// 校验正则字面量。`pattern` 为去掉两侧 `/` 的原始模式体，`flags` 为原样标志串。
pub fn validate(pattern: &str, flags: &str) -> Result<(), RegexLiteralError> {
    // flags：只允许 i/m/s/g，不得重复
    let mut seen_i = false;
    let mut seen_m = false;
    let mut seen_s = false;
    let mut seen_g = false;
    for (off, c) in flags.char_indices() {
        let seen = match c {
            'i' => &mut seen_i,
            'm' => &mut seen_m,
            's' => &mut seen_s,
            'g' => &mut seen_g,
            _ => {
                return Err(RegexLiteralError {
                    offset: off,
                    message: format!("未知的正则标志: {c}"),
                    in_flags: true,
                });
            }
        };
        if *seen {
            return Err(RegexLiteralError {
                offset: off,
                message: format!("重复的标志: {c}"),
                in_flags: true,
            });
        }
        *seen = true;
    }

    let mut chars = Vec::new();
    let mut starts = Vec::new();
    for (off, c) in pattern.char_indices() {
        chars.push(c);
        starts.push(off);
    }
    let mut v = Validator {
        pattern,
        chars,
        starts,
        pos: 0,
        groups: 0,
        depth: 0,
        expansions: 0,
    };
    v.parse_alt()?;
    if v.pos < v.chars.len() {
        return v.err(v.pos, "多余的 ')'");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(p: &str) {
        assert!(
            validate(p, "").is_ok(),
            "应合法: {p} -> {:?}",
            validate(p, "")
        );
    }

    fn bad(p: &str, off: usize, needle: &str) {
        let e = validate(p, "").expect_err(p);
        assert_eq!(e.offset, off, "偏移不符: {p} -> {e:?}");
        assert!(e.message.contains(needle), "消息不符: {p} -> {e:?}");
    }

    #[test]
    fn valid_patterns() {
        for p in ["", "a", "\\d+", "[a-zA-Z0-9_]", "(a|b)*?", "(?:x)(y)\\1"] {
            if p == "(?:x)(y)\\1" {
                let e = validate(p, "").unwrap_err();
                assert!(e.message.contains("反向引用"));
            } else {
                ok(p);
            }
        }
        ok("(?:(a)|b){1,3}?");
        ok("\\x41\\u0042\\u{1F600}");
        ok("[\\]\\-a-z]");
        ok("[]a]"); // 类首 ] 按字面量，后面还有闭合 ]
        ok("a{2,4}");
        ok("^a$");
        ok("\\bword\\B");
    }

    #[test]
    fn invalid_patterns_have_offsets() {
        bad("(", 0, "缺少匹配的 ')'");
        bad("a)", 1, "多余的 ')'");
        bad("[z-a]", 3, "字符类范围反转");
        bad("\\q", 0, "未知转义");
        bad("(?=a)", 0, "扩展");
        bad("a**", 2, "量词");
        bad("^*", 1, "锚点");
        bad("a{2,1}", 1, "下界");
        bad("a{foo}", 1, "量词");
        bad("[abc", 0, "未闭合");
        bad("\\1", 0, "反向引用");
    }

    #[test]
    fn flags_validation() {
        assert!(validate("a", "gims").is_ok());
        let e = validate("a", "gg").unwrap_err();
        assert!(e.in_flags && e.offset == 1 && e.message.contains("重复"));
        let e = validate("a", "z").unwrap_err();
        assert!(e.in_flags && e.offset == 0 && e.message.contains("未知"));
    }
}
