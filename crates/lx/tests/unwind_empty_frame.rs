//! ③ §9 阶段 4：空帧裁剪。
//!
//! `while` 体这类块里没有任何清理可跑，那套 `lx_unwind_frame` + `setjmp`
//! 降落垫对语义没有贡献。阶段 4 用**语法判据**（`block_needs_frame`）把它们
//! 整层省掉：不压帧、不发 `setjmp`、不登记 GC 作用域；放宽后的热循环体
//! （无 `let`/清理/`?`/match）连块尾的 `lx_cleanup_flush` +
//! `LX_RETHROW_IF_PANICKING` 也一并省掉。
//!
//! 这里守两件事：
//!
//! 1. 语义完全等价——`tests/core/unwind_empty_frame.lx` 里同一个计算写两遍
//!    （空帧版 / 有帧版），`-O0/-O1/-O2` 三档输出必须逐字节相同；
//! 2. 裁剪真的发生了——直接数生成的 C：空帧循环体里不许出现 `setjmp`，
//!    带 `let` 的同一个循环体必须还有。只认结构不认块编号（`_lx_u*` 会漂）。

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
    // `Text file busy (ETXTBSY)`。
    static SCRIPT_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = SCRIPT_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "lx-cc-emptyframe-{opt}-{}-{n}.sh",
        std::process::id()
    ));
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
    // 同一个用例文件会被好几个用例共用，路径必须逐次唯一：一边 `fs::write`
    // 一边被另一个用例删掉，另一边 `read_to_string` 就是 NotFound。
    static EMIT_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = EMIT_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let entry = repo_root().join("tests/core").join(name);
    let out =
        std::env::temp_dir().join(format!("lx-emptyframe-{name}-{}-{n}.c", std::process::id()));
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

/// 把一段临时源码编成 C——比对「同一个循环体加不加 `let`」只差几个 `setjmp`。
fn emit_c_src(tag: &str, src: &str) -> String {
    let dir = std::env::temp_dir().join(format!("lx-emptyframe-src-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    let entry = dir.join("probe.lx");
    std::fs::write(&entry, src).expect("写临时源码失败");
    let out = dir.join("probe.c");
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
        "{tag} 生成 C 失败：{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let c = std::fs::read_to_string(&out).expect("读生成 C 失败");
    let _ = std::fs::remove_file(&out);
    c
}

fn setjmps(c: &str) -> usize {
    c.matches("lx_setjmp(").count()
}

/// 抠出 C 里某个函数从签名到配对 `}` 的正文。函数名稳定、块编号不稳定，
/// 所以断言只认函数名与结构，不认 `_lx_u*` 的号码。
fn fn_body<'a>(c: &'a str, sig: &str) -> &'a str {
    let s = c
        .find(sig)
        .unwrap_or_else(|| panic!("生成的 C 里找不到函数：{sig}"));
    let rest = &c[s..];
    let e = rest
        .find("\n}\n")
        .unwrap_or_else(|| panic!("函数 {sig} 没有闭合"));
    &rest[..e]
}

/// 空帧版 / 有帧版同一个计算：输出必须逐字节相同（三档一致）
#[test]
fn frameless_and_kept_blocks_agree() {
    check("unwind_empty_frame.lx", "15\n15\n1\n8\n2\n1\n", 101);
}

