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
        // Vec 形参缺 borrow（阶段 8 起支持 borrow 借用映射，缺契约报 LX0322）
        (
            "vec_param",
            "extern fn f(x: Vec<i32>): i32;\nfn main() {}\n",
            "LX0322",
        ),
        // 返回引用不支持（字符串返回值只支持 `str` / C 侧 `const char*`）
        ("ref_ret", "extern fn f(): &str;\nfn main() {}\n", "LX0321"),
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

/* 阶段 12/P12：纯标量 struct 按值传参，C 侧签名必须与生成代码的
   `extern int32_t lx_ffi_sum_pt(Pt a0)` 一致。SysV 下旧的「双标量」写法
   碰巧靠寄存器拆分对齐才通过，Windows x64 的 struct 传参走指针会错位。 */
typedef struct { int32_t x; int64_t y; } Pt;
int32_t lx_ffi_sum_pt(Pt p) { return (int32_t)((int64_t)p.x + p.y); }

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

// ---------------------------------------------------------------------------
// 阶段 3：C 回调 / 函数指针 / 外部线程注册注销
// ---------------------------------------------------------------------------

const STAGE3_ADAPTER: &str = r#"#include <stdint.h>
#include <string.h>
#include <stdlib.h>
#include <pthread.h>
#include <time.h>

typedef struct { int32_t x; int64_t y; } S3;

int32_t lx_s3_apply(int32_t (*cb)(int32_t), int32_t x) { return cb(x); }
int32_t lx_s3_call_unit(void (*cb)(int32_t), int32_t x) { cb(x); return 7; }

S3 lx_s3_struct_cb(S3 (*cb)(S3), int32_t x, int64_t y) {
    S3 v = { x, y };
    return cb(v);
}

static int32_t lx_s3_boxed = 55;
int32_t lx_s3_read_i32(void *p) { return *(int32_t *)p; }
void *lx_s3_get_ptr(void) { return &lx_s3_boxed; }
int32_t lx_s3_ptr_cb(int32_t (*cb)(void *), void *p) { return cb(p); }

int32_t lx_s3_c_arg(int32_t x) { return x * 3; }

void lx_s3_overwrite(void *p) { memset(p, 'Z', 5); }
int32_t lx_s3_str_cb(int32_t (*cb)(const char *, int64_t, void *)) {
    char buf[6];
    memcpy(buf, "hello", 6);
    int32_t r = cb(buf, 5, buf);
    return r + (buf[0] == 'Z' ? 100 : 0);
}

typedef struct { int32_t (*cb)(int32_t); int32_t x; int32_t out; } S3Work;
static void *s3_worker(void *arg) {
    S3Work *w = (S3Work *)arg;
    w->out = w->cb(w->x);
    return NULL;
}
int32_t lx_s3_thread(int32_t (*cb)(int32_t), int32_t x) {
    pthread_t t;
    S3Work w = { cb, x, 0 };
    if (pthread_create(&t, NULL, s3_worker, &w) != 0) return -1;
    pthread_join(t, NULL);
    return w.out;
}

void lx_s3_sleep(int64_t ms) {
    struct timespec ts;
    ts.tv_sec = (time_t)(ms / 1000);
    ts.tv_nsec = (long)((ms % 1000) * 1000000L);
    while (nanosleep(&ts, &ts) == -1) {}
}

void lx_s3_call_panic(int32_t (*cb)(int32_t)) { (void)cb(1); }
"#;

#[test]
fn stage3_lx_top_level_fn_as_callback_covers_abi_types() {
    let src = r#"struct S3 {
    x: i32,
    y: i64,
}

#[ffi(symbol = "lx_s3_apply")]
extern fn c_apply(cb: fn(i32): i32, x: i32): i32;

#[ffi(symbol = "lx_s3_call_unit")]
extern fn c_call_unit(cb: fn(i32): (), x: i32): i32;

#[ffi(symbol = "lx_s3_struct_cb")]
extern fn c_struct_cb(cb: fn(S3): S3, x: i32, y: i64): S3;

#[ffi(symbol = "lx_s3_read_i32", borrow = ["p"])]
extern fn c_read_i32(p: Ptr<()>): i32;

#[ffi(symbol = "lx_s3_get_ptr")]
extern fn c_get_ptr(): Ptr<()>;

#[ffi(symbol = "lx_s3_ptr_cb", borrow = ["p"])]
extern fn c_ptr_cb(cb: fn(Ptr<()>): i32, p: Ptr<()>): i32;

#[ffi(symbol = "lx_s3_overwrite", borrow = ["p"])]
extern fn c_overwrite(p: Ptr<()>): ();

#[ffi(symbol = "lx_s3_str_cb")]
extern fn c_str_cb(cb: fn(str, Ptr<()>): i32): i32;

fn inc(x: i32): i32 { x + 1 }

fn show(x: i32) {
    println(x)
}

fn bump(v: S3): S3 {
    S3 { x: v.x + 10, y: v.y + 100 }
}

fn read_p(p: Ptr<()>): i32 {
    c_read_i32(p)
}

fn keep_str(s: str, p: Ptr<()>): i32 {
    c_overwrite(p)
    if s == "hello" { 1 } else { 0 }
}

fn main() {
    println(c_apply(inc, 41))
    println(c_call_unit(show, 42))
    let v = c_struct_cb(bump, 5, 7)
    println(v.x)
    println(v.y)
    let pa = c_get_ptr()
    println(c_ptr_cb(read_p, pa))
    println(c_str_cb(keep_str))
}
"#;
    let out = run_project("stage3_cb_types", src, Some(STAGE3_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "42\n42\n7\n15\n107\n55\n101\n");
}

#[test]
fn stage3_extern_fn_can_be_passed_directly_as_callback() {
    let src = r#"#[ffi(symbol = "lx_s3_apply")]
extern fn c_apply(cb: fn(i32): i32, x: i32): i32;

#[ffi(symbol = "lx_s3_c_arg")]
extern fn c_arg(x: i32): i32;

fn main() {
    println(c_apply(c_arg, 14))
}
"#;
    let out = run_project("stage3_extern_cb", src, Some(STAGE3_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "42\n");
}

#[test]
fn stage3_external_thread_callback_registers_and_survives_gc() {
    let src = r#"#[ffi(symbol = "lx_s3_thread")]
extern fn c_thread(cb: fn(i32): i32, x: i32): i32;

fn heavy(x: i32): i32 {
    let mut s = "a"
    let mut i = 0
    while i < 400 {
        s = s + "b"
        i += 1
    }
    s.len() as i32 + x
}

fn main() {
    let h = spawn_thread {
        let mut i = 0
        let mut n = 0_i64
        while i < 30000 {
            let g = `y-${i}`
            n += g.len() as i64
            i += 1
        }
        n > 0
    }
    println(c_thread(heavy, 5))
    println(h.await)
}
"#;
    let out = run_project(
        "stage3_ext_thread",
        src,
        Some(STAGE3_ADAPTER),
        &[("LX_GC_THRESHOLD", "8192"), ("LX_RUN_TIMEOUT", "25")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "406\ntrue\n");
}

#[test]
fn stage3_sync_callback_restores_blocking_state_for_nested_extern() {
    let src = r#"#[ffi(symbol = "lx_s3_apply")]
extern fn c_apply(cb: fn(i32): i32, x: i32): i32;

#[ffi(symbol = "lx_s3_sleep")]
extern fn c_sleep(ms: i64): ();

fn slow(x: i32): i32 {
    c_sleep(80_i64)
    x + 1
}

fn main() {
    let h = spawn_thread {
        let mut i = 0
        let mut n = 0_i64
        while i < 30000 {
            let g = `x-${i}`
            n += g.len() as i64
            i += 1
        }
        n > 0
    }
    println(c_apply(slow, 41))
    println(h.await)
}
"#;
    let out = run_project(
        "stage3_sync_cb",
        src,
        Some(STAGE3_ADAPTER),
        &[("LX_GC_THRESHOLD", "8192"), ("LX_RUN_TIMEOUT", "25")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "42\ntrue\n");
}

#[test]
fn stage3_callback_panic_aborts_instead_of_crossing_c_frames() {
    let src = r#"#[ffi(symbol = "lx_s3_call_panic")]
extern fn c_call_panic(cb: fn(i32): i32): ();

fn boom(x: i32): i32 {
    panic("cb-boom")
}

fn main() {
    c_call_panic(boom)
}
"#;
    let out = run_project("stage3_panic_cb", src, Some(STAGE3_ADAPTER), &[]);
    assert!(!out.status.success(), "回调 panic 应终止进程");
    let err = stderr_of(&out);
    assert!(err.contains("panic: cb-boom"), "stderr:\n{err}");
}

#[test]
fn stage3_callback_negative_diagnostics() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "cb_mismatch",
            "#[ffi(symbol = \"f\")]\nextern fn c(cb: fn(i32): i32): i32;\nfn inc(x: i64): i64 { x + 1 }\nfn main() {\n    println(c(inc))\n}\n",
            "LX0321",
        ),
        (
            "cb_borrow_attr",
            "#[ffi(symbol = \"f\", borrow = [\"cb\"])]\nextern fn c(cb: fn(i32): i32): i32;\nfn main() {}\n",
            "LX0319",
        ),
        (
            "cb_ret_str_ref",
            "#[ffi(symbol = \"f\")]\nextern fn c(cb: fn(i32): &str): i32;\nfn main() {}\n",
            "LX0321",
        ),
        (
            "cb_ret_vec",
            "#[ffi(symbol = \"f\")]\nextern fn c(cb: fn(i32): Vec<i32>): i32;\nfn main() {}\n",
            "LX0321",
        ),
        (
            "cb_param_vec_deep_nested",
            "#[ffi(symbol = \"f\")]\nextern fn c(cb: fn(Vec<Vec<Vec<i32>>>): i32): i32;\nfn main() {}\n",
            "LX0321",
        ),
        (
            "cb_double_nested",
            "#[ffi(symbol = \"f\")]\nextern fn c(cb: fn(fn(fn(i32): i32): i32): i32): i32;\nfn main() {}\n",
            "LX0321",
        ),
        (
            "cb_extern_ret_fn_bad_param",
            "#[ffi(symbol = \"f\")]\nextern fn c(): fn(Vec<i32>): i32;\nfn main() {}\n",
            "LX0321",
        ),
        (
            "cb_extern_ret_fn_mut_bad_param",
            "#[ffi(symbol = \"f\")]\nextern fn c(): fn mut(Vec<i32>): i32;\nfn main() {}\n",
            "LX0321",
        ),
    ];
    for (name, src, code) in cases {
        assert_check_err(name, src, code);
    }
}

#[test]
fn stage3_split_build_links_generated_callback_adapter() {
    let dir = tmp_dir("split_cb");
    let entry = dir.join("main.lx");
    write(
        &entry,
        r#"#[ffi(symbol = "lx_s3_apply")]
extern fn c_apply(cb: fn(i32): i32, x: i32): i32;

fn dbl(x: i32): i32 { x * 2 }

fn main() {
    println(c_apply(dbl, 21))
}
"#,
    );
    write(
        &dir.join("lx.toml"),
        "[package]\nname = \"split_cb\"\n\n[[bin]]\nname = \"split_cb\"\npath = \"main.lx\"\n\n[[ffi]]\nsource = \"ffi/adapter.c\"\n",
    );
    write(&dir.join("ffi/adapter.c"), STAGE3_ADAPTER);
    let exe = dir.join("split_cb_out");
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
    assert!(run.status.success(), "{}", stderr_of(&run));
    assert_eq!(stdout_of(&run), "42\n");
}

