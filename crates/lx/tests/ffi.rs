//! FFI（FFI 稿 v1.2 阶段 0–2）端到端回归。
//!
//! 覆盖：标量 ABI + 默认/symbol 重命名 + P13 去重、`#[ffi(...)]` 校验与
//! borrow/owned 契约（LX0319/0320/0321/0322/0324/0325/0326/0327）、
//! P8 `Ptr<T>`、P4-B 字符串 `char* + len`、P9 调用期 keep、P10 move、P11
//! `FfiError`/`last_error()`、P12 纯标量 struct、P15 阻塞期停世、`[[ffi]]`
//! 外部 C 源编译缓存与 `--split` 链接。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn lx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lx"))
}

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lx-ffi-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(path: &Path, text: &str) {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

/// 单文件 `lx check` 输出。
fn assert_check_err(name: &str, src: &str, code: &str) {
    let dir = tmp_dir(name);
    let file = dir.join("main.lx");
    write(&file, src);
    let out = lx().arg("check").arg(&file).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !out.status.success(),
        "应当报 `{code}` 却通过了\nsource:\n{src}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("error[{code}]")),
        "期望 `{code}`\nsource:\n{src}\nstderr:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 建一个带 `lx.toml` + `[[ffi]] source` 的最小工程，返回入口文件路径。
fn project(name: &str, main_src: &str, adapter_c: Option<&str>) -> PathBuf {
    let dir = tmp_dir(name);
    let mut toml = String::from(
        "[package]\nname = \"ffi_test\"\n\n[[bin]]\nname = \"ffi_test\"\npath = \"main.lx\"\n",
    );
    if adapter_c.is_some() {
        toml.push_str("\n[[ffi]]\nsource = \"ffi/adapter.c\"\n");
    }
    write(&dir.join("lx.toml"), &toml);
    write(&dir.join("main.lx"), main_src);
    if let Some(c) = adapter_c {
        write(&dir.join("ffi/adapter.c"), c);
    }
    dir.join("main.lx")
}

fn run_project(
    name: &str,
    main_src: &str,
    adapter_c: Option<&str>,
    env: &[(&str, &str)],
) -> Output {
    let entry = project(name, main_src, adapter_c);
    let mut cmd = lx();
    cmd.arg("run").arg(&entry);
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

fn stdout_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

fn stderr_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n")
}

// ---------------------------------------------------------------------------
// 阶段 1：标量 ABI / 默认符号 / P13 去重
// ---------------------------------------------------------------------------

#[test]
fn scalar_extern_abs_and_getpid_run() {
    let src = r#"#[ffi(symbol = "abs")]
extern fn c_abs(x: i32): i32;

#[ffi(abi = "c", symbol = "getpid")]
extern fn c_getpid(): i32;

fn main() {
    println(c_abs(-5))
    println(c_abs(7))
    println(c_getpid() > 0)
}
"#;
    let out = run_project("scalar_basic", src, None, &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "5\n7\ntrue\n");
}

#[test]
fn duplicate_symbol_same_sig_emits_one_decl() {
    let dir = tmp_dir("dedupe");
    let src = r#"#[ffi(symbol = "abs")]
extern fn c_abs(x: i32): i32;

#[ffi(symbol = "abs")]
extern fn c_abs2(x: i32): i32;

fn main() {
    println(c_abs(-1) + c_abs2(2))
}
"#;
    let file = dir.join("main.lx");
    write(&file, src);
    let cfile = dir.join("out.c");
    let out = lx()
        .arg("build")
        .arg(&file)
        .arg("--emit-c")
        .arg("--c")
        .arg(&cfile)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr_of(&out));
    let c = std::fs::read_to_string(&cfile).unwrap();
    assert_eq!(
        c.matches("extern int32_t abs(").count(),
        1,
        "P13：同 symbol 只能发一份 C 声明"
    );
    assert!(
        !c.contains("lx_c_abs(") && !c.contains("lx_c_abs2("),
        "extern fn 不应生成 lx_ 原型/定义"
    );
    // 调用点包了 P15 的 enter/exit，且参数先落临时量
    assert!(c.contains("lx_gc_blocking_enter();"));
    assert!(c.contains("lx_gc_blocking_exit();"));
}

#[test]
fn conflicting_signature_for_same_symbol_is_lx0324() {
    let src = r#"#[ffi(symbol = "abs")]
extern fn a(x: i32): i32;

#[ffi(symbol = "abs")]
extern fn b(x: i64): i64;

fn main() {}
"#;
    assert_check_err("conflict_sym", src, "LX0324");
}

#[test]
fn module_fn_default_symbol_is_flat_leaf_name() {
    let dir = tmp_dir("module_symbol");
    write(&dir.join("m.lx"), "pub extern fn mock_val(): i32;\n");
    let file = dir.join("main.lx");
    write(
        &file,
        r#"fn main() {
    println(@m::mock_val())
}
"#,
    );
    let cfile = dir.join("out.c");
    let out = lx()
        .arg("build")
        .arg(&file)
        .arg("--emit-c")
        .arg("--c")
        .arg(&cfile)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr_of(&out));
    let c = std::fs::read_to_string(&cfile).unwrap();
    assert!(
        c.contains("extern int32_t mock_val(void);"),
        "P13：缺省 symbol 用 lx 函数名，不带模块前缀\n{}",
        stderr_of(&out)
    );
}

