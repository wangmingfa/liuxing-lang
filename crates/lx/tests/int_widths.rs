//! 整数宽度：`i8`/`i16`/`u8`/`u16` 落成真正的 C 窄整数、`isize` 落成 64 位。
//!
//! 原缺陷：这些类型名只停留在枚举占位，codegen 把 `u8` 折成 `int32_t`，
//! 于是「宽度」是假的——`200u8 + 200u8` 打成 400、`let b: u8 = 300` 静默变 300、
//! `u32` 超宽字面量要等 clang 报 warning。修法是窄类型进 CTy + 算术/`as` 掩码回绕
//! + 字面量范围在语义阶段报 `LX0304`。
//!
//! 正向用例本体在 `tests/core/int_widths.lx`，走 `lx run`（用户日常路径）；
//! 负向用例（编译期该报错的）在本文件里临时落盘跑 `lx check`。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn run_case(name: &str) -> (Option<i32>, String, String) {
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core")
        .join(name);
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    // Windows 的 println 输出 CRLF，比较前统一成 LF
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

/// 整段跑一遍，逐行锁定每个「假宽度」现象的输出
#[test]
fn int_widths_run() {
    let want = "144\n\
144\n\
0\n\
0\n\
254\n\
15\n\
-128\n\
127\n\
-128\n\
127\n\
-128\n\
65535\n\
0\n\
-32768\n\
32767\n\
0\n\
9223372036854775807\n\
255\n\
-128\n\
-1\n\
255\n\
255\n\
-56\n\
255\n\
1000\n\
65408\n\
127\n\
5\n\
true\n\
7\n\
255\n\
-3\n\
255\n\
1\n\
24\n\
7\n\
9\n\
7\n\
-2\n\
50\n\
22\n\
-128\n\
127\n\
-128\n\
3\n\
10\n\
64\n\
1\n\
3\n\
200\n\
144\n\
32\n\
-5\n\
0\n\
255\n\
u16\n\
144\n\
144\n\
18446744073709551615\n\
true\n\
0\n\
18446744073709551615\n\
9223372036854775807\n\
5\n\
101\n\
300\n\
9223372036854775808\n\
9223372036854775807\n\
7\n\
9\n\
5\n\
81\n\
9223372036854775808\n\
1\n\
-1\n\
-1\n\
255\n\
18446744073709551615\n\
3\n\
18446744073709551615\n\
u=18446744073709551615\n\
18446744073709551615\n\
18446744073709551615\n\
(7, true)\n\
18446744073709551615\n\
1\n\
6\n\
2\n\
18446744073709551615\n\
true\n\
false\n\
2\n\
10\n\
true\n\
65\n\
20013\n\
中\n\
255\n\
中\n\
";
    let (code, stdout, stderr) = run_case("int_widths.lx");
    assert_eq!(stdout, want, "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
    // 生成的 C 不能带 cc 级错误/告警（越宽字面量、类型不匹配会在这里冒出来）
    assert!(!stderr.contains("error:"), "stderr:\n{stderr}");
    assert!(!stderr.contains("warning:"), "stderr:\n{stderr}");
}

/// 临时落一个 .lx 跑 `lx check`，返回 (退出码, stderr)
fn check_src(name: &str, src: &str) -> (Option<i32>, String) {
    let dir = std::env::temp_dir().join(format!("lx_int_widths_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("建临时目录失败");
    let path = dir.join(name);
    fs::write(&path, src).expect("写临时文件失败");

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&path)
        .output()
        .expect("启动 lx 失败");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

/// 字面量超出宽度：语义阶段就报 `LX0304`，不再滑到 C 的越界初始化
#[test]
fn int_literal_out_of_range() {
    let cases = [
        (
            "u8_300",
            "fn main() {\n    let b: u8 = 300\n}\n",
            "LX0304",
            "u8",
        ),
        (
            "i8_300",
            "fn main() {\n    let b: i8 = 300\n}\n",
            "LX0304",
            "i8",
        ),
        (
            "i8_neg129",
            "fn main() {\n    let b: i8 = -129\n}\n",
            "LX0304",
            "i8",
        ),
        (
            "u16_70000",
            "fn main() {\n    let b: u16 = 70000\n}\n",
            "LX0304",
            "u16",
        ),
        (
            "i16_40000",
            "fn main() {\n    let b: i16 = 40000\n}\n",
            "LX0304",
            "i16",
        ),
        (
            "u32_4294967296",
            "fn main() {\n    let m: u32 = 4294967296\n}\n",
            "LX0304",
            "u32",
        ),
        (
            "u64_18446744073709551616",
            "fn main() {\n    let m: u64 = 18446744073709551616\n}\n",
            "LX0304",
            "u64",
        ),
        (
            "i32_2147483648",
            "fn main() {\n    let m: i32 = 2147483648\n}\n",
            "LX0304",
            "i32",
        ),
        // 窄类型的期望值要传到「位置」上：数组元素 / 结构体字段 / 元组元素 / 容器实参
        (
            "u8_array_elem",
            "fn main() {\n    let arr: [u8; 2] = [1, 300]\n    println(arr[0])\n}\n",
            "LX0304",
            "u8",
        ),
        (
            "u8_struct_field",
            "struct S {\n    n: u8,\n}\nfn main() {\n    let s = S { n: 300 }\n    println(s.n)\n}\n",
            "LX0304",
            "u8",
        ),
        (
            "u8_tuple_elem",
            "fn main() {\n    let t: (u8, i16) = (300, 0)\n    println(t.0)\n}\n",
            "LX0304",
            "u8",
        ),
        (
            "u8_vec_push",
            "fn main() {\n    let mut v: Vec<u8> = Vec::new()\n    v.push(300)\n    println(v.len())\n}\n",
            "LX0304",
            "u8",
        ),
    ];
    for (name, src, code, ty) in cases {
        let (rc, stderr) = check_src(&format!("{name}.lx"), src);
        assert_ne!(rc, Some(0), "{name} 应当报错，stderr:\n{stderr}");
        assert!(
            stderr.contains(code),
            "{name} 应当是 {code}，stderr:\n{stderr}"
        );
        assert!(
            stderr.contains(ty),
            "{name} 应当提到 `{ty}`，stderr:\n{stderr}"
        );
    }
}

/// 边界内的字面量必须放过（`-128`/`127`/`255`/`65535` 合法）
#[test]
fn int_literal_in_range_ok() {
    let src = "fn main() {\n\
    let a: i8 = -128\n\
    let b: i8 = 127\n\
    let c: u8 = 255\n\
    let d: u16 = 65535\n\
    let e: i16 = -32768\n\
    let f: isize = 9223372036854775807\n\
    let h: u64 = 18446744073709551615\n\
    let g: i32 = -2147483648\n\
    println(a + b)\n\
    println(c)\n\
    println(d)\n\
    println(e)\n\
    println(f)\n\
    println(h)\n\
    println(g)\n\
}\n";
    let (rc, stderr) = check_src("in_range.lx", src);
    assert_eq!(rc, Some(0), "边界值不该报错，stderr:\n{stderr}");
    assert!(!stderr.contains("LX0304"), "stderr:\n{stderr}");
}

/// 无符号类型上的 `-` 仍只报 `LX0221`，不要叠加 `LX0304`
#[test]
fn neg_on_unsigned_reports_lx0221_only() {
    let (rc, stderr) = check_src("neg_u8.lx", "fn main() {\n    let c: u8 = -1\n}\n");
    assert_ne!(rc, Some(0), "stderr:\n{stderr}");
    assert!(stderr.contains("LX0221"), "stderr:\n{stderr}");
    assert!(!stderr.contains("LX0304"), "stderr:\n{stderr}");
}

/// `char` 是 32 位码点：`char as u32` / `u32 as char` 双向位模式重解释，
/// `u8 as char` 无损升；反向 `char as u8` 会截掉高位码点，不放行
#[test]
fn char_u32_conversion_allowed_u8_downcast_rejected() {
    let ok = "fn main() {\n\
    let ch = 'A'\n\
    let cp: u32 = ch as u32\n\
    let back: char = cp as char\n\
    let up: char = 200u8 as char\n\
    println(cp)\n\
    println(back)\n\
    println(up as u32)\n\
}\n";
    let (rc, stderr) = check_src("char_u32_ok.lx", ok);
    assert_eq!(
        rc,
        Some(0),
        "`char as u32` / `u32 as char` / `u8 as char` 应通过，stderr:\n{stderr}"
    );

    for (name, expr) in [
        ("char_u8.lx", "ch as u8"),
        ("char_i8.lx", "ch as i8"),
        ("char_i32.lx", "ch as i32"),
    ] {
        let bad = format!("fn main() {{\n    let ch = 'A'\n    println({expr})\n}}\n");
        let (rc, stderr) = check_src(name, &bad);
        assert_ne!(rc, Some(0), "`{expr}` 应报错，stderr:\n{stderr}");
        assert!(stderr.contains("LX0235"), "`{expr}` stderr:\n{stderr}");
    }
}

/// u64 的 impl 与内建窄/宽整数同口径放开；但 u64 与 i64 不隐式混算，
/// 无符号也没有 `abs`
#[test]
fn u64_impl_works_and_signed_rules_hold() {
    let ok = "impl u64 {\n\
    fn twice(&self): u64 {\n\
        return self + self\n\
    }\n\
}\n\
fn main() {\n\
    let x: u64 = 5\n\
    println(x.twice())\n\
}\n";
    let (rc, stderr) = run_src("impl_u64.lx", ok);
    assert_eq!(rc, Some(0), "impl u64 应通过，stderr:\n{stderr}");

    let mixed = "fn main() {\n\
    let a: i64 = 1\n\
    let b: u64 = 2\n\
    println(a + b)\n\
}\n";
    let (rc, stderr) = check_src("u64_i64_mix.lx", mixed);
    assert_ne!(rc, Some(0), "stderr:\n{stderr}");
    assert!(stderr.contains("LX0211"), "stderr:\n{stderr}");

    let abs = "fn main() {\n\
    let a: u64 = 1\n\
    println(a.abs())\n\
}\n";
    let (rc, stderr) = check_src("u64_abs.lx", abs);
    assert_ne!(rc, Some(0), "stderr:\n{stderr}");
    assert!(stderr.contains("LX0251"), "stderr:\n{stderr}");
}

/// 临时落一个 .lx 跑 `lx run`（代码生成阶段的诊断得走这条，`lx check` 看不到）
fn run_src(name: &str, src: &str) -> (Option<i32>, String) {
    let dir = std::env::temp_dir().join(format!("lx_int_widths_run_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("建临时目录失败");
    let path = dir.join(name);
    fs::write(&path, src).expect("写临时文件失败");

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&path)
        .output()
        .expect("启动 lx 失败");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

/// 窄整数的 impl 放开后，`isize`/`usize` 也放开了（`CTy` 里给了独立逻辑变体，
/// 见 `crates/lx/tests/isize_usize.rs`）：C 侧仍与 `i64` 同型，但 impl 表键独立，
/// 所以 `1i64.f()` 不会错调 `impl isize` 的方法。这里只锁「不再报 LX0251」。
#[test]
fn impl_isize_usize_accepted() {
    for ty in ["isize", "usize"] {
        let src = format!(
            r"impl {ty} {{
    fn f(&self): {ty} {{
        return self
    }}
}}

fn main() {{
    let a: {ty} = 1
    println(a.f())
}}"
        );
        let (rc, stderr) = check_src(&format!("impl_{ty}.lx"), &src);
        assert_eq!(rc, Some(0), "{ty} 的 impl 应当通过，stderr:\n{stderr}");
    }
}

/// `impl Ord` 仍只接受 struct（窄整数 impl 放开没有连带放宽这条）
#[test]
fn impl_ord_on_narrow_still_rejected() {
    let (rc, stderr) = check_src("ord_u8.lx", "impl Ord for u8 {}\n\nfn main() {}\n");
    assert_ne!(rc, Some(0), "stderr:\n{stderr}");
    assert!(
        stderr.contains("LX0249"),
        "`impl Ord for u8` 应当报 LX0249，stderr:\n{stderr}"
    );
}