// ---------------------------------------------------------------------------
// 阶段 4：extern type / NULL / Ptr-整数转换 / str 返回 / C 返回函数指针 /
// 闭包回调 / 手工线程注册 API
// ---------------------------------------------------------------------------

const STAGE4_ADAPTER: &str = r#"#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <pthread.h>

typedef struct { int32_t x; } S4Box;
void *s4_box_new(int32_t x) { S4Box *b = (S4Box *)malloc(sizeof(S4Box)); b->x = x; return b; }
int32_t s4_box_get(void *p) { return ((S4Box *)p)->x; }
void s4_box_free(void *p) { free(p); }
void *s4_null_ptr(void) { return NULL; }
int32_t s4_is_null(void *p) { return p == NULL; }

const char *s4_hello(void) { return "hello 世界"; }
const char *s4_null_str(void) { return NULL; }

typedef int32_t (*S4IntOp)(int32_t);
static int32_t s4_add7(int32_t x) { return x + 7; }
S4IntOp s4_get_op(void) { return s4_add7; }

typedef int64_t (*S4LenOp)(const char *, int64_t);
static int64_t s4_blen(const char *s, int64_t n) { (void)s; return n; }
S4LenOp s4_get_lenop(void) { return s4_blen; }

static int64_t s4_sink = 0;
static void s4_store(int64_t v) { s4_sink = v; }
typedef void (*S4VoidOp)(int64_t);
S4VoidOp s4_get_writer(void) { return s4_store; }
int64_t s4_read_sink(void) { return s4_sink; }

typedef int32_t (*S4Cb)(int32_t);
int32_t s4_apply(S4Cb cb, int32_t x) { return cb(x); }
int32_t s4_apply2(S4Cb a, S4Cb b, int32_t x) { return a(x) + b(x); }

extern int lx_ffi_thread_register(void);
extern void lx_ffi_thread_unregister(int token);
typedef struct { S4Cb cb; int32_t x; int32_t out; } S4Work;
static void *s4_worker(void *arg) {
    S4Work *w = (S4Work *)arg;
    int tok = lx_ffi_thread_register();
    w->out = w->cb(w->x) + 1;
    lx_ffi_thread_unregister(tok);
    return NULL;
}
int32_t s4_run_thread(S4Cb cb, int32_t x) {
    pthread_t t;
    S4Work w = { cb, x, 0 };
    if (pthread_create(&t, NULL, s4_worker, &w) != 0) return -1;
    pthread_join(t, NULL);
    return w.out;
}
"#;