// ---------------------------------------------------------------------------
// 属性 / 签名校验
// ---------------------------------------------------------------------------

#[test]
fn ffi_attr_only_on_extern_fn() {
    let src = "#[ffi(symbol = \"abs\")]\nfn f(x: i32): i32 { x }\nfn main() {}\n";
    assert_check_err("attr_on_fn", src, "LX0320");
}

#[test]
fn ffi_attr_content_errors() {
    let cases = [
        (
            "bad_abi",
            "#[ffi(abi = \"stdc\")]\nextern fn f(): i32;\nfn main() {}\n",
            "LX0320",
        ),
        (
            "abi_list",
            "#[ffi(abi = [\"c\"])]\nextern fn f(): i32;\nfn main() {}\n",
            "LX0320",
        ),
        (
            "unknown_key",
            "#[ffi(link = \"m\")]\nextern fn f(): i32;\nfn main() {}\n",
            "LX0320",
        ),
        (
            "bad_symbol",
            "#[ffi(symbol = \"1bad\")]\nextern fn f(): i32;\nfn main() {}\n",
            "LX0320",
        ),
        (
            "symbol_list",
            "#[ffi(symbol = [\"abs\"])]\nextern fn f(): i32;\nfn main() {}\n",
            "LX0320",
        ),
        (
            "borrow_scalar",
            "#[ffi(symbol = \"f\", borrow = [\"x\"])]\nextern fn sf(x: i32): i32;\nfn main() {}\n",
            "LX0319",
        ),
        (
            "borrow_unknown",
            "#[ffi(symbol = \"f\", borrow = [\"nope\"])]\nextern fn sf(x: &str): i32;\nfn main() {}\n",
            "LX0319",
        ),
        (
            "borrow_dup",
            "#[ffi(symbol = \"f\", borrow = [\"s\", \"s\"])]\nextern fn sf(s: &str): i32;\nfn main() {}\n",
            "LX0319",
        ),
        (
            "borrow_owned_both",
            "#[ffi(symbol = \"f\", borrow = [\"s\"], owned = [\"s\"])]\nextern fn sf(s: &str): i32;\nfn main() {}\n",
            "LX0319",
        ),
        (
            "owned_scalar",
            "#[ffi(symbol = \"f\", owned = [\"x\"])]\nextern fn sf(x: i64): i64;\nfn main() {}\n",
            "LX0319",
        ),
        (
            "owned_str",
            "#[ffi(symbol = \"f\", owned = [\"s\"])]\nextern fn sf(s: &str): i32;\nfn main() {}\n",
            "LX0319",
        ),
    ];
    for (name, src, code) in cases {
        assert_check_err(name, src, code);
    }
}

