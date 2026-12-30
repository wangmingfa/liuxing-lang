//! `match` 范围模式（闭区间 `1..=4`、半开 `1..4`、开上界 `4..`、无下界 `..4`/`..=4`）端到端回归。
//!
//! 覆盖整数/字符范围、半开与开上界、负数、`|` 组合、守卫、`as` 绑定、嵌套模式，
//! 以及非 `match` 位置、浮点、空范围、越界/负无符号边界、后缀不匹配等诊断。

use std::process::Command;

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn write_temp(name: &str, src: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("lx-matchrange-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

fn check(name: &str, src: &str) -> (bool, String) {
    let p = write_temp(name, src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    (out.status.success(), err)
}

fn run(name: &str, src: &str) -> String {
    let p = write_temp(name, src);
    let out = run_lx(&["run", p.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let _ = std::fs::remove_file(&p);
    stdout
}

#[test]
fn integer_range_pattern_runs() {
    let src = "\
fn classify(n: i32): str {
    return match n {
        ..=0 => \"nonpositive\",
        1..=4 => \"small\",
        5..=8 => \"mid\",
        _ => \"big\",
    }
}

fn main() {
    println(classify(-5))
    println(classify(0))
    println(classify(1))
    println(classify(4))
    println(classify(5))
    println(classify(8))
    println(classify(9))
}
";
    assert_eq!(
        run("int", src),
        "nonpositive\nnonpositive\nsmall\nsmall\nmid\nmid\nbig\n"
    );
}

#[test]
fn negative_and_unsigned_bounds_run() {
    let src = "\
fn signed(n: i32): str {
    return match n {
        -5..=-1 => \"neg\",
        0 => \"zero\",
        _ => \"pos\",
    }
}

fn unsigned(n: u8): str {
    return match n {
        0..=4 => \"small\",
        5..=8 => \"mid\",
        _ => \"big\",
    }
}

fn main() {
    println(signed(-5))
    println(signed(-1))
    println(signed(0))
    println(signed(1))
    println(unsigned(0))
    println(unsigned(4))
    println(unsigned(5))
    println(unsigned(255))
}
";
    assert_eq!(
        run("bounds", src),
        "neg\nneg\nzero\npos\nsmall\nsmall\nmid\nbig\n"
    );
}

#[test]
fn char_range_pattern_runs() {
    let src = "\
fn kind(c: char): str {
    return match c {
        'a'..='z' => \"lower\",
        'A'..='Z' => \"upper\",
        '0'..='9' => \"digit\",
        _ => \"other\",
    }
}

fn main() {
    println(kind('a'))
    println(kind('z'))
    println(kind('M'))
    println(kind('5'))
    println(kind('-'))
}
";
    assert_eq!(run("char", src), "lower\nlower\nupper\ndigit\nother\n");
}

#[test]
fn guard_or_as_and_nested_patterns_run() {
    let src = "\
fn f(n: i32): str {
    return match n {
        1..=4 | 7..=9 if n % 2 == 1 => \"odd small\",
        1..=4 | 7..=9 => \"even/other small\",
        ..=0 as x => \"nonpositive \" + to_string(x),
        _ => \"other\",
    }
}

fn g(o: i32?): str {
    return match o {
        Some(1..=4) => \"some small\",
        None => \"none\",
        _ => \"other\",
    }
}

fn h(t: (i32, char)): str {
    return match t {
        (..=5, 'a'..='z') => \"small lower\",
        _ => \"other\",
    }
}

fn borrowed(n: &i32): str {
    return match n {
        1..=3 => \"borrowed small\",
        _ => \"borrowed other\",
    }
}

fn main() {
    println(f(2))
    println(f(3))
    println(f(0))
    println(f(-2))
    println(g(Some(3)))
    println(g(Some(5)))
    println(g(None))
    println(h((3, 'x')))
    println(borrowed(&2))
    println(borrowed(&9))
}
";
    assert_eq!(
        run("nested", src),
        "even/other small\nodd small\nnonpositive 0\nnonpositive -2\nsome small\nother\nnone\nsmall lower\nborrowed small\nborrowed other\n"
    );
}

#[test]
fn half_open_and_open_upper_ranges_run() {
    let src = "\
fn classify(n: i32): str {
    return match n {
        ..0 => \"neg\",
        0..4 => \"small\",
        4.. => \"big\",
    }
}

fn ch(c: char): str {
    return match c {
        ..'a' => \"before\",
        'a'..'z' => \"lower\",
        'z'.. => \"from z\",
    }
}

fn mixed(n: i32): str {
    return match n {
        ..-3 => \"very neg\",
        -3..-1 => \"neg small\",
        -1..0 => \"minus one\",
        0..=1 => \"zero/one\",
        2.. => \"rest\",
    }
}

fn unsigned(n: u8): str {
    return match n {
        ..10 => \"low\",
        10..250 => \"mid\",
        250.. => \"high\",
    }
}

fn open_neg(n: i32): str {
    return match n {
        ..-5 => \"below\",
        -5.. => \"at least\",
    }
}

fn main() {
    println(classify(-5))
    println(classify(0))
    println(classify(3))
    println(classify(4))
    println(ch('A'))
    println(ch('a'))
    println(ch('y'))
    println(ch('z'))
    println(mixed(-10))
    println(mixed(-3))
    println(mixed(-1))
    println(mixed(0))
    println(mixed(2))
    println(unsigned(9))
    println(unsigned(10))
    println(unsigned(249))
    println(unsigned(250))
    println(unsigned(255))
    println(open_neg(-6))
    println(open_neg(-5))
}
";
    assert_eq!(
        run("half-open", src),
        "neg\nsmall\nsmall\nbig\nbefore\nlower\nlower\nfrom z\nvery neg\nneg small\nminus one\nzero/one\nrest\nlow\nmid\nmid\nhigh\nhigh\nbelow\nat least\n"
    );
}

