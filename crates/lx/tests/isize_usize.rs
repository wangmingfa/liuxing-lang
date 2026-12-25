//! `isize` / `usize` 的 `impl`：`CTy` 新增 `Isize` / `Usize` 两个逻辑变体，
//! C 侧仍与 `i64` 同为 `int64_t`，但 impl 表键独立。
//!
//! 守四件事：
//!
//! 1. 三张表互不覆盖——`impl i64` / `impl isize` / `impl usize` 同名方法各走各的，
//!    `-O0/-O1/-O2` 三档输出逐字节相同；
//! 2. 容器元素与结构体字段能反推出正确表键（`Vec<usize>`、`struct { m: usize }`）；
//! 3. 逻辑变体不进 mangle：`Vec<usize>` 的 C 名字仍是 `lx_vec_i64`，与改前逐字相同；
//! 4. 边界口径：负数 `isize` 按 64 位有符号算，`usize` 仍走有符号口径（真无符号是另一条 P3）。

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
    static SCRIPT_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = SCRIPT_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path =
        std::env::temp_dir().join(format!("lx-cc-isize-{opt}-{}-{n}.sh", std::process::id()));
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
            code,
            Some(want_code),
            "{name} {opt} rc 不符\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert_eq!(
            stdout, want_out,
            "{name} {opt} stdout 不符\nstderr:\n{stderr}"
        );
        seen.push((stdout, code));
    }
    assert!(
        seen.iter().all(|x| *x == seen[0]),
        "{name}：三档不一致 {seen:?}"
    );
}

fn emit_c(name: &str) -> String {
    static EMIT_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = EMIT_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let entry = repo_root().join("tests/core").join(name);
    let out = std::env::temp_dir().join(format!("lx-isize-{name}-{}-{n}.c", std::process::id()));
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

/// 抠出 C 里某个函数从签名到配对 `}` 的正文（与 tls_single_frame.rs 同一套排版约定）
fn fn_body<'a>(c: &'a str, sig: &str) -> &'a str {
    // 先定位函数定义（同一行以 `{` 收尾），跳过前面以 `;` 收尾的前置声明
    let mut start = 0;
    let mut s = None;
    while let Some(idx) = c[start..].find(sig) {
        let abs = start + idx;
        let line_end = c[abs..].find('\n').unwrap_or(c.len() - abs);
        if c[abs..abs + line_end].trim_end().ends_with('{') {
            s = Some(abs);
            break;
        }
        start = abs + sig.len();
    }
    let s = s.unwrap_or_else(|| panic!("生成的 C 里找不到函数定义：{sig}"));
    let rest = &c[s..];
    let e = rest
        .find("\n}\n")
        .unwrap_or_else(|| panic!("函数 {sig} 没有闭合"));
    &rest[..e]
}

/// 三张 impl 表各自跑通，三档输出逐字节一致；同时锁住边界口径
#[test]
fn isize_usize_impl_paths_agree_across_opt_levels() {
    check(
        "isize_usize_impl.lx",
        "80\n\
90\n\
60\n\
30\n\
40\n\
21\n\
-42\n\
21\n\
-2147483649\n\
-2147483648\n\
-1073741824\n\
true\n\
2147483649\n\
true\n\
18446744073709551615\n\
1073741824\n\
42\n\
44\n",
        0,
    );
}

/// 三张 impl 表各自独立：同名方法在 C 里有三个不同的符号
#[test]
fn impl_tables_are_distinct() {
    let c = emit_c("isize_usize_impl.lx");
    for (key, val) in [("i64", "60"), ("isize", "80"), ("usize", "90")] {
        let sig = format!("static int64_t lx_impl_{key}_tag(");
        let body = fn_body(&c, &sig);
        assert!(
            body.contains(&format!("INT64_C({val})")),
            "`impl {key}` 的 tag 体不对：{body}"
        );
    }
}

/// usize 真无符号后 mangle 独立：`Vec<usize>` 落 `lx_vec_usize`（C 侧
/// `uint64_t`，与 `lx_vec_i64` 分开——否则 `typedef uint64_t i64` 与先前的
/// `typedef int64_t i64` 重定义冲突）。`isize` 仍与 `i64` 共用名。
#[test]
fn usize_vec_mangles_as_usize() {
    let c = emit_c("isize_usize_impl.lx");
    assert!(
        c.contains("lx_vec_usize"),
        "`Vec<usize>` 应当落 `lx_vec_usize`"
    );
    assert!(!c.contains("lx_vec_isize"), "不该有 `lx_vec_isize`");
}
