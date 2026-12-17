//! 编译期整数求值：定长数组长度 `[T; N]` 与重复次数 `[x; n]` 共用一条规则。
//!
//! 这两处以前只认整数字面量（`ExprKind::Int`），其它形态静默退化：sema 把
//! `[x; N]` 算成 `[T; 0]`、codegen 把长度发成 `None`，症状是 `lx check` 绿而
//! `lx run` 挂在 `cc`（`initializing 'int32_t' with 'int32_t[3]'`）。现在统一在
//! 这里求值，求不出就报错，不放行到 C 编译器。
//!
//! 可求值的形态：整数字面量（十进制 / `0x` / `0o` / `0b`，下划线随便加）、
//! 引用顶层 `const`（可前向、可递归）、一元 `-`、`+ - * / % << >> & | ^`、
//! 括号、以及整数类型的 `as`。调用、下标、字段访问、比较与逻辑运算一律拒绝。
//!
//! 求值用 `i128` 做，避免中间值在 `usize`/`i64` 边界上提前溢出；范围检查
//! （长度必须 > 0）交给调用方。

use crate::ast::{BinOp, Expr, ExprKind, Type, UnOp};
use std::collections::HashMap;

/// 一个顶层常量的初值，连同它**声明所在模块**的路径——初值里的裸名字要按声明处
/// 的模块视角解析，而不是使用处的。
#[derive(Debug, Clone)]
pub struct ConstDef {
    pub ctx: Vec<String>,
    pub value: Expr,
}

/// 顶层常量初值表 + 解析它们所需的包前缀。
#[derive(Debug, Clone, Default)]
pub struct ConstInits {
    pub defs: HashMap<String, ConstDef>,
    pub pkg_prefixes: Vec<String>,
    /// `use` 绑定：绑定名 → 绝对键段（`bodies` 阶段后才有，可能为空）
    pub use_bindings: HashMap<String, Vec<String>>,
}

impl ConstInits {
    pub fn insert(&mut self, key: String, ctx: Vec<String>, value: Expr) {
        self.defs.insert(key, ConstDef { ctx, value });
    }

    /// `ctx` 模块里写 `segs` 时可能的绝对键，由近及远。
    pub fn candidate_keys(&self, ctx: &[String], segs: &[String]) -> Vec<String> {
        let Some(head) = segs.first() else {
            return Vec::new();
        };
        let floor = self.pkg_root_len(ctx);
        match head.as_str() {
            "@" => vec![join(&[&ctx[..floor], &segs[1..]].concat())],
            "self" => vec![join(&[ctx, &segs[1..]].concat())],
            "super" => {
                let n = segs.iter().take_while(|s| s.as_str() == "super").count();
                let mut base = ctx.to_vec();
                for _ in 0..n {
                    if base.len() > floor {
                        base.pop();
                    }
                }
                vec![join(&[&base, &segs[n..]].concat())]
            }
            _ => {
                let mut out = Vec::new();
                for i in (floor..=ctx.len()).rev() {
                    let mut v = ctx[..i].to_vec();
                    v.extend_from_slice(segs);
                    out.push(v.join("::"));
                }
                if segs.len() == 1 {
                    if let Some(p) = self.use_bindings.get(&segs[0]) {
                        out.push(p.join("::"));
                    }
                }
                if floor > 0 && matches!(head.as_str(), "core" | "Result" | "Option") {
                    out.push(join(segs));
                }
                out
            }
        }
    }

    fn pkg_root_len(&self, ctx: &[String]) -> usize {
        let mut best = 0;
        for p in &self.pkg_prefixes {
            let n = p.split("::").count();
            if n > best && n <= ctx.len() && p.split("::").zip(ctx).all(|(a, b)| a == b) {
                best = n;
            }
        }
        best
    }

    /// 求一个**必须**是整数的表达式。错误信息是给用户看的短句。
    pub fn eval(&self, e: &Expr, ctx: &[String]) -> Result<i128, String> {
        let mut stack = Vec::new();
        self.eval_at(e, ctx, &mut stack)
    }

    /// 求一个字符串常量表达式：字符串字面量、括号、字符串常量引用、`+` 拼接。
    pub fn eval_str(
        &self,
        e: &Expr,
        ctx: &[String],
        stack: &mut Vec<String>,
    ) -> Result<String, String> {
        match &e.kind {
            ExprKind::Str(s) => Ok(s.clone()),
            ExprKind::Group(inner) => self.eval_str(inner, ctx, stack),
            ExprKind::Binary { op, lhs, rhs } if matches!(op, BinOp::Add) => {
                let a = self.eval_str(lhs, ctx, stack)?;
                let b = self.eval_str(rhs, ctx, stack)?;
                Ok(a + &b)
            }
            ExprKind::Path(p) => {
                let Some(key) = self
                    .candidate_keys(ctx, p)
                    .into_iter()
                    .find(|k| self.defs.contains_key(k))
                else {
                    return Err(format!("未知常量 `{}`", p.join("::")));
                };
                if stack.iter().any(|k| k == &key) {
                    return Err(format!("常量 `{}` 循环引用", p.join("::")));
                }
                let Some(def) = self.defs.get(&key) else {
                    return Err(format!("未知常量 `{}`", p.join("::")));
                };
                stack.push(key);
                let r = self.eval_str(&def.value, &def.ctx, stack);
                stack.pop();
                r
            }
            _ => Err("不是字符串字面量或字符串常量".to_string()),
        }
    }

