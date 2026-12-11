//! 依赖版本号与版本要求（C16）。
//!
//! 只支持语义化版本里够用的一小撮写法（没有仓库，版本只用于兼容性校验）：
//!
//! - 版本号：`1.2.3`（必须是三段）
//! - 要求：`*`、`1.2.3`（等价 `^1.2.3`）、`^1.2`、`~1.2.3`、`=1.2.3`、
//!   `>=1.2`、`>1.2`、`<=1.2`、`<1.2`、`1.*`、`1.2.*`，多个条件用 `,` 连接表示「且」
//!
//! 与 Cargo 一致：`^0.2.3` 允许到 `<0.3.0`，`^0.0.3` 只允许 `0.0.3`。

use std::fmt;

/// 语义化版本 `major.minor.patch`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    pub fn parse(text: &str) -> Option<Version> {
        let t = text.trim();
        let mut it = t.split('.');
        let major = it.next()?.parse().ok()?;
        let minor = it.next().unwrap_or("0").parse().ok()?;
        let patch = it.next().unwrap_or("0").parse().ok()?;
        if it.next().is_some() {
            return None;
        }
        Some(Version {
            major,
            minor,
            patch,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// 单个比较条件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Exact,
    Caret,
    Tilde,
    Gt,
    Ge,
    Lt,
    Le,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bound {
    op: Op,
    v: Version,
    /// 写的是 `1.*` / `1.2.*` 这种，`v` 里缺的段按 0 补
    wildcard: bool,
}

/// 版本要求：若干条件的「且」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Req {
    bounds: Vec<Bound>,
    /// 原文，用于报错和锁文件
    pub text: String,
}

impl Req {
    /// 解析要求；语法不对返回 `None`（调用方报 `LX0278`）。
    pub fn parse(text: &str) -> Option<Req> {
        let t = text.trim();
        if t.is_empty() {
            return None;
        }
        if t == "*" || t.eq_ignore_ascii_case("x") {
            return Some(Req {
                bounds: Vec::new(),
                text: t.to_string(),
            });
        }
        let mut bounds = Vec::new();
        for part in t.split(',') {
            let p = part.trim();
            if p.is_empty() {
                return None;
            }
            bounds.push(parse_bound(p)?);
        }
        Some(Req {
            bounds,
            text: t.to_string(),
        })
    }

    /// `v` 是否满足要求。
    pub fn matches(&self, v: &Version) -> bool {
        self.bounds.iter().all(|b| bound_ok(b, v))
    }
}

fn parse_bound(part: &str) -> Option<Bound> {
    let (op, rest) = if let Some(r) = part.strip_prefix(">=") {
        (Op::Ge, r)
    } else if let Some(r) = part.strip_prefix("<=") {
        (Op::Le, r)
    } else if let Some(r) = part.strip_prefix('>') {
        (Op::Gt, r)
    } else if let Some(r) = part.strip_prefix('<') {
        (Op::Lt, r)
    } else if let Some(r) = part.strip_prefix('=') {
        (Op::Exact, r)
    } else if let Some(r) = part.strip_prefix('^') {
        (Op::Caret, r)
    } else if let Some(r) = part.strip_prefix('~') {
        (Op::Tilde, r)
    } else {
        (Op::Caret, part)
    };
    let rest = rest.trim();
    let wildcard = rest.ends_with(".*") || rest.ends_with('.');
    let core = rest.trim_end_matches('*').trim_end_matches('.');
    let v = Version::parse(core)?;
    // `1.*` / `1.2.*` 只可能是「从这一段往上」，按 caret 处理最直观
    let op = if wildcard {
        match op {
            Op::Caret => Op::Caret,
            _ => return None,
        }
    } else {
        op
    };
    Some(Bound { op, v, wildcard })
}

fn bound_ok(b: &Bound, v: &Version) -> bool {
    match b.op {
        Op::Exact => v == &b.v,
        Op::Gt => v > &b.v,
        Op::Ge => v >= &b.v,
        Op::Lt => v < &b.v,
        Op::Le => v <= &b.v,
        Op::Tilde => {
            // ~1.2.3 → >=1.2.3 <1.3.0；~1.2 → >=1.2.0 <1.3.0；~1 → >=1.0.0 <2.0.0
            if v < &b.v {
                return false;
            }
            if b.wildcard {
                // `~1.*` 当 `1.*` 处理
                return v.major == b.v.major;
            }
            v.major == b.v.major && v.minor == b.v.minor
        }
        Op::Caret => {
            if v < &b.v {
                return false;
            }
            // 与 Cargo 一致：第一个非零段决定上界
            if b.v.major > 0 {
                v.major == b.v.major
            } else if b.v.minor > 0 {
                v.major == 0 && v.minor == b.v.minor
            } else if b.wildcard {
                v.major == 0
            } else {
                v.major == 0 && v.minor == 0 && v.patch == b.v.patch
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn ok(req: &str, ver: &str) -> bool {
        Req::parse(req).unwrap().matches(&v(ver))
    }

    #[test]
    fn caret_follows_cargo_rules() {
        assert!(ok("^1.2.3", "1.9.0"));
        assert!(!ok("^1.2.3", "2.0.0"));
        assert!(!ok("^1.2.3", "1.2.2"));
        assert!(ok("^0.2.3", "0.2.9"));
        assert!(!ok("^0.2.3", "0.3.0"));
        assert!(ok("^0.0.3", "0.0.3"));
        assert!(!ok("^0.0.3", "0.0.4"));
        // 裸版本号等价 caret
        assert!(ok("1.2", "1.9.9"));
        assert!(!ok("1.2", "2.0.0"));
    }

    #[test]
    fn tilde_and_comparators() {
        assert!(ok("~1.2.3", "1.2.9"));
        assert!(!ok("~1.2.3", "1.3.1"));
        assert!(ok(">=1.2, <2", "1.9.0"));
        assert!(!ok(">=1.2, <2", "2.0.0"));
        assert!(ok("=1.2.3", "1.2.3"));
        assert!(!ok("=1.2.3", "1.2.4"));
        assert!(ok("*", "9.9.9"));
    }

    #[test]
    fn wildcards() {
        assert!(ok("1.*", "1.4.0"));
        assert!(!ok("1.*", "2.0.0"));
        assert!(ok("1.2.*", "1.2.7"));
    }

    #[test]
    fn rejects_garbage() {
        assert!(Req::parse("").is_none());
        assert!(Req::parse("^abc").is_none());
        assert!(Req::parse(">=1.2.3.4").is_none());
        assert!(Version::parse("1.2.3.4").is_none());
    }
}