#[test]
fn stage4_extern_type_null_and_ptr_casts() {
    let src = r#"extern type S4Box;

#[ffi(symbol = "s4_box_new")]
extern fn box_new(x: i32): Ptr<S4Box>;
#[ffi(symbol = "s4_box_get", borrow = ["p"])]
extern fn box_get(p: Ptr<S4Box>): i32;
#[ffi(symbol = "s4_box_free", owned = ["p"])]
extern fn box_free(p: Ptr<S4Box>): ();
#[ffi(symbol = "s4_null_ptr")]
extern fn null_ptr(): Ptr<S4Box>;
#[ffi(symbol = "s4_is_null", borrow = ["p"])]
extern fn is_null(p: Ptr<S4Box>): i32;

fn main() {
    let p = box_new(42)
    println(is_null(p))
    println(p == null)
    println(null != p)
    println(box_get(p))
    let addr = p as usize
    println(addr > 0)
    let q = addr as Ptr<S4Box>
    println(q == null)
    println(box_get(q))
    box_free(q)
    let n = null_ptr()
    println(n == null)
    println(is_null(n))
    let z: Ptr<S4Box> = null
    println(z == null)
    println(is_null(null))
    println(n as usize)
    println((0 as usize) as Ptr<S4Box> == null)
}
"#;
    let out = run_project("stage4_types", src, Some(STAGE4_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(
        stdout_of(&out),
        "0\nfalse\ntrue\n42\ntrue\nfalse\n42\ntrue\n1\ntrue\n1\n0\ntrue\n"
    );
}

#[test]
fn stage4_extern_str_return_copies_and_null_is_empty() {
    let src = r#"#[ffi(symbol = "s4_hello")]
extern fn hello(): str;
#[ffi(symbol = "s4_null_str")]
extern fn null_str(): str;

fn main() {
    let s = hello()
    println(s)
    println(s.len())
    let e = null_str()
    println(e.len())
    println("[" + e + "]")
}
"#;
    let out = run_project("stage4_strret", src, Some(STAGE4_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "hello 世界\n12\n0\n[]\n");
}

#[test]
fn stage4_c_returns_function_pointer_called_as_closure() {
    let src = r#"#[ffi(symbol = "s4_get_op")]
extern fn get_op(): fn(i32): i32;
#[ffi(symbol = "s4_get_lenop")]
extern fn get_lenop(): fn(str): i64;
#[ffi(symbol = "s4_get_writer")]
extern fn get_writer(): fn(i64): ();
#[ffi(symbol = "s4_read_sink")]
extern fn read_sink(): i64;

fn main() {
    let op = get_op()
    println(op(35))
    let lenop = get_lenop()
    println(lenop("hello 世界"))
    let w = get_writer()
    w(99)
    println(read_sink())
}
"#;
    let out = run_project("stage4_cfn", src, Some(STAGE4_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "42\n12\n99\n");
}

#[test]
fn stage4_closure_and_capturing_closure_callbacks() {
    let src = r#"#[ffi(symbol = "s4_apply")]
extern fn apply(cb: fn(i32): i32, x: i32): i32;
#[ffi(symbol = "s4_apply2")]
extern fn apply2(a: fn(i32): i32, b: fn(i32): i32, x: i32): i32;

fn main() {
    println(apply((x: i32) => x + 1, 5))
    let k = 10
    let f = (x: i32) => x + k
    println(apply(f, 5))
    println(apply2((x: i32) => x + 1, (x: i32) => x * 2, 5))
}
"#;
    let out = run_project("stage4_clo_cb", src, Some(STAGE4_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "6\n15\n16\n");
}

#[test]
fn stage4_manual_thread_register_api() {
    let src = r#"#[ffi(symbol = "s4_run_thread")]
extern fn run_thread(cb: fn(i32): i32, x: i32): i32;

fn double_it(x: i32): i32 { x * 2 }

fn main() {
    println(run_thread(double_it, 20))
}
"#;
    let out = run_project("stage4_thread_api", src, Some(STAGE4_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "41\n");
}

#[test]
fn stage4_negative_diagnostics() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "extern_type_direct_value",
            "extern type FILE;\nfn main() { let f: FILE = null }\n",
            "LX0328",
        ),
        (
            "extern_type_missing_semi",
            "extern type FILE\nfn main() {}\n",
            "LX0316",
        ),
        (
            "extern_type_duplicate",
            "extern type FILE;\nstruct FILE { x: i32 }\nfn main() {}\n",
            "LX0231",
        ),
        (
            "null_no_expected_type",
            "fn main() { let p = null }\n",
            "LX0329",
        ),
        (
            "null_compare_non_ptr",
            "fn main() { println(1 == null) }\n",
            "LX0221",
        ),
        (
            "null_cast_non_ptr",
            "fn main() { println(null as i32) }\n",
            "LX0235",
        ),
        (
            "fn_ret_param_vec",
            "#[ffi(symbol = \"f\")]\nextern fn c(): fn(Vec<i32>): i32;\nfn main() {}\n",
            "LX0321",
        ),
    ];
    for (name, src, code) in cases {
        assert_check_err(name, src, code);
    }
}

// ---------------------------------------------------------------------------
// 阶段 5：变参 C 函数 / `fn mut` 回调 / 泛型顶层函数回调 / `extern type` 泛型参数
// ---------------------------------------------------------------------------

const STAGE5_ADAPTER: &str = r#"#include <stdint.h>
#include <stdarg.h>
#include <stdlib.h>

typedef struct { int32_t x; } S5Box;
void *s5_box_new(int32_t x) { S5Box *b = (S5Box *)malloc(sizeof(S5Box)); b->x = x; return b; }
int32_t s5_box_get(void *p) { return ((S5Box *)p)->x; }
void *s5_pair_of(void *p) { return p; }
void s5_box_free(void *p) { free(p); }

int32_t s5_sum(int32_t n, ...) {
    va_list ap;
    va_start(ap, n);
    int32_t s = 0;
    for (int32_t i = 0; i < n; i++) s += va_arg(ap, int);
    va_end(ap);
    return s;
}

double s5_dsum(int32_t n, ...) {
    va_list ap;
    va_start(ap, n);
    double s = 0;
    for (int32_t i = 0; i < n; i++) s += va_arg(ap, double);
    va_end(ap);
    return s;
}

typedef int32_t (*S5Cb)(int32_t);
int32_t s5_apply(S5Cb cb, int32_t x) { return cb(x); }

typedef int64_t (*S5Cb64)(int64_t);
int64_t s5_apply64(S5Cb64 cb, int64_t x) { return cb(x); }

typedef int32_t (*S5Cb2)(int32_t, int64_t);
int32_t s5_apply2(S5Cb2 cb, int32_t a, int64_t b) { return cb(a, b); }
"#;

#[test]
fn stage5_variadic_extern_fn_run() {
    let src = r#"#[ffi(symbol = "s5_sum")]
extern fn sum(n: i32, ...): i32;
#[ffi(symbol = "s5_dsum")]
extern fn dsum(n: i32, ...): f64;

fn main() {
    println(sum(0))
    println(sum(3, 10, 20, -5))
    println(sum(3, 10, 20, 30,))
    println(dsum(2, 1.5, 2.25) == 3.75)
}
"#;
    let out = run_project("stage5_varargs", src, Some(STAGE5_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "0\n25\n60\ntrue\n");
}

#[test]
fn stage5_generic_fn_and_fn_mut_callbacks_run() {
    let src = r#"#[ffi(symbol = "s5_apply")]
extern fn apply(cb: fn mut(i32): i32, x: i32): i32;
#[ffi(symbol = "s5_apply64")]
extern fn apply64(cb: fn(i64): i64, x: i64): i64;
#[ffi(symbol = "s5_apply2")]
extern fn apply2(cb: fn(i32, i64): i32, a: i32, b: i64): i32;

fn id<T>(x: T): T { x }
fn pick<A, B>(a: A, b: B): A { a }
fn inc(x: i32): i32 { x + 1 }

fn main() {
    println(apply(inc, 4))
    println(apply((x: i32) => x * 2, 5))
    println(apply(id, 9))
    println(apply64(id, 42 as i64))
    println(apply2(pick, 7, 99 as i64))
}
"#;
    let out = run_project("stage5_generic_cb", src, Some(STAGE5_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "5\n10\n9\n42\n7\n");
}

#[test]
fn stage5_extern_type_generic_markers_run() {
    let src = r#"extern type S5Box;
extern type Handle<T>;
extern type Pair<A, B>;

#[ffi(symbol = "s5_box_new")]
extern fn box_new(x: i32): Ptr<Handle<S5Box>>;
#[ffi(symbol = "s5_box_get", borrow = ["p"])]
extern fn box_get(p: Ptr<Handle<S5Box>>): i32;
#[ffi(symbol = "s5_pair_of", borrow = ["p"])]
extern fn pair_of(p: Ptr<Handle<S5Box>>): Ptr<Pair<S5Box, Handle<S5Box>>>;
#[ffi(symbol = "s5_box_free", owned = ["p"])]
extern fn box_free(p: Ptr<Handle<S5Box>>): ();

fn main() {
    let p = box_new(77)
    println(box_get(p))
    let q = pair_of(p)
    println(q != null)
    println(q == null)
    println(box_get(p))
    box_free(p)
}
"#;
    let out = run_project("stage5_extern_generics", src, Some(STAGE5_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "77\ntrue\nfalse\n77\n");
}

#[test]
fn stage5_negative_diagnostics() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "varargs_only_ellipsis",
            "#[ffi(symbol = \"f\")]\nextern fn f(...): i32;\nfn main() {}\n",
            "LX0330",
        ),
        (
            "varargs_not_last",
            "#[ffi(symbol = \"f\")]\nextern fn f(a: i32, ..., b: i32): i32;\nfn main() {}\n",
            "LX0330",
        ),
        (
            "varargs_non_extern",
            "fn f(a: i32, ...): i32 { a }\nfn main() {}\n",
            "LX0330",
        ),
        (
            "varargs_too_few",
            "#[ffi(symbol = \"f\")]\nextern fn f(a: i32, ...): i32;\nfn main() { let _x = f(); }\n",
            "LX0210",
        ),
        (
            "varargs_extra_vec",
            "#[ffi(symbol = \"f\")]\nextern fn f(a: i32, ...): i32;\nfn main() { let v = [1, 2]\n let _x = f(1, v); }\n",
            "LX0331",
        ),
        (
            "varargs_extra_struct_with_str",
            "#[ffi(symbol = \"f\")]\nextern fn f(a: i32, ...): i32;\nstruct S { x: str }\nfn main() { let s = S { x: \"a\" }; let _y = f(1, s); }\n",
            "LX0331",
        ),
        (
            "extern_type_generic_too_few",
            "extern type H<T>;\nextern fn f(p: Ptr<H>): ();\nfn main() {}\n",
            "LX0238",
        ),
        (
            "extern_type_generic_too_many",
            "extern type H<T>;\nextern fn f(p: Ptr<H<i32, i32>>): ();\nfn main() {}\n",
            "LX0238",
        ),
        (
            "extern_type_generic_direct_value",
            "extern type H<T>;\nfn main() { let _x: H<i32> = null }\n",
            "LX0328",
        ),
        (
            "generic_cb_uninferable",
            "#[ffi(symbol = \"f\")]\nextern fn c(cb: fn(i32): i32): i32;\nfn g<T>(x: i32): i32 { x }\nfn main() { let _x = c(g); }\n",
            "LX0323",
        ),
        (
            "generic_cb_ret_mismatch",
            "#[ffi(symbol = \"f\")]\nextern fn c(cb: fn(i32): i32): i32;\nfn g<T>(x: T): i64 { 0 }\nfn main() { let _x = c(g); }\n",
            "LX0321",
        ),
        (
            "generic_cb_bound_not_satisfied",
            "trait Marker {}\n#[ffi(symbol = \"f\")]\nextern fn c(cb: fn(i32): i32): i32;\nfn need_marker<T: Marker>(x: T): T { x }\nfn main() { let _x = c(need_marker); }\n",
            "LX0249",
        ),
    ];
    for (name, src, code) in cases {
        assert_check_err(name, src, code);
    }
}

// ---------------------------------------------------------------------------
// 阶段 6：闭包回调保活池（`ffi_cb_keep` / `ffi_cb_release` / `FfiCallback`）
// ---------------------------------------------------------------------------

const STAGE6_ADAPTER: &str = r#"#include <stdint.h>
#include <pthread.h>

typedef int32_t (*S6Cb)(int32_t);
static S6Cb s6_cb = NULL;
void s6_register(S6Cb cb) { s6_cb = cb; }
int32_t s6_invoke(int32_t x) { return s6_cb ? s6_cb(x) : -1; }
void s6_clear(void) { s6_cb = NULL; }

typedef int64_t (*S6StrCb)(const char *, int64_t);
static S6StrCb s6_str_cb = NULL;
void s6_register_str(S6StrCb cb) { s6_str_cb = cb; }
int64_t s6_invoke_str(const char *s, int64_t n) { return s6_str_cb ? s6_str_cb(s, n) : -1; }
void s6_clear_str(void) { s6_str_cb = NULL; }

static pthread_t s6_thread;
static pthread_mutex_t s6_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t s6_cv = PTHREAD_COND_INITIALIZER;
static S6Cb s6_thread_cb = NULL;
static int s6_ready = 0;
static int s6_go = 0;
static int32_t s6_result = -1;

static void *s6_worker(void *arg) {
    (void)arg;
    pthread_mutex_lock(&s6_mtx);
    s6_ready = 1;
    pthread_cond_broadcast(&s6_cv);
    while (!s6_go) pthread_cond_wait(&s6_cv, &s6_mtx);
    int32_t r = s6_thread_cb ? s6_thread_cb(7) : -1;
    s6_result = r;
    pthread_mutex_unlock(&s6_mtx);
    return NULL;
}

void s6_thread_start(S6Cb cb) {
    s6_thread_cb = cb;
    s6_ready = 0;
    s6_go = 0;
    s6_result = -1;
    pthread_create(&s6_thread, NULL, s6_worker, NULL);
    pthread_mutex_lock(&s6_mtx);
    while (!s6_ready) pthread_cond_wait(&s6_cv, &s6_mtx);
    pthread_mutex_unlock(&s6_mtx);
}

int32_t s6_thread_fire(void) {
    pthread_mutex_lock(&s6_mtx);
    s6_go = 1;
    pthread_cond_broadcast(&s6_cv);
    pthread_mutex_unlock(&s6_mtx);
    pthread_join(s6_thread, NULL);
    return s6_result;
}
"#;

#[test]
fn stage6_kept_capturing_callback_survives_return_and_gc() {
    let src = r#"#[ffi(symbol = "s6_register")]
extern fn register(cb: fn(i32): i32): ();
#[ffi(symbol = "s6_invoke")]
extern fn invoke(x: i32): i32;
#[ffi(symbol = "s6_clear")]
extern fn clear(): ();

fn make_adder(base: i32): FfiCallback<fn(i32): i32> {
    ffi_cb_keep((x: i32) => x + base)
}

fn main() {
    let a = make_adder(7)
    let b = make_adder(70)
    register(a)
    println(invoke(5))
    register(b)
    println(invoke(5))
    register(a)
    println(invoke(5))
    let mut i = 0
    let mut n = 0_i64
    while i < 5000 {
        let g = `p-${i}`
        n += g.len() as i64
        i += 1
    }
    register(a)
    println(invoke(6))
    register(b)
    println(invoke(6))
    println(n > 0)
    clear()
    ffi_cb_release(a)
    ffi_cb_release(b)
}
"#;
    let out = run_project(
        "stage6_keep_gc",
        src,
        Some(STAGE6_ADAPTER),
        &[("LX_GC_THRESHOLD", "8192"), ("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "12\n75\n12\n13\n76\ntrue\n");
}

#[test]
fn stage6_kept_callback_survives_cross_thread_and_gc() {
    let src = r#"#[ffi(symbol = "s6_thread_start")]
extern fn thread_start(cb: fn(i32): i32): ();
#[ffi(symbol = "s6_thread_fire")]
extern fn thread_fire(): i32;

fn make_adder(base: i32): FfiCallback<fn(i32): i32> {
    ffi_cb_keep((x: i32) => x + base)
}

fn main() {
    let cb = make_adder(35)
    thread_start(cb)
    let mut i = 0
    let mut n = 0_i64
    while i < 4000 {
        let g = `t-${i}`
        n += g.len() as i64
        i += 1
    }
    println(thread_fire())
    println(n > 0)
    ffi_cb_release(cb)
}
"#;
    let out = run_project(
        "stage6_keep_thread",
        src,
        Some(STAGE6_ADAPTER),
        &[("LX_GC_THRESHOLD", "8192"), ("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "42\ntrue\n");
}

#[test]
fn stage6_kept_callback_str_signature_slot_reuse_and_top_level_fn() {
    let src = r#"#[ffi(symbol = "s6_register")]
extern fn register(cb: fn(i32): i32): ();
#[ffi(symbol = "s6_invoke")]
extern fn invoke(x: i32): i32;
#[ffi(symbol = "s6_clear")]
extern fn clear(): ();
#[ffi(symbol = "s6_register_str")]
extern fn register_str(cb: fn(str): i64): ();
#[ffi(symbol = "s6_invoke_str", borrow = ["s"])]
extern fn invoke_str(s: str): i64;
#[ffi(symbol = "s6_clear_str")]
extern fn clear_str(): ();

fn inc(x: i32): i32 { x + 1 }

fn main() {
    let pre = "pre-"
    let cb = ffi_cb_keep((s: str) => (pre.len() + s.len()) as i64)
    register_str(cb)
    println(invoke_str("hello"))
    clear_str()
    ffi_cb_release(cb)

    let mut i = 0
    let mut sum = 0
    while i < 80 {
        let cb2 = ffi_cb_keep((x: i32) => x + i)
        register(cb2)
        sum += invoke(1)
        clear()
        ffi_cb_release(cb2)
        i += 1
    }
    println(sum)

    let cb3 = ffi_cb_keep(inc)
    register(cb3)
    println(invoke(41))
    clear()
    ffi_cb_release(cb3)
}
"#;
    let out = run_project("stage6_keep_reuse", src, Some(STAGE6_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "9\n3240\n42\n");
}

#[test]
fn stage6_kept_callback_panic_aborts_instead_of_crossing_c_frames() {
    let src = r#"#[ffi(symbol = "s6_register")]
extern fn register(cb: fn(i32): i32): ();
#[ffi(symbol = "s6_invoke")]
extern fn invoke(x: i32): i32;
#[ffi(symbol = "s6_clear")]
extern fn clear(): ();

fn boom(x: i32): i32 {
    panic("keep-boom")
}

fn main() {
    let cb = ffi_cb_keep(boom)
    register(cb)
    println(invoke(1))
    clear()
    ffi_cb_release(cb)
}
"#;
    let out = run_project("stage6_keep_panic", src, Some(STAGE6_ADAPTER), &[]);
    assert!(!out.status.success(), "保活回调 panic 应终止进程");
    let err = stderr_of(&out);
    assert!(err.contains("panic: keep-boom"), "stderr:\n{err}");
}

#[test]
fn stage6_negative_diagnostics() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "keep_non_fn",
            "fn main() { let _x = ffi_cb_keep(1) }\n",
            "LX0332",
        ),
        (
            "keep_arity",
            "fn main() { let _x = ffi_cb_keep() }\n",
            "LX0210",
        ),
        (
            "keep_generic",
            "fn g<T>(x: T): T { x }\nfn main() { let _x = ffi_cb_keep(g) }\n",
            "LX0323",
        ),
        (
            "release_non_handle",
            "fn main() { let x = 1\n ffi_cb_release(x) }\n",
            "LX0332",
        ),
        (
            "release_arity",
            "fn main() { ffi_cb_release() }\n",
            "LX0210",
        ),
        (
            "release_twice_moves",
            "fn main() {\n let cb = ffi_cb_keep((x: i32) => x)\n ffi_cb_release(cb)\n ffi_cb_release(cb)\n}\n",
            "LX0201",
        ),
        (
            "keep_handle_signature_mismatch",
            "#[ffi(symbol = \"f\")]\nextern fn c(cb: fn(i64): i64): ();\nfn main() {\n let cb = ffi_cb_keep((x: i32) => x)\n c(cb)\n ffi_cb_release(cb)\n}\n",
            "LX0321",
        ),
        (
            "ffi_callback_bad_type_arg",
            "fn main() { let _x: FfiCallback<i32> = 1 }\n",
            "LX0332",
        ),
        (
            "ffi_callback_wrong_arity",
            "fn main() { let _x: FfiCallback<fn(i32): i32, fn(i32): i32> = 1 }\n",
            "LX0238",
        ),
        (
            "keep_handle_not_normal_fn_value",
            "fn call(f: fn(i32): i32): i32 { f(1) }\nfn main() {\n let cb = ffi_cb_keep((x: i32) => x)\n let _y = call(cb)\n ffi_cb_release(cb)\n}\n",
            "LX0211",
        ),
    ];
    for (name, src, code) in cases {
        assert_check_err(name, src, code);
    }
}

// ---------------------------------------------------------------------------
// 阶段 7：保活回调的 C `void *userdata` 透传（`ffi_cb_userdata`）
// ---------------------------------------------------------------------------

const STAGE7_ADAPTER: &str = r#"#include <stdint.h>
#include <pthread.h>

typedef int32_t (*S7Cb)(int32_t x, void *userdata);
static S7Cb s7_cb = NULL;
static void *s7_ud = NULL;
void s7_register(S7Cb cb, void *userdata) { s7_cb = cb; s7_ud = userdata; }
int32_t s7_invoke(int32_t x) { return s7_cb ? s7_cb(x, s7_ud) : -1; }
void *s7_current(void) { return s7_ud; }
void s7_clear(void) { s7_cb = NULL; s7_ud = NULL; }

typedef int32_t (*S7LeadCb)(void *userdata, int32_t x);
static S7LeadCb s7_lead_cb = NULL;
static void *s7_lead_ud = NULL;
void s7_register_lead(S7LeadCb cb, void *userdata) { s7_lead_cb = cb; s7_lead_ud = userdata; }
int32_t s7_invoke_lead(int32_t x) { return s7_lead_cb ? s7_lead_cb(s7_lead_ud, x) : -1; }
void s7_clear_lead(void) { s7_lead_cb = NULL; s7_lead_ud = NULL; }

static pthread_t s7_thread;
static pthread_mutex_t s7_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t s7_cv = PTHREAD_COND_INITIALIZER;
static S7Cb s7_tcb = NULL;
static void *s7_tud = NULL;
static int s7_ready = 0;
static int s7_go = 0;
static int32_t s7_result = -1;

static void *s7_worker(void *arg) {
    (void)arg;
    pthread_mutex_lock(&s7_mtx);
    s7_ready = 1;
    pthread_cond_broadcast(&s7_cv);
    while (!s7_go) pthread_cond_wait(&s7_cv, &s7_mtx);
    int32_t r = s7_tcb ? s7_tcb(7, s7_tud) : -1;
    s7_result = r;
    pthread_mutex_unlock(&s7_mtx);
    return NULL;
}

void s7_thread_start(S7Cb cb, void *userdata) {
    s7_tcb = cb;
    s7_tud = userdata;
    s7_ready = 0;
    s7_go = 0;
    s7_result = -1;
    pthread_create(&s7_thread, NULL, s7_worker, NULL);
    pthread_mutex_lock(&s7_mtx);
    while (!s7_ready) pthread_cond_wait(&s7_cv, &s7_mtx);
    pthread_mutex_unlock(&s7_mtx);
}

int32_t s7_thread_fire(void) {
    pthread_mutex_lock(&s7_mtx);
    s7_go = 1;
    pthread_cond_broadcast(&s7_cv);
    pthread_mutex_unlock(&s7_mtx);
    pthread_join(s7_thread, NULL);
    return s7_result;
}
"#;

#[test]
fn stage7_userdata_token_roundtrips_through_c_callback() {
    let src = r#"#[ffi(symbol = "s7_register", borrow = ["data"])]
extern fn register(cb: fn(i32, Ptr<()>): i32, data: Ptr<()>): ();
#[ffi(symbol = "s7_invoke")]
extern fn invoke(x: i32): i32;
#[ffi(symbol = "s7_current")]
extern fn current(): Ptr<()>;
#[ffi(symbol = "s7_clear")]
extern fn clear(): ();

fn main() {
    let base = 100
    let cb = ffi_cb_keep((x: i32, data: Ptr<()>) => if data != null { x + base } else { -1 })
    let ud: Ptr<()> = ffi_cb_userdata(cb)
    println(ud != null)
    println(ud == ffi_cb_userdata(cb))
    register(cb, ud)
    println(invoke(5))
    println(current() == ud)
    println(current() == ffi_cb_userdata(cb))

    let cb2 = ffi_cb_keep((x: i32, data: Ptr<()>) => if data != null { x * 2 } else { -99 })
    println(ffi_cb_userdata(cb2) != null)
    println(ud != ffi_cb_userdata(cb2))
    clear()
    ffi_cb_release(cb)
    ffi_cb_release(cb2)
}
"#;
    let out = run_project("stage7_userdata_basic", src, Some(STAGE7_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "true\ntrue\n105\ntrue\ntrue\ntrue\ntrue\n");
}

#[test]
fn stage7_userdata_leading_parameter_and_cross_thread_gc() {
    let src = r#"#[ffi(symbol = "s7_register_lead", borrow = ["data"])]
extern fn register_lead(cb: fn(Ptr<()>, i32): i32, data: Ptr<()>): ();
#[ffi(symbol = "s7_invoke_lead")]
extern fn invoke_lead(x: i32): i32;
#[ffi(symbol = "s7_clear_lead")]
extern fn clear_lead(): ();

#[ffi(symbol = "s7_thread_start", borrow = ["data"])]
extern fn thread_start(cb: fn(i32, Ptr<()>): i32, data: Ptr<()>): ();
#[ffi(symbol = "s7_thread_fire")]
extern fn thread_fire(): i32;

fn main() {
    let lead = ffi_cb_keep((data: Ptr<()>, x: i32) => if data != null { x + 2 } else { -1 })
    register_lead(lead, ffi_cb_userdata(lead))
    println(invoke_lead(40))
    clear_lead()
    ffi_cb_release(lead)

    let base = 35
    let cb = ffi_cb_keep((x: i32, data: Ptr<()>) => if data != null { x + base } else { -1 })
    thread_start(cb, ffi_cb_userdata(cb))
    let mut i = 0
    let mut n = 0_i64
    while i < 4000 {
        let g = `u-${i}`
        n += g.len() as i64
        i += 1
    }
    println(thread_fire())
    println(n > 0)
    ffi_cb_release(cb)
}
"#;
    let out = run_project(
        "stage7_userdata_lead_thread",
        src,
        Some(STAGE7_ADAPTER),
        &[("LX_GC_THRESHOLD", "8192"), ("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "42\n42\ntrue\n");
}

#[test]
fn stage7_negative_diagnostics() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "userdata_non_handle",
            "fn main() { let x = 1\n let _u = ffi_cb_userdata(x) }\n",
            "LX0332",
        ),
        (
            "userdata_arity",
            "fn main() { let _u = ffi_cb_userdata() }\n",
            "LX0210",
        ),
        (
            "userdata_after_release_moves",
            "fn main() {\n let cb = ffi_cb_keep((x: i32) => x)\n ffi_cb_release(cb)\n let _u = ffi_cb_userdata(cb)\n}\n",
            "LX0201",
        ),
        (
            "kept_callback_signature_must_keep_userdata_param",
            "#[ffi(symbol = \"f\", borrow = [\"data\"])]\nextern fn c(cb: fn(i32, Ptr<()>): i32, data: Ptr<()>): ();\nfn main() {\n let cb = ffi_cb_keep((x: i32) => x)\n c(cb, null)\n ffi_cb_release(cb)\n}\n",
            "LX0321",
        ),
    ];
    for (name, src, code) in cases {
        assert_check_err(name, src, code);
    }
}

// ---------------------------------------------------------------------------
// 阶段 8：`Vec<T>` 借用映射（`borrow` 标注展开为 `T *data, int64_t len`）
// ---------------------------------------------------------------------------

const STAGE8_ADAPTER: &str = r#"#include <stdint.h>
#include <stddef.h>

int64_t s8_sum_i32(int32_t *a, int64_t n) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i++) s += a[i];
    return s;
}

void s8_scale_i32(int32_t *a, int64_t n, int32_t k) {
    for (int64_t i = 0; i < n; i++) a[i] *= k;
}

double s8_sum_f64(double *a, int64_t n) {
    double s = 0.0;
    for (int64_t i = 0; i < n; i++) s += a[i];
    return s;
}

int64_t s8_count_ptrs(void **a, int64_t n) {
    int64_t c = 0;
    for (int64_t i = 0; i < n; i++) if (a[i]) c++;
    return c;
}

typedef struct Point { int32_t x; int32_t y; } Point;

int64_t s8_sum_points(Point *a, int64_t n) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i++) s += a[i].x + a[i].y;
    return s;
}

int64_t s8_visit_i32(int32_t *a, int64_t n, int32_t (*cb)(int32_t)) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i++) s += cb(a[i]);
    return s;
}
"#;

#[test]
fn stage8_vec_borrow_call_and_mutate() {
    let src = r#"#[ffi(symbol = "s8_sum_i32", borrow = ["a"])]
extern fn sum_i32(a: Vec<i32>): i64;
#[ffi(symbol = "s8_scale_i32", borrow = ["a"])]
extern fn scale_i32(a: Vec<i32>, k: i32): ();
#[ffi(symbol = "s8_sum_f64", borrow = ["a"])]
extern fn sum_f64(a: Vec<f64>): f64;
#[ffi(symbol = "s8_count_ptrs", borrow = ["a"])]
extern fn count_ptrs(a: Vec<Ptr<()>>): i64;
struct Point { x: i32, y: i32 }
#[ffi(symbol = "s8_sum_points", borrow = ["a"])]
extern fn sum_points(a: Vec<Point>): i64;

fn main() {
    let mut v: Vec<i32> = Vec::new()
    v.push(1)
    v.push(2)
    v.push(3)
    println(sum_i32(v))
    scale_i32(v, 3)
    println(sum_i32(v))
    println(v.len())
    let e: Vec<i32> = Vec::new()
    println(sum_i32(e))

    let mut f: Vec<f64> = Vec::new()
    f.push(1.5)
    f.push(2.25)
    println(sum_f64(f))

    let mut ps: Vec<Ptr<()>> = Vec::new()
    ps.push(null)
    ps.push(null)
    println(count_ptrs(ps))

    let mut pts: Vec<Point> = Vec::new()
    pts.push(Point { x: 1, y: 2 })
    pts.push(Point { x: 10, y: 20 })
    println(sum_points(pts))
}
"#;
    let out = run_project("stage8_vec_basic", src, Some(STAGE8_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "6\n18\n3\n0\n3.75\n0\n33\n");
}

#[test]
fn stage8_vec_borrow_keeps_buffer_alive_across_callback_gc() {
    let src = r#"#[ffi(symbol = "s8_visit_i32", borrow = ["a"])]
extern fn visit_i32(a: Vec<i32>, cb: fn mut(i32): i32): i64;

fn main() {
    let mut v: Vec<i32> = Vec::new()
    let mut i = 0
    while i < 64 {
        v.push(i)
        i += 1
    }
    let mut acc = 0_i64
    let cb = ffi_cb_keep((x: i32) => {
        let mut j = 0
        while j < 20 {
            let g = `gc-${x}-${j}`
            acc += g.len() as i64
            j += 1
        }
        x
    })
    println(visit_i32(v, cb))
    ffi_cb_release(cb)
    println(acc > 0)
    println(v.len())
}
"#;
    let out = run_project(
        "stage8_vec_gc",
        src,
        Some(STAGE8_ADAPTER),
        &[("LX_GC_THRESHOLD", "4096"), ("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "2016\ntrue\n64\n");
}

#[test]
fn stage8_negative_diagnostics() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "vec_without_borrow",
            "#[ffi(symbol = \"f\")]\nextern fn f(a: Vec<i32>): ();\nfn main() {}\n",
            "LX0322",
        ),
        (
            "vec_owned_rejected",
            "#[ffi(symbol = \"f\", owned = [\"a\"])]\nextern fn f(a: Vec<i32>): ();\nfn main() {}\n",
            "LX0319",
        ),
        (
            "vec_elem_deep_nested_rejected",
            "#[ffi(symbol = \"f\", borrow = [\"a\"])]\nextern fn f(a: Vec<Vec<Vec<i32>>>): ();\nfn main() {}\n",
            "LX0321",
        ),
        (
            "vec_elem_non_scalar_struct_rejected",
            "struct Bad { s: str }\n#[ffi(symbol = \"f\", borrow = [\"a\"])]\nextern fn f(a: Vec<Bad>): ();\nfn main() {}\n",
            "LX0321",
        ),
        (
            "vec_callback_param_deep_nested_rejected",
            "#[ffi(symbol = \"f\")]\nextern fn f(cb: fn(Vec<Vec<Vec<i32>>>): i32): ();\nfn main() {}\n",
            "LX0321",
        ),
    ];
    for (name, src, code) in cases {
        assert_check_err(name, src, code);
    }
}

// ---------------------------------------------------------------------------
// 阶段 9：切片借用映射（`&[T]` / `&mut [T]` 标 borrow 展开为 `const T*`/`T* + len`）
// ---------------------------------------------------------------------------

const STAGE9_ADAPTER: &str = r#"#include <stdint.h>
#include <stddef.h>

int64_t s9_sum_i32(int32_t const *a, int64_t n) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i++) s += a[i];
    return s;
}

void s9_fill_i32(int32_t *a, int64_t n, int32_t v) {
    for (int64_t i = 0; i < n; i++) a[i] = v;
}

double s9_sum_f64(double const *a, int64_t n) {
    double s = 0.0;
    for (int64_t i = 0; i < n; i++) s += a[i];
    return s;
}

int64_t s9_count_ptrs(void * const *a, int64_t n) {
    int64_t c = 0;
    for (int64_t i = 0; i < n; i++) if (a[i]) c++;
    return c;
}

typedef struct Point { int32_t x; int32_t y; } Point;

int64_t s9_sum_points(Point const *a, int64_t n) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i++) s += a[i].x + a[i].y;
    return s;
}

