//! 统一数值提升（SPEC §12）：正反两向的边界都在这里锁住。
//!
//! 规则只有三条——同型不动、浮点参与取 `f64`、同符号整数取宽的；
//! **符号混合不提升**，要求显式 `as`。字面量跟随对面类型落地。
//!
//! 正向用例本体在 `tests/core/num_promo.lx`（`lx run` 的日常路径），
//! 输出断言在 `tests/core_std.rs`；本文件锁「拒绝哪些」和「生成的 C 长什么样」。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_src(tag: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-num-promo-{tag}-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("建临时目录失败");
    let entry = dir.join("probe.lx");
    fs::write(&entry, src).expect("写临时源码失败");
    entry
}

/// `lx check` 的 stderr
fn check_err(tag: &str, src: &str) -> String {
    let entry = temp_src(tag, src);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n")
}

/// `lx build --emit-c` 出来的 C 源码
fn emit_c(tag: &str, src: &str) -> String {
    let entry = temp_src(tag, src);
    let out = entry.with_extension("c");
    let st = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&entry)
        .arg("--emit-c")
        .arg("--c")
        .arg(&out)
        .output()
        .expect("启动 lx build 失败");
    assert!(
        st.status.success(),
        "生成 C 失败：{}",
        String::from_utf8_lossy(&st.stderr)
    );
    fs::read_to_string(&out).expect("读生成 C 失败")
}

/// `lx run` 的 stdout
fn run_out(tag: &str, src: &str) -> String {
    let entry = temp_src(tag, src);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    assert!(
        out.status.success(),
        "运行失败：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

/// 符号混合的算术不提升：`u32 + i32` 要求显式 `as`
#[test]
fn signed_unsigned_arith_rejected() {
    let err = check_err(
        "arith",
        "fn main() {\n    let a: u32 = 1\n    let b: i32 = 2\n    println(a + b)\n}\n",
    );
    assert!(err.contains("LX0211"), "stderr:\n{err}");
    assert!(err.contains("有符号性"), "应点明是符号问题：\n{err}");
}

/// 比较同样不提升：`u32 < i32` 也要求显式 `as`
#[test]
fn signed_unsigned_compare_rejected() {
    let err = check_err(
        "cmp",
        "fn main() {\n    let a: u32 = 1\n    let b: i32 = 2\n    println(a < b)\n}\n",
    );
    assert!(err.contains("LX0211"), "stderr:\n{err}");
    assert!(err.contains("有符号性"), "应点明是符号问题：\n{err}");
}

/// `u64` 与 `i64` 混算也不提升（大值按有符号解释会变负数）
#[test]
fn u64_i64_mix_rejected() {
    let err = check_err(
        "widecmp",
        "fn main() {\n    let a: u64 = 1\n    let b: i64 = 2\n    println(a == b)\n}\n",
    );
    assert!(err.contains("LX0211"), "stderr:\n{err}");
}

/// 整数 + 浮点落成 `f64`：生成的 C 里两侧都在 `double` 域里算
#[test]
fn int_plus_float_is_f64() {
    let c = emit_c(
        "f64",
        "fn main() {\n    let n: i32 = 3\n    let x = n + 0.5\n    println(x)\n}\n",
    );
    assert!(
        c.contains("double v_x = (v_n + 0.5)"),
        "结果类型应是 double：\n{c}"
    );
    // 实参处也按目标类型落字面量：`average(1, 2)` 的 `1`/`2` 是浮点
    let c = emit_c(
        "f64arg",
        "fn average(a: f64, b: f64): f64 {\n    (a + b) / 2.0\n}\n\nfn main() {\n    println(average(1, 2))\n}\n",
    );
    assert!(c.contains("average(1, 2)"), "字面量应原样落地：\n{c}");
    assert_eq!(
        run_out("f64run", "fn main() {\n    println(1 + 2.5)\n}\n"),
        "3.5\n"
    );
}

/// 字面量跟随窄类型：`u8 + 1` 仍在 `u8` 域里算，结果按 u8 回绕，不撑成 i32
#[test]
fn narrow_literal_follows_and_wraps() {
    let src = "fn main() {\n    let a: u8 = 200\n    println(a + 100)\n}\n";
    assert_eq!(run_out("narrow", src), "44\n");
    let c = emit_c("narrowc", src);
    assert!(c.contains("uint8_t"), "u8 应落成 uint8_t：\n{c}");
}

/// 同符号整型按宽度提升：窄的一侧被抬到宽的一侧，高位不丢
#[test]
fn wide_side_wins() {
    let src =
        "fn main() {\n    let a: i16 = 30000\n    let b: i32 = 100000\n    println(b + a)\n}\n";
    assert_eq!(run_out("wide", src), "130000\n");
    let src =
        "fn main() {\n    let a: u16 = 60000\n    let b: u32 = 100000\n    println(b + a)\n}\n";
    assert_eq!(run_out("wideu", src), "160000\n");
}

/// 窄类型的结果仍按窄宽度回绕（`i8` 的 `100 + 100` 是 `-56`，不是 200）
#[test]
fn narrow_result_wraps() {
    let src = "fn main() {\n    let a: i8 = 100\n    println(a + a)\n}\n";
    assert_eq!(run_out("wrap", src), "-56\n");
}