#[test]
fn half_open_and_open_upper_in_guard_or_as_nested_patterns() {
    let src = "\
fn f(n: i32): str {
    return match n {
        0.. as x if x % 2 == 0 && x < 10 => \"nonneg even\",
        0..10 | 20.. if n % 2 == 1 => \"odd small/big\",
        ..0 as x => \"neg \" + to_string(x),
        10..20 => \"mid\",
        _ => \"other\",
    }
}

fn g(o: i32?): str {
    return match o {
        Some(0..4) => \"some small\",
        Some(4..) => \"some big\",
        None => \"none\",
        _ => \"other\",
    }
}

fn h(t: (i32, char)): str {
    return match t {
        (..10, 'a'..'m') => \"small lower\",
        _ => \"other\",
    }
}

fn main() {
    println(f(-2))
    println(f(0))
    println(f(3))
    println(f(2))
    println(f(5))
    println(f(10))
    println(f(21))
    println(g(Some(3)))
    println(g(Some(4)))
    println(g(None))
    println(g(Some(9)))
    println(h((9, 'l')))
    println(h((9, 'm')))
    println(h((10, 'l')))
}
";
    assert_eq!(
        run("half-open-nested", src),
        "neg -2\nnonneg even\nodd small/big\nnonneg even\nodd small/big\nmid\nodd small/big\nsome small\nsome big\nnone\nsome big\nsmall lower\nother\nother\n"
    );
}

#[test]
fn expression_range_syntax_still_works() {
    let src = "\
fn main() {
    let mut s = 0
    for i in 1..=4 {
        s = s + i
    }
    for i in 1..4 {
        s = s + i
    }
    println(s)
}
";
    assert_eq!(run("expr-range", src), "16\n");
}

#[test]
fn range_pattern_outside_match_is_rejected() {
    let (ok, err) = check("let", "fn main() {\n    let 1..=4 = 3\n}\n");
    assert!(!ok, "let 中的范围模式应当报错");
    assert!(err.contains("LX0241"), "stderr:\n{err}");
    assert!(
        err.contains("范围模式只能用在 `match` 分支中"),
        "stderr:\n{err}"
    );
}