#[test]
fn extern_signature_type_checks() {
    let cases = [
        // &str 缺 borrow
        (
            "str_no_borrow",
            "extern fn f(s: &str): i32;\nfn main() {}\n",
            "LX0322",
        ),
        // 普通引用不支持
        (
            "ref_param",
            "extern fn f(x: &i32): i32;\nfn main() {}\n",
            "LX0321",
        ),
        // 容器不可跨 FFI
        (
            "vec_param",
            "extern fn f(x: Vec<i32>): i32;\nfn main() {}\n",
            "LX0321",
        ),
        // 返回 str 暂不支持（方案 B 只有参数）
        ("str_ret", "extern fn f(): str;\nfn main() {}\n", "LX0321"),
        // f32 尚未落地
        (
            "f32_param",
            "extern fn f(x: f32): i32;\nfn main() {}\n",
            "LX0321",
        ),
        // 泛型 extern fn
        (
            "generic",
            "extern fn f<T>(x: T): i32;\nfn main() {}\n",
            "LX0321",
        ),
        // 含非标量字段的 struct
        (
            "bad_struct",
            "struct Bad { s: str }\nextern fn f(b: Bad): i32;\nfn main() {}\n",
            "LX0321",
        ),
        // Ptr 缺实参
        (
            "ptr_no_arg",
            "extern fn f(p: Ptr): i32;\nfn main() {}\n",
            "LX0325",
        ),
        // Ptr 形参缺 borrow/owned 标注
        (
            "ptr_no_contract",
            "extern fn f(p: Ptr<()>): i32;\nfn main() {}\n",
            "LX0322",
        ),
    ];
    for (name, src, code) in cases {
        assert_check_err(name, src, code);
    }
}

// ---------------------------------------------------------------------------
// P8 Ptr 语义负向
// ---------------------------------------------------------------------------