/// 空帧循环体里不许有降落垫：整段就是「赋值 + 块尾 flush/rethrow」
#[test]
fn frameless_loop_body_has_no_landing_pad() {
    let c = emit_c("unwind_empty_frame.lx");
    // 注意：std 的泛型实例里也有 `while (v_i < v_n)`（名字是碰巧），
    // 所以断言必须先裁到目标函数里面。
    let frameless = fn_body(&c, "static int64_t lx_frameless(int64_t a0) {");
    // 放宽后的无帧循环：不仅没有 scope/状态机插桩，连尾部的
    // cleanup_flush / rethrow 也一并省掉（体内无清理项、无 `?`/match）。
    let trimmed_body = "while (v_i < v_n) {\n        v_k = (v_k + INT64_C(2));\n        v_s.x = (v_s.x + INT64_C(3));\n        v_i += INT64_C(1);\n        lx_cont_";
    assert_eq!(
        frameless.matches(trimmed_body).count(),
        1,
        "空帧循环体里还留着帧装置：\n{frameless}"
    );
    let loop_start = frameless.find("while (v_i < v_n) {").unwrap();
    let loop_end = frameless[loop_start..].find("lx_brk_").unwrap() + loop_start;
    let loop_src = &frameless[loop_start..loop_end];
    assert!(
        !loop_src.contains("lx_gc_scope_push")
            && !loop_src.contains("_lx_st")
            && !loop_src.contains("lx_cleanup_flush")
            && !loop_src.contains("LX_RETHROW_IF_PANICKING"),
        "放宽后的无帧循环仍带每轮插桩：\n{loop_src}"
    );
    // 函数体块自己还带一个（它有 `let`）：循环体一个都没贡献
    assert_eq!(
        frameless.matches("lx_setjmp(").count(),
        1,
        "空帧循环体多了降落垫：\n{frameless}"
    );
    // 同一个条件的循环体，只是体里多了一条 `let`：帧必须还在，但阶段 5 之后
    // 它不再自己发降落垫，只在块入口记一个分派号（`_lx_st = n;`）
    let kept = fn_body(&c, "static int64_t lx_kept(int64_t a0) {");
    assert!(
        kept.contains("while (v_i < v_n) {\n        lx_gc_scope_push();\n        _lx_st = "),
        "有清理的块被误裁了：\n{kept}"
    );
    assert_eq!(
        kept.matches("lx_setjmp(").count(),
        1,
        "函数级单帧之后，块体不该再有降落垫：\n{kept}"
    );
}

/// 函数体只有尾表达式 / 只有一条 `return`：整条函数帧都被裁掉
#[test]
fn function_level_empty_frame_is_trimmed() {
    let c = emit_c("unwind_empty_frame.lx");
    for sig in [
        "static int64_t lx_add1(int64_t a0) {",
        "static int64_t lx_bare_return(int64_t a0) {",
    ] {
        let body = fn_body(&c, sig);
        assert!(
            !body.contains("lx_setjmp(") && !body.contains("lx_unwind_frame"),
            "{sig} 还带着空帧：\n{body}"
        );
        assert!(
            !body.contains("_lx_clean_"),
            "{sig} 还留着降落垫标签：\n{body}"
        );
    }
    // 反例：函数体只有一条 `while`（判空帧），而循环体里有 `let` + 调用 → 循环体有帧。
    // 阶段 5 之后这层帧挂在函数级 `_lx_fn` 上，函数体自己那层仍旧是裁掉的：
    // 全函数只有入口那一个降落垫，`while` 体在它下面记分派号。
    let crossed = fn_body(&c, "static int64_t lx_crossed(int64_t a0) {");
    assert!(
        crossed.contains("lx_setjmp(_lx_fn.jb)") && setjmps(crossed) == 1,
        "`lx_crossed` 没有函数级帧：\n{crossed}"
    );
    assert!(
        crossed.contains(
            "    while (v_start < INT64_C(3)) {\n        lx_gc_scope_push();\n        _lx_st = "
        ),
        "`lx_crossed` 的循环体帧没接上函数单帧：\n{crossed}"
    );
}

