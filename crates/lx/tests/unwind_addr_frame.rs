//! ③ §9 阶段 3：取过地址的局部量（`addr` 集合）也进帧值槽。
//!
//! 阶段 1 把 `addr` 留在栈上，理由是 `volatile T *` 会传染 GC 根与 `drop` 形参；
//! 代价是这些槽位在 `longjmp` 之后读到寄存器残值（`-O2` 实测 4484040919）。
//! 阶段 3 把它们一并搬进值槽：槽位是 `__thread` 静态存储期，取址自然变成
//! `&_fr{fid}->v_x`，地址有效期从「到块尾」拉长到「到帧回收（清理序列跑完）」。
//!
//! 用例在 `tests/core/unwind_addr_*.lx`，`-O0/-O1/-O2` 三档输出必须一致。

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
    // 同一个测试二进制里的多个用例会并发跑：文件名必须逐次唯一，
    // 否则一边 `fs::write` 截断、另一边 `exec` 就撞 `Text file busy (ETXTBSY)`。
    static SCRIPT_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = SCRIPT_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!("lx-cc-addr-{opt}-{}-{n}.sh", std::process::id()));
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
    let out = std::env::temp_dir().join(format!("lx-addr-{name}-{}.c", std::process::id()));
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

/// 取过地址的标量进值槽：`&mut k` 落到 `&_fr{fid}->v_k`
#[test]
fn addr_scalar_enters_frame_slot() {
    check("unwind_addr_scalar.lx", "12\n", 101);
    let c = emit_c("unwind_addr_scalar.lx");
    assert!(c.contains("->v_k"), "取过地址的标量没进值槽：{c}");
    assert!(
        !c.contains("volatile int64_t v_k"),
        "取过地址的标量还在靠 volatile：{c}"
    );
}

/// 聚合量取过地址（借给 `&mut` 形参）后仍进值槽，字段写改正落到槽位
#[test]
fn addr_aggregate_enters_frame_slot() {
    check("unwind_addr_struct.lx", "9\n", 101);
    let c = emit_c("unwind_addr_struct.lx");
    assert!(c.contains("->v_s.x"), "取过地址的聚合量没进值槽：{c}");
    assert!(
        c.contains("(&_fr") && c.contains("v_q"),
        "取址没落到值槽上：{c}"
    );
}

/// GC 根登记跟着槽位走：`lx_gc_push(&_fr…->v_vs)`，且出链在清理之后回收
#[test]
fn addr_gc_root_follows_frame_slot() {
    check("unwind_addr_vec.lx", "5\n", 101);
    let c = emit_c("unwind_addr_vec.lx");
    assert!(
        c.contains("lx_gc_push(&_fr") && c.contains("->v_vs"),
        "GC 根没登记到值槽地址上：{c}"
    );
    // 不变量：根一定在帧回收之前弹出（`lx_gc_scope_pop()` 先于 `lx_frame_release`）
    let tail = c
        .split_once("_lx_clean_")
        .map(|(_, t)| t)
        .expect("找不到块的清理标签");
    let pop = tail
        .find("lx_gc_scope_pop();")
        .expect("清理段没有归还 GC 作用域");
    let rel = tail.find("lx_frame_release(").expect("清理段没有回收帧");
    assert!(pop < rel, "GC 根在帧回收之后才弹，地址已被回收：{tail}");
}