#[test]
fn ptr_capabilities_are_rejected() {
    let prefix = r#"#[ffi(symbol = "lx_mk")]
extern fn c_mk(): Ptr<()>;

fn main() {
    let p = c_mk()
"#;
    let deref = format!("{prefix}    let x = *p\n    println(c_mk() == p)\n}}\n");
    assert_check_err("ptr_deref", &deref, "LX0326");
    let arith = format!("{prefix}    let q = p + 1\n    println(c_mk() == p)\n}}\n");
    assert_check_err("ptr_arith", &arith, "LX0327");
    let index = format!("{prefix}    let q = p[0]\n    println(c_mk() == p)\n}}\n");
    assert_check_err("ptr_index", &index, "LX0327");
}

#[test]
fn owned_ptr_use_after_move_is_lx0201() {
    let src = r#"#[ffi(symbol = "lx_mk")]
extern fn c_mk(): Ptr<()>;

#[ffi(symbol = "lx_free", owned = ["p"])]
extern fn c_free(p: Ptr<()>): ();

#[ffi(symbol = "lx_get", borrow = ["p"])]
extern fn c_get(p: Ptr<()>): i32;

fn main() {
    let p = c_mk()
    c_free(p)
    println(c_get(p))
}
"#;
    assert_check_err("owned_move", src, "LX0201");
}

#[test]
fn extern_fn_is_not_a_first_class_value() {
    let dir = tmp_dir("extern_value");
    let file = dir.join("main.lx");
    write(
        &file,
        r#"#[ffi(symbol = "abs")]
extern fn c_abs(x: i32): i32;

fn main() {
    let f = c_abs
    println(f(1))
}
"#,
    );
    let out = lx().arg("run").arg(&file).output().unwrap();
    let err = stderr_of(&out);
    assert!(!out.status.success(), "应拒绝把 extern fn 当值：\n{err}");
    assert!(err.contains("LX0321"), "期望 LX0321：\n{err}");
}

// ---------------------------------------------------------------------------
// 阶段 2：字符串 / Ptr / 结构体 / 错误映射 / GC 协议
// ---------------------------------------------------------------------------

const ADAPTER_BASIC: &str = r#"#include <stdint.h>
#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

int64_t lx_ffi_strlen(const char *s, int64_t n) {
    (void)s;
    return n;
}

int64_t lx_ffi_strlen2(const char *s, int64_t n) {
    (void)s;
    return n;
}

int32_t lx_ffi_first_byte(const char *s, int64_t n) {
    return n > 0 ? (int32_t)(unsigned char)s[0] : -1;
}

int32_t lx_ffi_fail_enoent(void) {
    errno = ENOENT;
    return -1;
}

typedef struct { int32_t x; } Box;

void *lx_ffi_box_make(int32_t x) {
    Box *b = (Box *)malloc(sizeof(Box));
    b->x = x;
    return b;
}

void *lx_ffi_box_make_or_null(int32_t flag) {
    if (!flag) return NULL;
    return lx_ffi_box_make(99);
}

int32_t lx_ffi_box_is_null(void *p) { return p == NULL; }

int32_t lx_ffi_box_get(void *p) { return ((Box *)p)->x; }

void lx_ffi_box_add(void *p, int32_t d) { ((Box *)p)->x += d; }

void lx_ffi_box_free(void *p) { free(p); }

int32_t lx_ffi_sum_pt(int32_t x, int64_t y) { return (int32_t)((int64_t)x + y); }

void lx_ffi_sleep_ms(int64_t ms) {
    struct timespec ts;
    ts.tv_sec = (time_t)(ms / 1000);
    ts.tv_nsec = (long)((ms % 1000) * 1000000L);
    while (nanosleep(&ts, &ts) == -1) {}
}

int32_t lx_ffi_check_delayed(const char *s, int64_t n) {
    lx_ffi_sleep_ms(120);
    const char *want = "hello-ffi";
    if (n != 9) return -1;
    return memcmp(s, want, 9) == 0 ? 1 : 0;
}
"#;

#[test]
fn string_borrow_abi_b_and_errno_mapping() {
    let src = r#"#[ffi(symbol = "lx_ffi_strlen", borrow = ["s"])]
extern fn c_len(s: &str): i64;

#[ffi(symbol = "lx_ffi_strlen2", borrow = ["s"])]
extern fn c_len_val(s: str): i64;

#[ffi(symbol = "lx_ffi_first_byte", borrow = ["s"])]
extern fn c_first(s: &str): i32;

#[ffi(symbol = "lx_ffi_fail_enoent")]
extern fn c_fail(): i32;

fn main() {
    let a = "hello"
    println(c_len(&a))
    println(c_len(&"世界"))
    println(c_len_val("abc"))
    println(c_first(&"A"))
    if c_fail() < 0 {
        let e = FfiError { code: last_error(), msg: Option::Some("no such file") }
        println(e.code)
        match e.msg {
            Option::Some(m) => println(m),
            Option::None => println("none"),
        }
    }
}
"#;
    let out = run_project("str_errno", src, Some(ADAPTER_BASIC), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "5\n6\n3\n65\n2\nno such file\n");
}

#[test]
fn ptr_borrow_owned_and_nullable_option() {
    let src = r#"#[ffi(symbol = "lx_ffi_box_make")]
extern fn box_make(x: i32): Ptr<()>;

#[ffi(symbol = "lx_ffi_box_make_or_null")]
extern fn box_make_or_null(flag: i32): Ptr<()>;

#[ffi(symbol = "lx_ffi_box_is_null", borrow = ["p"])]
extern fn box_is_null(p: Ptr<()>): bool;

#[ffi(symbol = "lx_ffi_box_get", borrow = ["p"])]
extern fn box_get(p: Ptr<()>): i32;

#[ffi(symbol = "lx_ffi_box_add", borrow = ["p"])]
extern fn box_add(p: Ptr<()>, d: i32): ();

#[ffi(symbol = "lx_ffi_box_free", owned = ["p"])]
extern fn box_free(p: Ptr<()>): ();

fn make_checked(flag: i32): Option<Ptr<()>> {
    let p = box_make_or_null(flag)
    if box_is_null(p) {
        Option::None
    } else {
        Option::Some(p)
    }
}

fn main() {
    let p = box_make(40)
    box_add(p, 2)
    println(box_get(p))
    println(box_get(p))
    println(p == p)
    match make_checked(1) {
        Option::Some(q) => {
            println(box_get(q))
            box_free(q)
        }
        Option::None => println(-1),
    }
    match make_checked(0) {
        Option::Some(_) => println(-2),
        Option::None => println(0),
    }
    box_free(p)
}
"#;
    let out = run_project("ptr_contract", src, Some(ADAPTER_BASIC), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "42\n42\ntrue\n99\n0\n");
}

#[test]
fn scalar_struct_by_value_roundtrip() {
    let src = r#"struct Pt {
    x: i32,
    y: i64,
}

#[ffi(symbol = "lx_ffi_sum_pt")]
extern fn c_sum(p: Pt): i32;

fn main() {
    let p = Pt { x: 3, y: 40 }
    println(c_sum(p))
}
"#;
    let out = run_project("struct_by_value", src, Some(ADAPTER_BASIC), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "43\n");
}

