//! ③ §9 阶段 2：标量局部量从 `volatile` 迁到帧值槽。
//!
//! 阶段 1 只把聚合量放进 arena 值槽（静态存储期，C11 7.13.2.1 管不到）；
//! 标量靠 `volatile` 兼容层夹住 `longjmp` 后的寄存器残值。阶段 2 把标量
//! 也搬进值槽，`volatile` 只剩形参与 `drop` hoist 两个消费者。
//!
//! 用例在 `tests/core/unwind_scalar_*.lx`，`-O0/-O1/-O2` 三档输出必须一致。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[cfg(unix)]
fn cc_with_opt(opt: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    // 同一个测试二进制里的多个用例会并发跑，pid 相同、opt 也可能相同：
    // 文件名必须逐次唯一，否则一边 `fs::write` 截断、另一边 `exec` 就撞
    // `Text file busy (ETXTBSY)`（ubuntu 上 12-13 实测偶发）。
    static SCRIPT_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = SCRIPT_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path =
        std::env::temp_dir().join(format!("lx-cc-scalar-{opt}-{}-{n}.sh", std::process::id()));
    std::fs::write(&path, format!("#!/bin/sh\nexec cc \"$@\" {opt}\n"))
        .expect("写 cc 包装脚本失败");
    let mut perm = std::fs::metadata(&path)
        .expect("stat cc 包装脚本失败")
        .permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&path, perm).expect("chmod cc 包装脚本失败");
    path
}

#[cfg(not(unix))]
fn cc_with_opt(_opt: &str) -> PathBuf {
    PathBuf::from("cc")
}

fn run_once(name: &str, opt: &str) -> (Option<i32>, String, String) {
    let entry = repo_root().join("tests/core").join(name);
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .env("CC", cc_with_opt(opt))
        .output()
        .expect("启动 lx 失败");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

fn check(name: &str, want_out: &str, want_code: i32) {
    let mut seen: Vec<(String, Option<i32>)> = Vec::new();
    for opt in ["-O0", "-O1", "-O2"] {
        let (code, stdout, stderr) = run_once(name, opt);
        assert!(
            !stderr.contains("panicked"),
            "{name} {opt}：codegen 断言 panic\nstderr:\n{stderr}"
        );
        assert_eq!(
            stdout, want_out,
            "{name} {opt} stdout 不符\nstderr:\n{stderr}"
        );
        assert_eq!(
            code,
            Some(want_code),
            "{name} {opt} rc 不符\nstderr:\n{stderr}"
        );
        seen.push((stdout, code));
    }
    assert!(
        seen.iter().all(|x| *x == seen[0]),
        "{name}：三档不一致 {seen:?}"
    );
}

fn emit_c(name: &str) -> String {
    let entry = repo_root().join("tests/core").join(name);
    let out = std::env::temp_dir().join(format!("lx-scalar-{name}-{}.c", std::process::id()));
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
        "{name} 生成 C 失败：{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let c = std::fs::read_to_string(&out).expect("读生成 C 失败");
    let _ = std::fs::remove_file(&out);
    c
}

/// 遮蔽重命名后的槽位（`v_k_r{n}`）必须仍进帧值槽
#[test]
fn shadowed_scalar_enters_frame_slot() {
    check("unwind_scalar_shadow.lx", "105\n", 101);
    let c = emit_c("unwind_scalar_shadow.lx");
    assert!(c.contains("->v_k_r"), "遮蔽后的槽位没进值槽：{c}");
}

/// 复合赋值（`+=` / `-=` / `*=`）读写同一个值槽
#[test]
fn compound_assign_reads_frame_slot() {
    check("unwind_scalar_assign.lx", "22\n", 101);
    let c = emit_c("unwind_scalar_assign.lx");
    assert!(
        !c.contains("volatile int64_t v_k"),
        "标量还在靠 volatile：{c}"
    );
    assert!(c.contains("->v_k += "), "复合赋值没写到值槽：{c}");
}

/// `for i in a..b` 的循环变量进值槽（`for` 头部不带类型声明）
#[test]
fn range_for_binding_enters_frame_slot() {
    check("unwind_scalar_for.lx", "0\n1\n2\n", 101);
    let c = emit_c("unwind_scalar_for.lx");
    assert!(
        c.contains("for (_fr") && c.contains("->v_i = 0;"),
        "循环变量没进值槽：{c}"
    );
}

/// `for x in Vec` 的索引式绑定点进值槽
#[test]
fn vec_for_binding_enters_frame_slot() {
    check("unwind_scalar_for_vec.lx", "7\n8\n", 101);
    let c = emit_c("unwind_scalar_for_vec.lx");
    assert!(
        c.contains("->v_x = ((int64_t *)__v") || c.contains("->v_x = ((int64_t *)__s"),
        "向量绑定没进值槽：{c}"
    );
}

/// `match` 绑定（`decl_assign` 路径）进值槽
#[test]
fn match_binding_enters_frame_slot() {
    check("unwind_scalar_match.lx", "3\n6\n", 101);
    let c = emit_c("unwind_scalar_match.lx");
    assert!(c.contains("->v_v = m_scrut"), "match 绑定没进值槽：{c}");
}

/// 同一块里标量与聚合量共用值槽区
#[test]
fn mixed_scalar_and_aggregate_share_frame_slot() {
    check("unwind_scalar_mixed.lx", "3\n30\n", 101);
    let c = emit_c("unwind_scalar_mixed.lx");
    assert!(
        c.contains("->v_k =") && c.contains("->v_s.x"),
        "混布不合预期：{c}"
    );
}

/// 形参残留路径：仍用 `volatile`，不进值槽（函数级帧是阶段 4 的活）
#[test]
fn param_hoisted_to_slot() {
    check("unwind_scalar_param.lx", "9\n", 101);
    let c = emit_c("unwind_scalar_param.lx");
    // ③ §9 阶段 5 收口：形参搬进函数级帧的值槽（`lx_slot_enter(&_lx_fn, …)`），
    // 指针形态退回普通 `T *`，不再带 `volatile`（值槽是静态存储期）
    assert!(
        c.contains("lx_slot_enter(&_lx_fn, sizeof(int64_t))"),
        "形参没进值槽：{c}"
    );
    assert!(c.contains("(*v_n)"), "形参值槽映射不是 `(*v_n)`：{c}");
    assert!(
        !c.contains("volatile int64_t v_n"),
        "形参不该再带 volatile：{c}"
    );
}
