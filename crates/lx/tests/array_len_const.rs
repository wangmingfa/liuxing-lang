//! 定长数组长度 / 重复次数用编译期整数：`[T; N]` 与 `[x; n]` 共用一套求值。
//!
//! 修之前两处都只认整数字面量：引用顶层 `const` 时 sema 静默算成 `[T; 0]`、
//! codegen 发出 `elem.c()` 或负数区间指示符，`lx check` 绿而 `lx run` 挂在 cc
//! （`initializing 'int32_t' with 'int32_t[3]'`、`array designator value '-1' is
//! negative`）。现在求不出常量就在 sema 报 LX0239 / LX0229，不放行到 cc。
//!
//! 用例本体在 `tests/core/array_len_const.lx`，走 `lx run`（用户日常路径）。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// `lx run` 的真实输出：字面量、顶层 `const`、常量算术、位运算与 `as`。
#[test]
fn array_len_const_matches_expectation() {
    let entry = repo_root().join("tests/core/array_len_const.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
3
5
7
4
15
5
3
9
6
4
11
";
    assert_eq!(stdout, want);
}

/// 生成的 C 里长度必须是常量绝对值：不能再出现运行时表达式或负数区间。
#[test]
fn array_len_lowers_to_constant_c() {
    let entry = repo_root().join("tests/core/array_len_const.lx");
    let c_path = std::env::temp_dir().join(format!("lx-arraylen-{}.c", std::process::id()));
    let _ = std::fs::remove_file(&c_path);

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&entry)
        .arg("--emit-c")
        .arg("--c")
        .arg(&c_path)
        .output()
        .expect("启动 lx 失败");
    assert!(
        out.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let c = std::fs::read_to_string(&c_path).expect("读不到 --emit-c 产物");
    let _ = std::fs::remove_file(&c_path);

    // 长度与重复次数都折叠成字面量：声明写成 `T v[3] = {[0 ... 2] = x}`，
    // 而不是把 `N` 当运行时表达式发出来
    assert!(
        c.contains("int32_t v_a[3] = {[0 ... 2] = 0};"),
        "`[i32; N]` / `[0; N]` 没有折叠成常量：{c}"
    );
    assert!(
        c.contains("uint8_t v_b[5] = {[0 ... 4] = 7};"),
        "`[u8; M]` / `[7; M]` 没有折叠成常量：{c}"
    );
    // 负数区间（`[0; 0]` 的老症状）不该出现
    assert!(!c.contains("[0 ... -1]"), "出现了负数的区间指示符：{c}");
}

fn check_source(src: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("lx-arraylen-{tag}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("bad.lx");
    std::fs::write(&path, src).expect("写临时文件失败");

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&path)
        .output()
        .expect("启动 lx 失败");
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success(), "[{tag}] `lx check` 应为失败：{all}");
    all
}

/// 重复次数不是编译期整数：sema 报 LX0229，不拖到 cc。
#[test]
fn array_len_const_rejects_runtime_count() {
    let all = check_source(
        "fn main() {\n    let n = 3\n    let a = [0; n]\n    println(a.len())\n}\n",
        "runtime-count",
    );
    assert!(all.contains("LX0229"), "应报 LX0229：{all}");
    assert!(all.contains("编译期整数"), "诊断要说清是求不出常量：{all}");
}

/// 类型位置的长度不是编译期整数：sema 报 LX0239。
#[test]
fn array_len_const_rejects_runtime_len() {
    let all = check_source(
        "fn main() {\n    let n = 3\n    let a: [i32; n] = []\n}\n",
        "runtime-len",
    );
    assert!(all.contains("LX0239"), "应报 LX0239：{all}");
}

/// 零长度：长度与重复次数都必须是正整数。
#[test]
fn array_len_const_rejects_zero() {
    let all = check_source("fn main() {\n    let a = [0; 0]\n}\n", "repeat-zero");
    assert!(all.contains("LX0229"), "应报 LX0229：{all}");
    assert!(all.contains("正整数"), "诊断要说清必须 > 0：{all}");

    let all = check_source("fn main() {\n    let a: [i32; 0] = []\n}\n", "len-zero");
    assert!(all.contains("LX0239"), "应报 LX0239：{all}");
    assert!(all.contains("正整数"), "诊断要说清必须 > 0：{all}");
}

/// 常量循环引用要说清楚，而不是无限递归或静默算 0。
#[test]
fn array_len_const_reports_cycle() {
    let all = check_source(
        "const A: i32 = B\nconst B: i32 = A\nfn main() {\n    let a = [0; A]\n}\n",
        "cycle",
    );
    assert!(all.contains("循环引用"), "应报循环引用：{all}");
}
