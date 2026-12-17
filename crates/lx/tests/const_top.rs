//! 顶层 `const` 的 codegen：按值内联，不留存储位置。
//!
//! 修之前 `collect()` / `emit()` 完全没有 `Item::Const` 分支：`expr_kind` 的
//! Path 落到 `v_{name}`，而代码从没声明过 `v_K`，cc 报
//! `use of undeclared identifier 'v_K'`；`lx check` 只跑 sema，仍是绿的。
//!
//! 用例本体在 `tests/core/const_top.lx`，走 `lx run`（用户日常路径）。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// `lx run` 的真实输出：标量、复合值、结构体/枚举常量、借用与窄类型回绕。
#[test]
fn const_top_matches_expectation() {
    let entry = repo_root().join("tests/core/const_top.lx");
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
7
6
lx
1.57079
255
true
A
-7
13
3
0
70
6
true
7
9
7
0
";
    assert_eq!(stdout, want);
}

/// 生成 C 里不能再出现 `v_<常量名>`：常量必须按值内联（复合字面量或裸字面量）。
#[test]
fn const_top_inlines_by_value() {
    let entry = repo_root().join("tests/core/const_top.lx");
    let c_path = std::env::temp_dir().join(format!("lx-consttop-{}.c", std::process::id()));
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

    for name in [
        "K", "A", "B", "NAME", "MASK", "PAIR", "ARR", "SCALED", "ORIGIN",
    ] {
        let bad = format!("v_{name}");
        assert!(
            !c.contains(&bad),
            "生成了对未声明变量的引用 `{bad}`（常量应内联）"
        );
    }
    // 复合常量内联成 C 复合字面量；标量常量内联成裸字面量
    assert!(
        c.contains("((lx_str){") || c.contains("lx_str_lit"),
        "字符串常量没有内联：{c}"
    );
    assert!(
        c.contains("INT32_C(7)") || c.contains("(7)"),
        "没有看到内联的常量值"
    );
}

/// 求不出的初值必须在 `lx check` 就报错，而不是拖到 cc 才炸。
#[test]
fn const_top_rejects_non_constant_init() {
    let dir = std::env::temp_dir().join(format!("lx-constbad-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let src = dir.join("bad.lx");
    std::fs::write(
        &src,
        "fn f(): i32 { 1 }\nconst K: i32 = f()\nfn main() { println(K) }\n",
    )
    .expect("写临时文件失败");

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&src)
        .output()
        .expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let all = format!("{stdout}{stderr}");
    let _ = std::fs::remove_dir_all(&dir);

    assert!(!out.status.success(), "`lx check` 应为失败：{all}");
    assert!(all.contains("LX0370"), "应报 LX0370：{all}");
}

/// 顶层 `let` 没有存储：明确报 LX0372，而不是生成引用未声明变量的 C。
#[test]
fn top_level_let_invalid_type_reports() {
    let dir = std::env::temp_dir().join(format!("lx-globallet-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let src = dir.join("g.lx");
    // 顶层 let 已支持全局存储（LX0372 改为“全局变量类型非法”）；借用不能当静态槽。
    std::fs::write(
        &src,
        "let X: i32 = 1\nlet G: &i32 = &X\nfn main() { println(*G) }\n",
    )
    .expect("写临时文件失败");

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&src)
        .output()
        .expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let all = format!("{stdout}{stderr}");
    let _ = std::fs::remove_dir_all(&dir);

    assert!(!out.status.success(), "`lx check` 应为失败：{all}");
    assert!(all.contains("LX0372"), "应报 LX0372：{all}");
}