int64_t s9_visit_i32(int32_t const *a, int64_t n, int32_t (*cb)(int32_t)) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i++) s += cb(a[i]);
    return s;
}
"#;

#[test]
fn stage9_slice_borrow_call_and_mutate() {
    let src = r#"#[ffi(symbol = "s9_sum_i32", borrow = ["s"])]
extern fn sum_slice(s: &[i32]): i64;
#[ffi(symbol = "s9_fill_i32", borrow = ["s"])]
extern fn fill_slice(s: &mut [i32], v: i32): ();
#[ffi(symbol = "s9_sum_f64", borrow = ["s"])]
extern fn sum_slice_f64(s: &[f64]): f64;
#[ffi(symbol = "s9_count_ptrs", borrow = ["s"])]
extern fn count_ptr_slice(s: &[Ptr<()>]): i64;
struct Point { x: i32, y: i32 }
#[ffi(symbol = "s9_sum_points", borrow = ["s"])]
extern fn sum_points_slice(s: &[Point]): i64;

fn main() {
    let a = [1, 2, 3, 4]
    println(sum_slice(&a[..]))
    println(sum_slice(&a[1..3]))
    println(sum_slice(&a[0..0]))

    let mut b = [0, 0, 0]
    fill_slice(&mut b[..], 7)
    println(b[0] + b[1] + b[2])

    let mut v: Vec<i32> = Vec::new()
    v.push(4)
    v.push(5)
    v.push(6)
    println(sum_slice(&v[1..]))
    fill_slice(&mut v[..], 2)
    println(sum_slice(&v[..]))

    let f = [1.5, 2.25]
    println(sum_slice_f64(&f[..]))

    let mut ps: Vec<Ptr<()>> = Vec::new()
    ps.push(null)
    ps.push(null)
    println(count_ptr_slice(&ps[..]))

    let mut pts: Vec<Point> = Vec::new()
    pts.push(Point { x: 1, y: 2 })
    pts.push(Point { x: 10, y: 20 })
    println(sum_points_slice(&pts[..]))
}
"#;
    let out = run_project("stage9_slice_basic", src, Some(STAGE9_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "10\n5\n0\n21\n11\n6\n3.75\n0\n33\n");
}

#[test]
fn stage9_slice_borrow_keeps_buffer_alive_across_callback_gc() {
    let src = r#"#[ffi(symbol = "s9_visit_i32", borrow = ["s"])]
extern fn visit_slice(s: &[i32], cb: fn mut(i32): i32): i64;

fn main() {
    let mut v: Vec<i32> = Vec::new()
    let mut i = 0
    while i < 64 {
        v.push(i)
        i += 1
    }
    let mut acc = 0_i64
    let cb = ffi_cb_keep((x: i32) => {
        let mut j = 0
        while j < 20 {
            let g = `gc9-${x}-${j}`
            acc += g.len() as i64
            j += 1
        }
        x
    })
    println(visit_slice(&v[..], cb))
    ffi_cb_release(cb)
    println(acc > 0)
    println(v.len())
}
"#;
    let out = run_project(
        "stage9_slice_gc",
        src,
        Some(STAGE9_ADAPTER),
        &[("LX_GC_THRESHOLD", "4096"), ("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "2016\ntrue\n64\n");
}

#[test]
fn stage9_negative_diagnostics() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "slice_without_borrow",
            "#[ffi(symbol = \"f\")]\nextern fn f(s: &[i32]): i64;\nfn main() {}\n",
            "LX0322",
        ),
        (
            "slice_owned_rejected",
            "#[ffi(symbol = \"f\", owned = [\"s\"])]\nextern fn f(s: &[i32]): i64;\nfn main() {}\n",
            "LX0319",
        ),
        (
            "slice_elem_deep_nested_rejected",
            "#[ffi(symbol = \"f\", borrow = [\"s\"])]\nextern fn f(s: &[Vec<Vec<i32>>]): i64;\nfn main() {}\n",
            "LX0321",
        ),
        (
            "slice_return_rejected",
            "#[ffi(symbol = \"f\")]\nextern fn f(): &[i32];\nfn main() {}\n",
            "LX0321",
        ),
        (
            "slice_callback_param_deep_nested_rejected",
            "#[ffi(symbol = \"f\")]\nextern fn f(cb: fn(&[Vec<Vec<Vec<i32>>>]): i64): ();\nfn main() {}\n",
            "LX0321",
        ),
    ];
    for (name, src, code) in cases {
        assert_check_err(name, src, code);
    }
}

// ---------------------------------------------------------------------------
// 阶段 10：C 返回 `Vec<T>`（按值返回视图结构体，进入 lx 立即深拷贝）
// ---------------------------------------------------------------------------

const STAGE10_ADAPTER: &str = r#"#include <stdint.h>
#include <stddef.h>

typedef struct { const void *data; int64_t len; } LxVecView;

static int32_t s10_ints[4] = {1, 2, 3, 4};
static double s10_floats[3] = {0.5, 1.5, 2.5};
static int32_t s10_pool[2] = {11, 22};
static void *s10_ptrs[2];
typedef struct S10Point { int32_t x; int32_t y; } S10Point;
static S10Point s10_points[2] = {{1, 2}, {3, 4}};

LxVecView s10_get_ints(void) { return (LxVecView){ s10_ints, 4 }; }
LxVecView s10_get_floats(void) { return (LxVecView){ s10_floats, 3 }; }
LxVecView s10_get_empty(void) { return (LxVecView){ NULL, 0 }; }
LxVecView s10_get_ptrs(void) {
    s10_ptrs[0] = &s10_pool[0];
    s10_ptrs[1] = &s10_pool[1];
    return (LxVecView){ s10_ptrs, 2 };
}
LxVecView s10_get_points(void) { return (LxVecView){ s10_points, 2 }; }
LxVecView s10_get_bad_null(void) { return (LxVecView){ NULL, 2 }; }
void s10_mutate_ints(void) { s10_ints[0] = 99; }
void s10_mutate_floats(void) { s10_floats[0] = 9.0; }
void s10_mutate_points(void) { s10_points[0].x = 99; }
"#;

#[test]
fn stage10_vec_return_copies_into_owned_vec() {
    let src = r#"#[ffi(symbol = "s10_get_ints")]
extern fn get_ints(): Vec<i32>;
#[ffi(symbol = "s10_get_floats")]
extern fn get_floats(): Vec<f64>;
#[ffi(symbol = "s10_get_empty")]
extern fn get_empty(): Vec<i32>;
#[ffi(symbol = "s10_get_ptrs")]
extern fn get_ptrs(): Vec<Ptr<()>>;
#[ffi(symbol = "s10_get_points")]
extern fn get_points(): Vec<Point>;
#[ffi(symbol = "s10_mutate_ints")]
extern fn mutate_ints(): ();
#[ffi(symbol = "s10_mutate_floats")]
extern fn mutate_floats(): ();
#[ffi(symbol = "s10_mutate_points")]
extern fn mutate_points(): ();
struct Point { x: i32, y: i32 }

fn main() {
    let v = get_ints()
    println(v.len())
    println(v[0] + v[1] + v[2] + v[3])
    mutate_ints()
    println(v[0])

    let mut vv = get_ints()
    vv.push(5)
    println(vv.len())
    println(vv[4])

    let e = get_empty()
    println(e.len())
    let mut e2 = e
    e2.push(8)
    println(e2.len())

    let f = get_floats()
    println(f.len())
    println(f[0] + f[2])
    mutate_floats()
    println(f[0])

    let ps = get_ptrs()
    println(ps.len())
    println(ps[0] != null)
    println(ps[1] != null)

    let pts = get_points()
    println(pts.len())
    println(pts[0].x + pts[1].y)
    mutate_points()
    println(pts[0].x)
}
"#;
    let out = run_project("stage10_vec_return_basic", src, Some(STAGE10_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(
        stdout_of(&out),
        "4\n10\n1\n5\n5\n0\n1\n3\n3\n0.5\n2\ntrue\ntrue\n2\n5\n1\n"
    );
}

#[test]
fn stage10_vec_return_survives_gc_pressure() {
    let src = r#"#[ffi(symbol = "s10_get_ints")]
extern fn get_ints(): Vec<i32>;

fn main() {
    let v = get_ints()
    let mut i = 0
    while i < 200 {
        let s = `gc10-${i}`
        if s.len() == 0 {
            panic("unreachable")
        }
        i += 1
    }
    println(v.len())
    println(v[0] + v[1] + v[2] + v[3])
    println(v[3])
}
"#;
    let out = run_project(
        "stage10_vec_return_gc",
        src,
        Some(STAGE10_ADAPTER),
        &[("LX_GC_THRESHOLD", "4096"), ("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "4\n10\n4\n");
}

#[test]
fn stage10_vec_return_invalid_view_aborts() {
    let src = r#"#[ffi(symbol = "s10_get_bad_null")]
extern fn get_bad(): Vec<i32>;

fn main() {
    let v = get_bad()
    println(v.len())
}
"#;
    let out = run_project("stage10_vec_return_bad", src, Some(STAGE10_ADAPTER), &[]);
    assert!(!out.status.success(), "非法视图应终止进程");
    let err = stderr_of(&out);
    assert!(
        err.contains("panic: invalid C vec return (data/len)"),
        "stderr:\n{err}"
    );
}

#[test]
fn stage10_negative_diagnostics() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "vec_return_deep_nested_rejected",
            "#[ffi(symbol = \"f\")]\nextern fn f(): Vec<Vec<Vec<i32>>>;\nfn main() {}\n",
            "LX0321",
        ),
        (
            "vec_return_non_scalar_struct_rejected",
            "struct Bad { s: str }\n#[ffi(symbol = \"f\")]\nextern fn f(): Vec<Bad>;\nfn main() {}\n",
            "LX0321",
        ),
        (
            "vec_return_callback_rejected",
            "#[ffi(symbol = \"f\")]\nextern fn f(cb: fn(): Vec<i32>): ();\nfn main() {}\n",
            "LX0321",
        ),
    ];
    for (name, src, code) in cases {
        assert_check_err(name, src, code);
    }
}

// ---------------------------------------------------------------------------
// 阶段 11：回调函数指针边界补齐（C 返回 `fn mut` + `ffi_cb_keep` 包装 C 函数指针）
// ---------------------------------------------------------------------------

const STAGE11_ADAPTER: &str = r#"#include <stdint.h>

typedef int32_t (*S11MutOp)(int32_t);
static int32_t s11_add7(int32_t x) { return x + 7; }
S11MutOp s11_get_mut_op(void) { return s11_add7; }

typedef int64_t (*S11LenMutOp)(const char *, int64_t);
static int64_t s11_blen(const char *s, int64_t n) { (void)s; return n; }
S11LenMutOp s11_get_mut_lenop(void) { return s11_blen; }

typedef void (*S11WriteMutOp)(int64_t);
static int64_t s11_sink = 0;
static void s11_store(int64_t v) { s11_sink = v; }
S11WriteMutOp s11_get_mut_writer(void) { return s11_store; }
int64_t s11_read_sink(void) { return s11_sink; }

typedef int32_t (*S11Cb)(int32_t);
static int32_t s11_add10(int32_t x) { return x + 10; }
S11Cb s11_get_fn(void) { return s11_add10; }
int32_t s11_use_cb(S11Cb cb, int32_t x) { return cb(x) * 2; }

static S11Cb s11_saved = 0;
void s11_store_cb(S11Cb cb) { s11_saved = cb; }
int32_t s11_call_saved(int32_t x) { return s11_saved ? s11_saved(x) : -1; }
void s11_clear_cb(void) { s11_saved = 0; }
"#;

#[test]
fn stage11_c_return_fn_mut_calls_as_unique_handle() {
    let src = r#"#[ffi(symbol = "s11_get_mut_op")]
extern fn get_mut_op(): fn mut(i32): i32;
#[ffi(symbol = "s11_get_mut_lenop")]
extern fn get_mut_lenop(): fn mut(str): i64;
#[ffi(symbol = "s11_get_mut_writer")]
extern fn get_mut_writer(): fn mut(i64): ();
#[ffi(symbol = "s11_read_sink")]
extern fn read_sink(): i64;

fn main() {
    let mut op = get_mut_op()
    println(op(35))
    let mut lenop = get_mut_lenop()
    println(lenop("hello 世界"))
    let mut w = get_mut_writer()
    w(99)
    println(read_sink())
    let mut op2 = get_mut_op()
    println(op2(0))
}
"#;
    let out = run_project("stage11_fn_mut_return", src, Some(STAGE11_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "42\n12\n99\n7\n");
}

#[test]
fn stage11_c_returned_fn_pointer_wrapped_by_ffi_cb_keep() {
    let src = r#"#[ffi(symbol = "s11_get_fn")]
extern fn get_fn(): fn(i32): i32;
#[ffi(symbol = "s11_store_cb")]
extern fn store_cb(cb: fn(i32): i32): ();
#[ffi(symbol = "s11_call_saved")]
extern fn call_saved(x: i32): i32;
#[ffi(symbol = "s11_clear_cb")]
extern fn clear_cb(): ();
#[ffi(symbol = "s11_get_mut_op")]
extern fn get_mut_op(): fn mut(i32): i32;
#[ffi(symbol = "s11_use_cb")]
extern fn use_cb(cb: fn mut(i32): i32, x: i32): i32;

fn main() {
    let h = ffi_cb_keep(get_fn())
    store_cb(h)
    let mut i = 0
    while i < 200 {
        let s = `gc11-${i}`
        if s.len() == 0 {
            panic("unreachable")
        }
        i += 1
    }
    println(call_saved(5))
    clear_cb()
    ffi_cb_release(h)

    let mh = ffi_cb_keep(get_mut_op())
    println(use_cb(mh, 4))
    ffi_cb_release(mh)
}
"#;
    let out = run_project(
        "stage11_keep_cfn",
        src,
        Some(STAGE11_ADAPTER),
        &[("LX_GC_THRESHOLD", "4096"), ("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "15\n22\n");
}

// ---------------------------------------------------------------------------
// 阶段 12/16：`blocking fn` 与 `async fn` 作 C 回调
// ---------------------------------------------------------------------------

const STAGE12_ADAPTER: &str = r#"#include <stdint.h>

typedef int32_t (*S12Cb)(int32_t);
int32_t s12_apply(S12Cb cb, int32_t x) { return cb(x); }

static S12Cb s12_saved = 0;
void s12_store(S12Cb cb) { s12_saved = cb; }
int32_t s12_call_saved(int32_t x) { return s12_saved ? s12_saved(x) : -1; }
void s12_clear(void) { s12_saved = 0; }
"#;

#[test]
fn stage12_blocking_fn_as_c_callback_and_kept() {
    let src = r#"#[ffi(symbol = "s12_apply")]
extern fn apply(cb: fn(i32): i32, x: i32): i32;
#[ffi(symbol = "s12_store")]
extern fn store(cb: fn(i32): i32): ();
#[ffi(symbol = "s12_call_saved")]
extern fn call_saved(x: i32): i32;
#[ffi(symbol = "s12_clear")]
extern fn clear(): ();

blocking fn add_five(x: i32): i32 { x + 5 }

fn main() {
    println(apply(add_five, 37))
    let cb = ffi_cb_keep(add_five)
    store(cb)
    let mut i = 0
    while i < 200 {
        let s = `gc12-${i}`
        if s.len() == 0 {
            panic("unreachable")
        }
        i += 1
    }
    println(call_saved(2))
    clear()
    ffi_cb_release(cb)
    println(add_five(10))
}
"#;
    let out = run_project(
        "stage12_blocking_cb",
        src,
        Some(STAGE12_ADAPTER),
        &[("LX_GC_THRESHOLD", "4096"), ("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "42\n7\n15\n");
}

// ---------------------------------------------------------------------------
// 阶段 13：回调与 C 返回函数指针的返回位置支持 `Ptr<T>`
// ---------------------------------------------------------------------------

const STAGE13_ADAPTER: &str = r#"#include <stdint.h>

static int32_t s13_data[3] = {10, 20, 30};

void *s13_elem(int32_t i) { return &s13_data[i]; }
int32_t s13_is_elem(void *p, int32_t i) { return p == &s13_data[i]; }

typedef void *(*S13PtrCb)(void *);
void *s13_apply_ptr(S13PtrCb cb, void *p) { return cb(p); }

typedef void *(*S13PickCb)(int32_t);
static void *s13_pick(int32_t i) { return &s13_data[i]; }
S13PickCb s13_get_pick(void) { return s13_pick; }
S13PickCb s13_get_mut_pick(void) { return s13_pick; }
void *s13_invoke_pick(S13PickCb cb, int32_t i) { return cb(i); }
"#;

#[test]
fn stage13_callback_returning_ptr_direct_and_kept() {
    let src = r#"#[ffi(symbol = "s13_apply_ptr", borrow = ["p"])]
extern fn apply_ptr(cb: fn(Ptr<()>): Ptr<()>, p: Ptr<()>): Ptr<()>;
#[ffi(symbol = "s13_elem")]
extern fn elem(i: i32): Ptr<()>;
#[ffi(symbol = "s13_is_elem", borrow = ["p"])]
extern fn is_elem(p: Ptr<()>, i: i32): i32;

fn pass_through(p: Ptr<()>): Ptr<()> { p }
fn make_null(p: Ptr<()>): Ptr<()> {
    if p != null { null } else { p }
}

fn main() {
    let p = elem(1)
    let q = apply_ptr(pass_through, p)
    println(is_elem(q, 1))
    let n = apply_ptr(make_null, p)
    println(n == null)

    let h = ffi_cb_keep((x: Ptr<()>) => x)
    let q2 = apply_ptr(h, p)
    println(is_elem(q2, 1))
    let n2 = apply_ptr(h, null)
    println(n2 == null)
    ffi_cb_release(h)
}
"#;
    let out = run_project("stage13_cb_ret_ptr", src, Some(STAGE13_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "1\ntrue\n1\ntrue\n");
}

#[test]
fn stage13_c_returned_fn_pointer_returning_ptr_and_kept() {
    let src = r#"#[ffi(symbol = "s13_get_pick")]
extern fn get_pick(): fn(i32): Ptr<()>;
#[ffi(symbol = "s13_get_mut_pick")]
extern fn get_mut_pick(): fn mut(i32): Ptr<()>;
#[ffi(symbol = "s13_invoke_pick")]
extern fn invoke_pick(cb: fn(i32): Ptr<()>, i: i32): Ptr<()>;
#[ffi(symbol = "s13_is_elem", borrow = ["p"])]
extern fn is_elem(p: Ptr<()>, i: i32): i32;

fn main() {
    let op = get_pick()
    let p = op(2)
    println(is_elem(p, 2))

    let mut mop = get_mut_pick()
    let m = mop(0)
    println(is_elem(m, 0))

    let h = ffi_cb_keep(get_pick())
    let q = invoke_pick(h, 1)
    println(is_elem(q, 1))
    ffi_cb_release(h)
}
"#;
    let out = run_project(
        "stage13_cfn_ret_ptr",
        src,
        Some(STAGE13_ADAPTER),
        &[("LX_GC_THRESHOLD", "4096"), ("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "1\n1\n1\n");
}

#[test]
fn stage13_non_ptr_returns_still_rejected() {
    let cases: &[(&str, &str)] = &[
        (
            "cb_ret_str_ref",
            "#[ffi(symbol = \"f\")]\nextern fn c(cb: fn(i32): &str): i32;\nfn main() {}\n",
        ),
        (
            "cb_ret_vec",
            "#[ffi(symbol = \"f\")]\nextern fn c(cb: fn(i32): Vec<i32>): i32;\nfn main() {}\n",
        ),
        (
            "cfn_ret_vec",
            "#[ffi(symbol = \"f\")]\nextern fn c(): fn(i32): Vec<i32>;\nfn main() {}\n",
        ),
        (
            "cfn_ret_str_ref",
            "#[ffi(symbol = \"f\")]\nextern fn c(): fn(i32): &str;\nfn main() {}\n",
        ),
    ];
    for (name, src) in cases {
        assert_check_err(name, src, "LX0321");
    }
}

// ---------------------------------------------------------------------------
// 阶段 14：C 变参额外实参支持 `Ptr<T>` 与 `str`/`&str`
// ---------------------------------------------------------------------------

const STAGE14_ADAPTER: &str = r#"#include <stdint.h>
#include <stdarg.h>
#include <stdio.h>

static int32_t s14_marker = 0;
static char s14_buf[256];

const char *s14_format(int32_t prefix, ...) {
    va_list ap;
    va_start(ap, prefix);
    const char *a = va_arg(ap, const char *);
    const char *b = va_arg(ap, const char *);
    void *p = va_arg(ap, void *);
    int32_t n = va_arg(ap, int32_t);
    va_end(ap);
    snprintf(s14_buf, sizeof s14_buf, "%d|%s|%s|%s|%d",
        (int)prefix,
        a ? a : "(null)",
        b ? b : "(null)",
        p == (void *)&s14_marker ? "hit" : "miss",
        (int)n);
    return s14_buf;
}

int32_t s14_sum(int32_t n, ...) {
    va_list ap;
    va_start(ap, n);
    int32_t total = 0;
    for (int32_t i = 0; i < n; i += 1) total += va_arg(ap, int32_t);
    va_end(ap);
    return total;
}

void *s14_marker_ptr(void) { return &s14_marker; }
"#;

#[test]
fn stage14_variadic_ptr_and_str_extra_args() {
    let src = r#"#[ffi(symbol = "s14_format")]
extern fn format(prefix: i32, ...): str;
#[ffi(symbol = "s14_sum")]
extern fn sum(n: i32, ...): i32;
#[ffi(symbol = "s14_marker_ptr")]
extern fn marker_ptr(): Ptr<()>;

fn main() {
    let full = "xhello!"
    let part = full[1..6]
    let p = marker_ptr()
    println(format(7, part, &part, p, 42))
    let p2 = marker_ptr()
    println(format(0, "", "tail", p2, 0))
    println(sum(3, 10, 20, -5))
}
"#;
    let out = run_project("stage14_varargs_ptr_str", src, Some(STAGE14_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "7|hello|hello|hit|42\n0||tail|hit|0\n25\n");
}

#[test]
fn stage14_variadic_still_rejects_containers_and_nested_callbacks() {
    let cases: &[(&str, &str)] = &[
        (
            "varargs_extra_vec",
            "#[ffi(symbol = \"f\")]\nextern fn f(a: i32, ...): i32;\nfn main() { let v = [1, 2]\n let _x = f(1, v); }\n",
        ),
        (
            "varargs_extra_fn_bad_sig",
            "#[ffi(symbol = \"f\")]\nextern fn f(a: i32, ...): i32;\nfn g(x: &[i32]): i32 { 0 }\nfn main() { let _x = f(1, g); }\n",
        ),
    ];
    for (name, src) in cases {
        assert_check_err(name, src, "LX0331");
    }
}

// ---------------------------------------------------------------------------
// 阶段 15：纯标量 struct 字段放宽包含 `Ptr<T>`
// ---------------------------------------------------------------------------

const STAGE15_ADAPTER: &str = r#"#include <stdint.h>

typedef struct { int64_t tag; void *ptr; } Holder;

static int64_t s15_val = 77;
void *s15_ptr(void) { return &s15_val; }
Holder s15_make(int64_t tag) { Holder h = { tag, &s15_val }; return h; }
int64_t s15_check(Holder h) { return h.ptr == (void *)&s15_val ? h.tag : -1; }
int64_t s15_sum(Holder *items, int64_t len) {
    int64_t s = 0;
    for (int64_t i = 0; i < len; i += 1) {
        s += items[i].ptr == (void *)&s15_val ? items[i].tag : 1000;
    }
    return s;
}
typedef Holder (*H15Cb)(Holder);
Holder s15_apply_cb(H15Cb cb, Holder h) { return cb(h); }
"#;

#[test]
fn stage15_struct_with_ptr_fields_value_vec_and_callback() {
    let src = r#"#[ffi(symbol = "s15_ptr")]
extern fn c_ptr(): Ptr<()>;

struct Holder {
    tag: i64,
    ptr: Ptr<()>,
}

#[ffi(symbol = "s15_make")]
extern fn make(tag: i64): Holder;

#[ffi(symbol = "s15_check")]
extern fn check(h: Holder): i64;

#[ffi(symbol = "s15_sum", borrow = ["items"])]
extern fn sum(items: Vec<Holder>): i64;

#[ffi(symbol = "s15_apply_cb")]
extern fn apply_cb(cb: fn(Holder): Holder, h: Holder): Holder;

fn bump(h: Holder): Holder {
    Holder { tag: h.tag + 1, ptr: h.ptr }
}

fn main() {
    let h = make(7)
    println(check(h))

    let e = bump(make(10))
    println(check(e))

    let mut v: Vec<Holder> = Vec::new()
    v.push(make(1))
    v.push(make(2))
    v.push(make(3))
    println(sum(v))

    let r = apply_cb(bump, make(20))
    println(check(r))

    let n: Ptr<()> = null
    let z = Holder { tag: 99, ptr: n }
    println(check(z))
}
"#;
    let out = run_project("stage15_struct_ptr_fields", src, Some(STAGE15_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "7\n11\n6\n21\n-1\n");
}

// ---------------------------------------------------------------------------
// 阶段 16：`async fn` 作 C 回调与保活回调（同步驱动 Future 至完成）
// ---------------------------------------------------------------------------

const STAGE16_ADAPTER: &str = r#"#include <stdint.h>
typedef int32_t (*S16Cb)(int32_t);
int32_t s16_apply(S16Cb cb, int32_t x) { return cb(x); }
static S16Cb s16_saved = 0;
void s16_store(S16Cb cb) { s16_saved = cb; }
int32_t s16_call_saved(int32_t x) { return s16_saved ? s16_saved(x) : -1; }
void s16_clear(void) { s16_saved = 0; }
"#;

#[test]
fn stage16_async_fn_as_c_callback_and_kept() {
    let src = r#"#[ffi(symbol = "s16_apply")]
extern fn apply(cb: fn(i32): i32, x: i32): i32;
#[ffi(symbol = "s16_store")]
extern fn store(cb: fn(i32): i32): ();
#[ffi(symbol = "s16_call_saved")]
extern fn call_saved(x: i32): i32;
#[ffi(symbol = "s16_clear")]
extern fn clear(): ();

async fn quick(x: i32): i32 { x + 5 }

async fn slow(x: i32): i32 {
    sleep(5).await
    x * 2
}

async fn yield_twice(x: i32): i32 {
    yield_now().await
    yield_now().await
    x + 1
}

fn main() {
    println(apply(quick, 37))
    println(apply(slow, 21))
    println(apply(yield_twice, 41))

    let cb = ffi_cb_keep(quick)
    store(cb)
    println(call_saved(2))
    clear()
    ffi_cb_release(cb)

    let cb2 = ffi_cb_keep(slow)
    store(cb2)
    println(call_saved(5))
    clear()
    ffi_cb_release(cb2)
}
"#;
    let out = run_project(
        "stage16_async_cb",
        src,
        Some(STAGE16_ADAPTER),
        &[("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "42\n42\n42\n7\n10\n");
}

// ---------------------------------------------------------------------------
// 阶段 17：容器元素放宽 `str` 与嵌套 `Vec<Vec<T>>`
// ---------------------------------------------------------------------------

const STAGE17_ADAPTER: &str = r#"#include <stdint.h>
typedef struct { const char *data; int64_t len; } lx_str;
typedef struct { void *data; int64_t len; int64_t cap; } lx_vec_i32;
typedef struct { const void *data; int64_t len; } S17View;

int64_t s17_str_sum(lx_str *items, int64_t n) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i += 1) s += items[i].len;
    return s;
}
int64_t s17_str_slice_sum(const lx_str *items, int64_t n) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i += 1) s += items[i].len;
    return s;
}
S17View s17_strs_make(void) {
    static lx_str arr[3];
    static int inited = 0;
    if (!inited) {
        arr[0].data = "alpha"; arr[0].len = 5;
        arr[1].data = ""; arr[1].len = 0;
        arr[2].data = "xy"; arr[2].len = 2;
        inited = 1;
    }
    return (S17View){ arr, 3 };
}
int64_t s17_nested_sum(lx_vec_i32 *rows, int64_t n) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i += 1) {
        const int32_t *a = (const int32_t *)rows[i].data;
        for (int64_t j = 0; j < rows[i].len; j += 1) s += a[j];
    }
    return s;
}
int64_t s17_nested_slice_sum(const lx_vec_i32 *rows, int64_t n) {
    int64_t s = 0;
    for (int64_t i = 0; i < n; i += 1) {
        const int32_t *a = (const int32_t *)rows[i].data;
        for (int64_t j = 0; j < rows[i].len; j += 1) s += a[j];
    }
    return s;
}
static int32_t s17_n0[2] = { 1, 2 };
static int32_t s17_n1[3] = { 10, 20, 30 };
S17View s17_nested_make(void) {
    static lx_vec_i32 rows[2];
    rows[0] = (lx_vec_i32){ (void *)s17_n0, 2, 2 };
    rows[1] = (lx_vec_i32){ (void *)s17_n1, 3, 3 };
    return (S17View){ rows, 2 };
}
"#;

#[test]
fn stage17_vec_str_and_nested_vec_elements() {
    let src = r#"#[ffi(symbol = "s17_str_sum", borrow = ["items"])]
extern fn str_sum(items: Vec<str>): i64;
#[ffi(symbol = "s17_str_slice_sum", borrow = ["items"])]
extern fn str_slice_sum(items: &[str]): i64;
#[ffi(symbol = "s17_strs_make")]
extern fn strs_make(): Vec<str>;
#[ffi(symbol = "s17_nested_sum", borrow = ["rows"])]
extern fn nested_sum(rows: Vec<Vec<i32>>): i64;
#[ffi(symbol = "s17_nested_slice_sum", borrow = ["rows"])]
extern fn nested_slice_sum(rows: &[Vec<i32>]): i64;
#[ffi(symbol = "s17_nested_make")]
extern fn nested_make(): Vec<Vec<i32>>;

fn main() {
    let mut names: Vec<str> = Vec::new()
    names.push("abc")
    names.push("hello")
    println(str_sum(names))
    println(str_slice_sum(&names[..]))

    let got = strs_make()
    println(got.len())
    println(got[0])
    println(got[1].len())
    println(got[2])

    let mut r1: Vec<i32> = Vec::new()
    r1.push(1)
    r1.push(2)
    let mut r2: Vec<i32> = Vec::new()
    r2.push(3)
    let mut rows: Vec<Vec<i32>> = Vec::new()
    rows.push(r1)
    rows.push(r2)
    println(nested_sum(rows))
    println(nested_slice_sum(&rows[..]))

    let grid = nested_make()
    println(grid.len())
    println(grid[0][1] + grid[1][2])
}
"#;
    let out = run_project(
        "stage17_vec_elements",
        src,
        Some(STAGE17_ADAPTER),
        &[("LX_GC_THRESHOLD", "4096"), ("LX_RUN_TIMEOUT", "30")],
    );
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "8\n8\n3\nalpha\n0\nxy\n6\n6\n2\n32\n");
}

// ---------------------------------------------------------------------------
// 阶段 18：C 变参额外实参支持纯标量 struct
// ---------------------------------------------------------------------------

const STAGE18_ADAPTER: &str = r#"#include <stdint.h>
#include <stdarg.h>

typedef struct { int32_t a; int64_t b; } S18Pair;
int64_t s18_sum_pairs(int64_t n, ...) {
    va_list ap;
    va_start(ap, n);
    int64_t total = 0;
    for (int64_t i = 0; i < n; i++) {
        S18Pair p = va_arg(ap, S18Pair);
        total += (int64_t)p.a * 100 + p.b;
    }
    va_end(ap);
    return total;
}
int32_t s18_first_plus(int32_t bias, ...) {
    va_list ap;
    va_start(ap, bias);
    S18Pair p = va_arg(ap, S18Pair);
    va_end(ap);
    return p.a + bias;
}
"#;

#[test]
fn stage18_variadic_scalar_struct_args() {
    let src = r#"struct Pair { a: i32, b: i64 }
#[ffi(symbol = "s18_sum_pairs")]
extern fn sum_pairs(n: i64, ...): i64;
#[ffi(symbol = "s18_first_plus")]
extern fn first_plus(bias: i32, ...): i32;

fn main() {
    let p1 = Pair { a: 1, b: 2 }
    let p2 = Pair { a: 3, b: 4 }
    println(sum_pairs(2, p1, p2))
    println(sum_pairs(0))
    println(first_plus(10, Pair { a: 7, b: 9 }))
}
"#;
    let out = run_project("stage18_va_struct", src, Some(STAGE18_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "406\n0\n17\n");
}

// ---------------------------------------------------------------------------
// 阶段 19：C 变参额外实参支持函数指针
// ---------------------------------------------------------------------------

const STAGE19_ADAPTER: &str = r#"#include <stdint.h>
#include <stdarg.h>

typedef int32_t (*S19Cb)(int32_t);
int32_t s19_apply_var(int32_t n, ...) {
    va_list ap;
    va_start(ap, n);
    S19Cb cb = va_arg(ap, S19Cb);
    int32_t x = va_arg(ap, int32_t);
    va_end(ap);
    return cb ? cb(x) : -1;
}
int32_t s19_apply_two(int32_t n, ...) {
    va_list ap;
    va_start(ap, n);
    S19Cb cb = va_arg(ap, S19Cb);
    int32_t a = va_arg(ap, int32_t);
    S19Cb cb2 = va_arg(ap, S19Cb);
    int32_t b = va_arg(ap, int32_t);
    va_end(ap);
    return (cb ? cb(a) : 0) + (cb2 ? cb2(b) : 0);
}
int32_t s19_extern_add(int32_t x) { return x + 100; }
"#;

#[test]
fn stage19_variadic_callback_extra_args() {
    let src = r#"#[ffi(symbol = "s19_apply_var")]
extern fn apply_var(n: i32, ...): i32;
#[ffi(symbol = "s19_apply_two")]
extern fn apply_two(n: i32, ...): i32;
#[ffi(symbol = "s19_extern_add")]
extern fn ext_add(x: i32): i32;

fn double_it(x: i32): i32 { x * 2 }

fn main() {
    println(apply_var(1, double_it, 21))
    println(apply_var(1, ext_add, 5))
    let base = 7
    println(apply_var(1, (x: i32) => x + base, 3))
    println(apply_two(2, double_it, 5, ext_add, 6))
}
"#;
    let out = run_project("stage19_va_cb", src, Some(STAGE19_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "42\n105\n10\n116\n");
}

// ---------------------------------------------------------------------------
// 阶段 20：回调形参支持嵌套回调
// ---------------------------------------------------------------------------

const STAGE20_ADAPTER: &str = r#"#include <stdint.h>
#include <stddef.h>

typedef int32_t (*S20Inner)(int32_t);
int32_t s20_c_all(int32_t x) { return x + 100; }
typedef int32_t (*S20Outer)(S20Inner, int32_t);
int32_t s20_run(S20Outer cb, int32_t x) { return cb(s20_c_all, x); }

static S20Outer s20_saved = NULL;
void s20_store(S20Outer cb) { s20_saved = cb; }
int32_t s20_call_saved(int32_t x) { return s20_saved ? s20_saved(s20_c_all, x) : -1; }
"#;

#[test]
fn stage20_nested_callback_param() {
    let src = r#"#[ffi(symbol = "s20_run")]
extern fn run(cb: fn(fn(i32): i32, i32): i32, x: i32): i32;
#[ffi(symbol = "s20_store")]
extern fn store(cb: fn(fn(i32): i32, i32): i32): ();
#[ffi(symbol = "s20_call_saved")]
extern fn call_saved(x: i32): i32;

fn apply(f: fn(i32): i32, x: i32): i32 { f(x) + 1 }

fn main() {
    println(run(apply, 5))
    let base = 3
    println(run((f: fn(i32): i32, x: i32) => f(x) * 2 + base, 4))
    let kept = ffi_cb_keep((f: fn(i32): i32, x: i32) => f(x) - base)
    store(kept)
    println(call_saved(7))
    ffi_cb_release(kept)
}
"#;
    let out = run_project("stage20_nested_cb", src, Some(STAGE20_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "106\n211\n104\n");
}

// ---------------------------------------------------------------------------
// 阶段 21：回调形参支持容器（Vec<T> / &[T] / &mut [T]）
// ---------------------------------------------------------------------------

const STAGE21_ADAPTER: &str = r#"#include <stdint.h>

/* Vec 形参回调按 `const int32_t*, int64_t` 两参数展开（生成代码同签名）。 */
typedef int32_t (*S21VecCb)(const int32_t *, int64_t);
/* 切片形参回调按 `lx_slice_i32`（`{void *data; int64_t len}`）struct 按值展开，
   与生成代码 `int32_t (*)(lx_slice_i32)` 一致。旧的「指针 + 长度」两参数写法
   在 SysV 下靠寄存器拆分碰巧对齐，Windows x64 的 struct-by-value 走指针会错位崩溃。 */
typedef struct { void *data; int64_t len; } S21Slice;
typedef int32_t (*S21SliceCb)(S21Slice);

int32_t s21_call_vec(S21VecCb cb, const int32_t *p, int64_t n) { return cb(p, n); }
static S21Slice s21_slice_of(const int32_t *p, int64_t n) {
    S21Slice s; s.data = (void *)p; s.len = n; return s;
}
int32_t s21_call_slice(S21SliceCb cb, const int32_t *p, int64_t n) { return cb(s21_slice_of(p, n)); }
int32_t s21_call_mut(S21SliceCb cb, int32_t *p, int64_t n) { return cb(s21_slice_of(p, n)); }
static S21VecCb s21_saved = 0;
void s21_store(S21VecCb cb) { s21_saved = cb; }
int32_t s21_call_saved(const int32_t *p, int64_t n) { return s21_saved ? s21_saved(p, n) : -1; }
"#;

#[test]
fn stage21_callback_container_params() {
    let src = r#"#[ffi(symbol = "s21_call_vec", borrow = ["p"])]
extern fn call_vec(cb: fn(Vec<i32>): i32, p: &[i32]): i32;
#[ffi(symbol = "s21_call_slice", borrow = ["p"])]
extern fn call_slice(cb: fn(&[i32]): i32, p: &[i32]): i32;
#[ffi(symbol = "s21_call_mut", borrow = ["p"])]
extern fn call_mut(cb: fn(&mut [i32]): i32, p: &mut [i32]): i32;
#[ffi(symbol = "s21_store")]
extern fn store(cb: fn(Vec<i32>): i32): ();
#[ffi(symbol = "s21_call_saved", borrow = ["p"])]
extern fn call_saved(p: &[i32]): i32;

fn sum_vec(v: Vec<i32>): i32 {
    let mut s = 0
    let mut i = 0
    while i < v.len() as i32 {
        s += v[i]
        i += 1
    }
    s
}

fn mutate(s: &mut [i32]): i32 {
    s[0] = s[0] + 5
    return s[0] + s[1]
}

fn main() {
    let mut a: Vec<i32> = Vec::new()
    a.push(1)
    a.push(2)
    a.push(3)
    println(call_vec(sum_vec, &a[..]))
    let base = 10
    println(call_slice((s: &[i32]) => s[0] + s[2] + base, &a[..]))
    println(call_mut(mutate, &mut a[..]))
    println(a[0])
    let kept = ffi_cb_keep((v: Vec<i32>) => v[0] + v[1])
    store(kept)
    println(call_saved(&a[..]))
    ffi_cb_release(kept)
}
"#;
    let out = run_project("stage21_cb_containers", src, Some(STAGE21_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "6\n14\n8\n6\n8\n");
}

// ---------------------------------------------------------------------------
// 阶段 22：回调与 C 返回函数指针的返回位置支持 str（C ABI const char*）
// ---------------------------------------------------------------------------

const STAGE22_ADAPTER: &str = r#"#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef const char *(*S22Cb)(int32_t);

int32_t s22_apply_len(S22Cb cb, int32_t x) {
    const char *s = cb(x);
    if (!s) return -1;
    int32_t n = (int32_t)strlen(s);
    free((void *)s);
    return n;
}

static S22Cb s22_saved = 0;
void s22_store(S22Cb cb) { s22_saved = cb; }
int32_t s22_saved_len(int32_t x) {
    const char *s = s22_saved ? s22_saved(x) : 0;
    if (!s) return -1;
    int32_t n = (int32_t)strlen(s);
    free((void *)s);
    return n;
}

static const char *s22_cstr(int32_t i) { return i == 0 ? "zero" : "hello!"; }
S22Cb s22_get(void) { return s22_cstr; }
"#;

#[test]
fn stage22_callback_and_fn_pointer_return_str() {
    let src = r#"#[ffi(symbol = "s22_apply_len")]
extern fn apply_len(cb: fn(i32): str, x: i32): i32;
#[ffi(symbol = "s22_store")]
extern fn store(cb: fn(i32): str): ();
#[ffi(symbol = "s22_saved_len")]
extern fn saved_len(x: i32): i32;
#[ffi(symbol = "s22_get")]
extern fn get(): fn(i32): str;

fn label(x: i32): str {
    if x == 0 { "zero" } else { "hello!" }
}

fn main() {
    println(apply_len(label, 0))
    println(apply_len(label, 1))
    let prefix = "ok"
    println(apply_len((x: i32) => prefix, 2))
    let kept = ffi_cb_keep(label)
    store(kept)
    println(saved_len(1))
    ffi_cb_release(kept)
    let f = get()
    println(f(0))
    println(f(1))
}
"#;
    let out = run_project("stage22_cb_str_return", src, Some(STAGE22_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "4\n6\n2\n6\nzero\nhello!\n");
}

// ---------------------------------------------------------------------------
// 阶段 23：纯标量 struct 支持嵌套纯标量 struct 字段
// ---------------------------------------------------------------------------

const STAGE23_ADAPTER: &str = r#"#include <stdint.h>

typedef struct S23Inner { int32_t a; int32_t b; } S23Inner;
typedef struct S23Outer { S23Inner in; int32_t arr[2]; } S23Outer;

S23Outer s23_make(int32_t x) {
    S23Outer o;
    o.in.a = x;
    o.in.b = x + 1;
    o.arr[0] = x * 2;
    o.arr[1] = x * 3;
    return o;
}

int32_t s23_sum(S23Outer o) {
    return o.in.a + o.in.b + o.arr[0] + o.arr[1];
}

S23Outer s23_apply(S23Outer (*cb)(S23Outer), S23Outer o) { return cb(o); }
"#;

#[test]
fn stage23_nested_scalar_struct_fields() {
    let src = r#"struct Inner { a: i32, b: i32 }
struct Outer { inner: Inner, arr: [i32; 2] }

#[ffi(symbol = "s23_make")]
extern fn make(x: i32): Outer;
#[ffi(symbol = "s23_sum")]
extern fn sum(o: Outer): i32;
#[ffi(symbol = "s23_apply")]
extern fn apply(cb: fn(Outer): Outer, o: Outer): Outer;

fn bump(o: Outer): Outer {
    let mut r = o
    r.inner.a += 10
    r.arr[1] += 1
    r
}

fn main() {
    let o = make(3)
    println(o.inner.b)
    println(o.arr[1])
    println(sum(o))
    let r = apply(bump, make(3))
    println(r.inner.a)
    println(r.arr[1])
    println(sum(r))
}
"#;
    let out = run_project("stage23_nested_struct", src, Some(STAGE23_ADAPTER), &[]);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(stdout_of(&out), "4\n9\n22\n13\n10\n33\n");
}