/// 数 `setjmp`：阶段 5 之后块帧不再花降落垫——同一个循环体加不加 `let`，
/// `setjmp` 总数必须一样；差别只剩多出来的一个分派号与一层 GC 作用域。
#[test]
fn block_frames_cost_no_extra_setjmp() {
    let empty = emit_c_src(
        "empty",
        "fn main() {\n    let outer = \"o\"\n    let mut i = 0_i64\n    let mut k = 0_i64\n    while i < 3 {\n        k = k + 1_i64\n        i += 1_i64\n    }\n    println(k)\n}\n",
    );
    let kept = emit_c_src(
        "kept",
        "fn main() {\n    let outer = \"o\"\n    let mut i = 0_i64\n    let mut k = 0_i64\n    while i < 3 {\n        let tag = \"x\"\n        let step = 1_i64\n        k = k + step\n        i += 1_i64\n    }\n    println(k)\n}\n",
    );
    assert_eq!(
        setjmps(&kept),
        setjmps(&empty),
        "块帧又开始花降落垫了（函数级单帧被破）：empty={} kept={}",
        setjmps(&empty),
        setjmps(&kept)
    );
    // 分派表与 GC 作用域仍然跟着「块要不要帧」走
    assert_eq!(
        kept.matches("\n        case ").count(),
        empty.matches("\n        case ").count() + 1,
        "多出来的那个块没登记分派号"
    );
    assert_eq!(
        kept.matches("lx_gc_scope_push();").count(),
        empty.matches("lx_gc_scope_push();").count() + 1,
        "空帧裁剪失效：空体也登记了 GC 作用域"
    );
}

/// benchmark 热路径护栏：生成 C 必须保留循环无帧插桩、Vec push 内联、
/// i64/str 单态化排序、Vec<str>::join 单次分配以及 GC 单线程分配快路径。
#[test]
fn bench_hot_paths_emit_c_fast_paths() {
    let src = "fn main() {\n    let mut xs: Vec<i64> = Vec::new()\n    xs.push(3)\n    xs.sort()\n    let mut parts: Vec<str> = Vec::new()\n    parts.push(\"a\")\n    let joined = parts.join(\",\")\n    let mut i: i64 = 0\n    while i < 10 {\n        xs.push(i)\n        i = i + 1\n    }\n    println(joined.len() + xs.len())\n}\n";
    let c = emit_c_src("bench_hot", src);
    assert!(
        c.contains("static inline void lx_vec_i64_push("),
        "Vec push 快路径应保留 static inline"
    );
    assert!(
        c.contains("static void lx_vec_i64_push_slow(")
            && c.contains("static void lx_vec_i64_sort(lx_vec_i64 *v)")
            && c.contains("int64_t stack_tmp[1024];"),
        "Vec<i64>::push 慢路径/单态化排序 helper 缺失"
    );
    assert!(
        c.contains("lx_vec_i64_sort(&v_xs)"),
        "Vec<i64>::sort() 应直接调用 C 级单态化排序"
    );
    assert!(
        c.contains("static lx_str lx_vec_s_join_parts(const lx_vec_s *v, lx_str sep)")
            && c.contains("lx_vec_s_join_parts("),
        "Vec<str>::join 应走单次分配 C helper"
    );
    assert!(
        c.contains("static inline void *lx_gc_alloc_impl(size_t size, int raw) {")
            && c.contains("lx_gc_free[cls]")
            && c.contains("lx_gc_alloc_slow(size, raw)"),
        "GC 单线程分配快路径缺失（会退回到每次 safepoint/加锁）"
    );
    let loop_start = c
        .find("for (; _k")
        .or_else(|| c.find("for (int64_t _k"))
        .expect("找不到基准热循环（向量化 push 循环）");
    let loop_end = c[loop_start..]
        .find("v_xs = _v")
        .map(|i| loop_start + i)
        .unwrap_or(c.len());
    let loop_src = &c[loop_start..loop_end];
    assert!(
        loop_src.contains("_p")
            && loop_src.contains("_i0")
            && !loop_src.contains("lx_gc_scope_push")
            && !loop_src.contains("_lx_st")
            && !loop_src.contains("lx_cleanup_flush"),
        "benchmark 热循环仍带每轮帧插桩：\n{loop_src}"
    );
}
