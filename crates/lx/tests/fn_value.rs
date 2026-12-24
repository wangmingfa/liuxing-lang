//! 顶层用户函数退化成函数值：`let f = twice` / `let g: fn(i64): i64 = twice`。
//!
//! 12-17 修的缺陷：`ExprKind::Path` 落到函数名时返回裸函数指针 `lx_<name>` 却标成
//! `CTy::Closure`，`let` 因此生成 `lx_closure v_f = lx_twice;`——把函数指针当结构体
//! 赋值，cc 报错。修法是在取函数名的值表示时就过 `fn_closure_thunk` 包成带
//! `void* env` 的 thunk（直接调用不走这条路径，不会多包一层）。
//!
//! 用例本体在 `tests/core/fn_value.lx`，走 `lx run`（用户日常路径）。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn fn_value_matches_expectation() {
    let entry = repo_root().join("tests/core/fn_value.lx");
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
8
10
3
12
14
16
18
20
22
12
13
14
";
    assert_eq!(stdout, want);
}

/// 生成 C 里 `let f = twice` 必须是 `lx_closure` 字面量，不能是裸函数指针赋值。
#[test]
fn fn_value_emits_closure_literal() {
    let entry = repo_root().join("tests/core/fn_value.lx");
    let c_path = std::env::temp_dir().join(format!("lx-fnvalue-{}.c", std::process::id()));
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

    // 缺陷形态：`lx_closure ... = lx_twice;`（右侧没有 `{`）
    for name in ["twice", "add"] {
        let bad = format!("lx_closure v_{name}_tmp = lx_{name};");
        assert!(!c.contains(&bad), "生成了裸函数指针赋值：`{bad}`");
    }
    assert!(
        !c.contains("= lx_twice;") && !c.contains("= lx_add;"),
        "生成了 `lx_closure … = lx_<fn>;` 形态的非法初始化"
    );
    // 正常形态：至少有一个 env-thunk 被当值组装成闭包（编号全局递增，core 里
    // 新增的闭包 lambda 会占前面的号，不锁死具体是 0 号）
    assert!(
        c.contains("lx_fnwrap") && c.contains(".env = NULL"),
        "没有看到闭包 thunk 组装"
    );
}