#[test]
fn half_open_range_pattern_outside_match_is_rejected() {
    let (ok, err) = check("let-open", "fn main() {\n    let 1..4 = 3\n}\n");
    assert!(!ok, "let 中的半开范围模式应当报错");
    assert!(err.contains("LX0241"), "stderr:\n{err}");
    assert!(
        err.contains("范围模式只能用在 `match` 分支中"),
        "stderr:\n{err}"
    );
}

#[test]
fn range_pattern_type_and_bound_errors() {
    let cases = [
        (
            "float-subject",
            "fn f(x: f64): i32 { return match x { 1.0..=2.0 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "范围模式只支持整数和字符类型",
        ),
        (
            "float-bound",
            "fn f(x: i32): i32 { return match x { 1..=2.5 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "边界必须是整数字面量",
        ),
        (
            "empty-range",
            "fn f(x: i32): i32 { return match x { 5..=1 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "下界 `5` 不能大于上界 `1`",
        ),
        (
            "u8-overflow",
            "fn f(x: u8): i32 { return match x { 0..=256 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "超出 u8 的取值范围",
        ),
        (
            "u8-negative",
            "fn f(x: u8): i32 { return match x { -1..=4 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "无符号整数范围模式不能使用负边界",
        ),
        (
            "suffix-mismatch",
            "fn f(x: i32): i32 { return match x { 1u8..=4u8 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "边界后缀是 `u8`，但被匹配值是 `i32`",
        ),
        (
            "char-bound",
            "fn f(x: char): i32 { return match x { 1..=4 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "字符范围模式的边界必须是字符字面量",
        ),
        (
            "missing-upper",
            "fn f(x: i32): i32 { return match x { 1..= => 1, _ => 0 } }\nfn main() {}\n",
            "LX1010",
            "范围模式的上边界",
        ),
        (
            "empty-half-open",
            "fn f(x: i32): i32 { return match x { 5..1 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "下界 `5` 必须小于上界 `1`",
        ),
        (
            "empty-half-open-equal",
            "fn f(x: i32): i32 { return match x { 5..5 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "下界 `5` 必须小于上界 `5`",
        ),
        (
            "half-open-float",
            "fn f(x: f64): i32 { return match x { 1.0..2.0 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "范围模式只支持整数和字符类型",
        ),
        (
            "half-open-float-bound",
            "fn f(x: i32): i32 { return match x { 1..2.5 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "边界必须是整数字面量",
        ),
        (
            "open-upper-u8-overflow",
            "fn f(x: u8): i32 { return match x { 0..256 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "超出 u8 的取值范围",
        ),
        (
            "open-upper-u8-negative",
            "fn f(x: u8): i32 { return match x { -1..4 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "无符号整数范围模式不能使用负边界",
        ),
        (
            "open-upper-suffix-mismatch",
            "fn f(x: i32): i32 { return match x { 1u8..4u8 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "边界后缀是 `u8`，但被匹配值是 `i32`",
        ),
        (
            "open-upper-char-int",
            "fn f(x: char): i32 { return match x { 1..4 => 1, _ => 0 } }\nfn main() {}\n",
            "LX0241",
            "字符范围模式的边界必须是字符字面量",
        ),
        (
            "bare-dotdot",
            "fn f(x: i32): i32 { return match x { .. => 1, _ => 0 } }\nfn main() {}\n",
            "LX1010",
            "范围模式的上边界",
        ),
    ];
    for (name, src, code, msg) in cases {
        let (ok, err) = check(name, src);
        assert!(!ok, "{name} 应当报错\nstderr:\n{err}");
        assert!(err.contains(code), "{name}: 缺少 {code}\nstderr:\n{err}");
        assert!(err.contains(msg), "{name}: 缺少 `{msg}`\nstderr:\n{err}");
    }
}
