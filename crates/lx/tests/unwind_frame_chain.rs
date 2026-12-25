//! §9 阶段 1：帧链值槽（方案 C）。
//!
//! 原缺陷：`defer println(s.x)` 在 `-O0` 正确，`-O1/-O2` 打出 `73896` 之类的
//! 垃圾值。根因是 C11 7.13.2.1：`setjmp` 与 `longjmp` 之间被修改过的自动存储期
//! 变量，`longjmp` 回来后值「不确定」，编译器可以把聚合量存在寄存器里并在
//! 展开路径上读到陈旧副本。
//!
//! 阶段 1 的做法：清理路径触达（`byval ∖ addr`）的聚合量搬进帧链 arena
//!（静态存储期，不受这条约束），不靠 `volatile`。标量仍走现有 `volatile` 路径。
//! 用例在 `tests/core/unwind_frame_*.lx`，这里按 `-O0/-O1/-O2` 三档各跑一遍：
//! 三档输出必须逐档一致。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// `-O` 只认命令行最后一个：包一层 `cc "$@" -O<n>`，让 `lx` 自己那条
/// `-std=c11 -O1 -pthread` 被后面的旗标盖掉。
#[cfg(unix)]
fn cc_with_opt(opt: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    // 同一个测试二进制里的多个用例会并发跑，pid 相同、opt 也可能相同：
    // 文件名必须逐次唯一，否则一边 `fs::write` 截断、另一边 `exec` 就撞
    // `Text file busy (ETXTBSY)`（ubuntu 上 12-13 实测偶发）。
    static SCRIPT_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = SCRIPT_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path =
        std::env::temp_dir().join(format!("lx-cc-frame-{opt}-{}-{n}.sh", std::process::id()));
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

/// 聚合量字段：`defer println(s.x)` 必须读到最后一次写入的值
#[test]
fn aggregate_field_read_back() {
    check("unwind_frame_struct.lx", "4\n", 101);
}

/// 整体按值传参：展开路径上把结构体整个交给函数
#[test]
fn aggregate_passed_by_value() {
    check("unwind_frame_byval.lx", "30\n", 101);
}

/// 数组值槽：只能 `memcpy` 落值，C 里数组不能整体赋值
#[test]
fn array_slot_uses_memcpy() {
    check("unwind_frame_array.lx", "33\n", 101);
}

/// 多个值槽区叠在同一函数：内层回收不能连累外层
#[test]
fn nested_slots_are_released_per_block() {
    check("unwind_frame_nested.lx", "41\n6\n3\n", 101);
}

/// 早退穿过多层帧，其中外层没值槽：只值槽层能走原语
#[test]
fn early_return_across_mixed_frames() {
    check("unwind_frame_early.lx", "6\n7\n", 0);
}