    fn eval_at(&self, e: &Expr, ctx: &[String], stack: &mut Vec<String>) -> Result<i128, String> {
        match &e.kind {
            ExprKind::Int { raw, .. } => {
                parse_int(raw).ok_or_else(|| format!("`{raw}` 不是可解析的整数"))
            }
            ExprKind::Group(inner) => self.eval_at(inner, ctx, stack),
            ExprKind::Unary { op, expr } => match op {
                UnOp::Neg => self.eval_at(expr, ctx, stack).map(|v| -v),
                _ => Err("一元 `!` / `&` / 解引用不是整数".to_string()),
            },
            ExprKind::Binary { op, lhs, rhs } => {
                let a = self.eval_at(lhs, ctx, stack)?;
                let b = self.eval_at(rhs, ctx, stack)?;
                bin(*op, a, b)
            }
            ExprKind::Cast { expr, ty } => {
                if is_int_ty(ty) {
                    self.eval_at(expr, ctx, stack)
                } else {
                    Err("`as` 的目标类型必须是整数".to_string())
                }
            }
            ExprKind::Path(p) => {
                let Some(key) = self
                    .candidate_keys(ctx, p)
                    .into_iter()
                    .find(|k| self.defs.contains_key(k))
                else {
                    return Err(format!("`{}` 不是顶层常量", p.join("::")));
                };
                if stack.iter().any(|k| k == &key) {
                    return Err(format!("常量 `{key}` 循环引用"));
                }
                let def = &self.defs[&key];
                stack.push(key);
                let v = self.eval_at(&def.value, &def.ctx, stack);
                stack.pop();
                v
            }
            _ => Err(
                "该表达式不是编译期整数（只支持字面量、顶层 `const`、`-`、算术/位运算与整数 `as`）"
                    .to_string(),
            ),
        }
    }
}

fn join(parts: &[String]) -> String {
    parts.join("::")
}

/// 字面量 → 值。支持前缀基数与任意位置的下划线；后缀（`1i64`）不影响数值。
pub fn parse_int(raw: &str) -> Option<i128> {
    let s: String = raw.chars().filter(|c| *c != '_').collect();
    let (digits, radix) = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        (h, 16)
    } else if let Some(o) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
        (o, 8)
    } else if let Some(b) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        (b, 2)
    } else {
        (s.as_str(), 10)
    };
    // 词法已把后缀拆进 `suffix`，这里再截一次，容忍 `42usize` 这种整串形态
    let digits: String = digits.chars().take_while(|c| c.is_digit(radix)).collect();
    if digits.is_empty() {
        return None;
    }
    i128::from_str_radix(&digits, radix).ok()
}

fn is_int_ty(t: &Type) -> bool {
    match t {
        Type::Path { path, args } if args.is_empty() => matches!(
            path.last().map(|s| s.as_str()),
            Some("i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize")
        ),
        _ => false,
    }
}

fn bin(op: BinOp, a: i128, b: i128) -> Result<i128, String> {
    let v = match op {
        BinOp::Add => a.checked_add(b),
        BinOp::Sub => a.checked_sub(b),
        BinOp::Mul => a.checked_mul(b),
        BinOp::Div => {
            if b == 0 {
                return Err("除以零".to_string());
            }
            a.checked_div(b)
        }
        BinOp::Rem => {
            if b == 0 {
                return Err("对零取余".to_string());
            }
            a.checked_rem(b)
        }
        BinOp::Shl => {
            if !(0..128).contains(&b) {
                return Err(format!("移位位数 `{b}` 超出可求值范围"));
            }
            a.checked_shl(b as u32)
        }
        BinOp::Shr => {
            if !(0..128).contains(&b) {
                return Err(format!("移位位数 `{b}` 超出可求值范围"));
            }
            a.checked_shr(b as u32)
        }
        BinOp::BitAnd => Some(a & b),
        BinOp::BitOr => Some(a | b),
        BinOp::BitXor => Some(a ^ b),
        BinOp::Eq
        | BinOp::Ne
        | BinOp::Lt
        | BinOp::Le
        | BinOp::Gt
        | BinOp::Ge
        | BinOp::And
        | BinOp::Or => {
            return Err("比较 / 逻辑运算的结果是 `bool`，不是整数".to_string());
        }
    };
    v.ok_or_else(|| "整数运算溢出".to_string())
}

#[cfg(test)]
mod tests {
    use super::parse_int;

    #[test]
    fn parses_bases_and_underscores() {
        assert_eq!(parse_int("42"), Some(42));
        assert_eq!(parse_int("1_000"), Some(1000));
        assert_eq!(parse_int("0xFF"), Some(255));
        assert_eq!(parse_int("0b1010"), Some(10));
        assert_eq!(parse_int("0o17"), Some(15));
        assert_eq!(parse_int("12usize"), Some(12));
        assert_eq!(parse_int("abc"), None);
    }
}