#[test]
fn p9_borrow_string_is_kept_during_extern_call_under_gc_pressure() {
    let src = r#"#[ffi(symbol = "lx_ffi_check_delayed", borrow = ["s"])]
extern fn c_check(s: &str): i32;

fn main() {
    let h = spawn_thread {
        let mut t = 0_i64
        let mut j = 0_i64
        while j < 40000 {
            let g = `garbage-${j}`
            t += g.len() as i64
            j += 1
        }
        t
    }
    let mut s = "hello" + "-"
    s = s + "ffi"
    println(c_check(&s))
    println(h.await > 0)
}
"#;
    let out = run_project(
        "p9_keep",
        src,
        Some(ADAPTER_BASIC),
        &[("LX_GC_THRESHOLD", "8192"), ("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "1\ntrue\n");
}

#[test]
fn p15_thread_blocked_in_ffi_does_not_stall_gc() {
    let src = r#"#[ffi(symbol = "lx_ffi_sleep_ms")]
extern fn c_sleep(ms: i64): ();

fn main() {
    let h = spawn_thread {
        c_sleep(200_i64)
        7
    }
    let mut i = 0_i64
    let mut sink = 0_i64
    while i < 30000 {
        let s = "abc" + "def"
        sink += s.len() as i64
        i += 1
    }
    println(h.await)
    println(sink > 0)
}
"#;
    let out = run_project(
        "p15_stw",
        src,
        Some(ADAPTER_BASIC),
        &[("LX_GC_THRESHOLD", "8192"), ("LX_RUN_TIMEOUT", "20")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "7\ntrue\n");
}

#[test]
fn split_build_links_ffi_sources() {
    let dir = tmp_dir("split_ffi");
    let entry = dir.join("main.lx");
    write(
        &entry,
        r#"#[ffi(symbol = "lx_ffi_strlen", borrow = ["s"])]
extern fn c_len(s: &str): i64;

fn main() {
    println(c_len(&"split-ok"))
}
"#,
    );
    write(
        &dir.join("lx.toml"),
        "[package]\nname = \"split_ffi\"\n\n[[bin]]\nname = \"split_ffi\"\npath = \"main.lx\"\n\n[[ffi]]\nsource = \"ffi/adapter.c\"\n",
    );
    write(
        &dir.join("ffi/adapter.c"),
        "#include <stdint.h>\nint64_t lx_ffi_strlen(const char *s, int64_t n) { (void)s; return n; }\n",
    );
    let exe = dir.join("split_out");
    let out = lx()
        .arg("build")
        .arg(&entry)
        .arg("--split")
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    let run = Command::new(&exe).output().unwrap();
    assert!(run.status.success());
    assert_eq!(stdout_of(&run), "8\n");
}

#[test]
fn missing_ffi_source_is_a_clear_error() {
    let dir = tmp_dir("missing_src");
    let entry = dir.join("main.lx");
    write(&entry, "fn main() {}\n");
    write(
        &dir.join("lx.toml"),
        "[package]\nname = \"missing\"\n\n[[ffi]]\nsource = \"ffi/nope.c\"\n",
    );
    let out = lx().arg("run").arg(&entry).output().unwrap();
    let err = stderr_of(&out);
    assert!(!out.status.success());
    assert!(err.contains("ffi/nope.c"), "stderr:\n{err}");
}
