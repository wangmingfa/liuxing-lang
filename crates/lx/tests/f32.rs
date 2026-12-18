//! `f32` 真单精度类型（《流星语言 f32 与无托管数据块设计 v1》阶段 A）。
//!
//! 覆盖：混合精度报 `LX0211`、字面量后缀/期望类型、FFI 全链路
//! （形参/返回、结构体、回调、变参、`Vec<f32>`、`&[f32]`/`&mut [f32]`、
//! C 返回 `Vec<f32>`、`sizeof(float)==4`）、常量折叠与运行期一致。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn lx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lx"))
}

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lx-f32-{}-{name}", std::process::id()));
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

fn project(name: &str, main_src: &str, adapter_c: Option<&str>) -> PathBuf {
    let dir = tmp_dir(name);
    let mut toml = String::from(
        "[package]\nname = \"f32_test\"\n\n[[bin]]\nname = \"f32_test\"\npath = \"main.lx\"\n",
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

fn run_project(name: &str, main_src: &str, adapter_c: Option<&str>) -> Output {
    let entry = project(name, main_src, adapter_c);
    lx().arg("run").arg(&entry).output().unwrap()
}

fn stdout_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

fn stderr_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n")
}

#[test]
fn f32_f64_mixing_is_lx0211() {
    let cases = [
        (
            "add_mix",
            "fn main() {\n    let a: f32 = 1.5\n    let d: f64 = 2.5\n    let _x = a + d\n}\n",
        ),
        (
            "cmp_mix",
            "fn main() {\n    let a: f32 = 1.5\n    let d: f64 = 2.5\n    let _x = a < d\n}\n",
        ),
        (
            "assign_mix",
            "fn main() {\n    let d: f64 = 2.5\n    let _x: f32 = d\n}\n",
        ),
        (
            "let_mix_float",
            "fn main() {\n    let _x: f32 = 1.0 / 3.0\n}\n",
        ),
        (
            "suffix_f64_in_f32",
            "fn main() {\n    let _x: f32 = 2.5f64\n}\n",
        ),
        (
            "arg_mix",
            "fn take(x: f32): f32 { x }\nfn main() {\n    let d: f64 = 1.5\n    let _x = take(d)\n}\n",
        ),
        (
            "powf_mix",
            "fn main() {\n    let a: f32 = 2.0\n    let d: f64 = 1.5\n    let _x = a.powf(d)\n}\n",
        ),
    ];
    for (name, src) in cases {
        assert_check_err(name, src, "LX0211");
    }
    // 函数体返回类型不符沿用 LX0223
    assert_check_err(
        "ret_mix",
        "fn give(): f32 {\n    let d: f64 = 1.5\n    d\n}\nfn main() {}\n",
        "LX0223",
    );
}

const ADAPTER: &str = r#"#include <stdint.h>
#include <stdarg.h>

int32_t f32_sizeof(void) { return (int32_t)sizeof(float); }
float f32_add(float a, float b) { return a + b; }
float f32_apply(float (*cb)(float), float x) { return cb(x); }
float f32_apply_mut(float (*cb)(float), float x) { return cb(x) + 1.0f; }

typedef struct { float x; float y; } F32Point;
float f32_point_sum(F32Point p) { return p.x + p.y; }
F32Point f32_point_make(float x, float y) { F32Point p; p.x = x; p.y = y; return p; }

double f32_vsum(int32_t n, ...) {
    va_list ap;
    va_start(ap, n);
    double s = 0.0;
    for (int32_t i = 0; i < n; i++) s += va_arg(ap, double);
    va_end(ap);
    return s;
}

int64_t f32_sum_vec(float *a, int64_t n) {
    double s = 0.0;
    for (int64_t i = 0; i < n; i++) s += a[i];
    return (int64_t)(s * 4.0);
}

void f32_scale_vec(float *a, int64_t n, float k) {
    for (int64_t i = 0; i < n; i++) a[i] *= k;
}

int64_t f32_sum_slice(float const *a, int64_t n) {
    double s = 0.0;
    for (int64_t i = 0; i < n; i++) s += a[i];
    return (int64_t)(s * 4.0);
}

void f32_fill_slice(float *a, int64_t n, float v) {
    for (int64_t i = 0; i < n; i++) a[i] = v;
}

typedef struct { const void *data; int64_t len; } LxVecView;
static float f32_out[3] = {0.5f, 1.5f, 2.25f};
LxVecView f32_get_vec(void) { return (LxVecView){ f32_out, 3 }; }
"#;

#[test]
fn f32_ffi_full_chain() {
    let src = r#"struct Point { x: f32, y: f32 }

#[ffi(symbol = "f32_sizeof")]
extern fn f32_sizeof(): i32;
#[ffi(symbol = "f32_add")]
extern fn c_add(a: f32, b: f32): f32;
#[ffi(symbol = "f32_apply")]
extern fn c_apply(cb: fn(f32): f32, x: f32): f32;
#[ffi(symbol = "f32_apply_mut")]
extern fn c_apply_mut(cb: fn mut(f32): f32, x: f32): f32;
#[ffi(symbol = "f32_point_sum")]
extern fn c_point_sum(p: Point): f32;
#[ffi(symbol = "f32_point_make")]
extern fn c_point_make(x: f32, y: f32): Point;
#[ffi(symbol = "f32_vsum")]
extern fn c_vsum(n: i32, ...): f64;
#[ffi(symbol = "f32_sum_vec", borrow = ["a"])]
extern fn c_sum_vec(a: Vec<f32>): i64;
#[ffi(symbol = "f32_scale_vec", borrow = ["a"])]
extern fn c_scale_vec(a: Vec<f32>, k: f32): ();
#[ffi(symbol = "f32_sum_slice", borrow = ["s"])]
extern fn c_sum_slice(s: &[f32]): i64;
#[ffi(symbol = "f32_fill_slice", borrow = ["s"])]
extern fn c_fill_slice(s: &mut [f32], v: f32): ();
#[ffi(symbol = "f32_get_vec")]
extern fn c_get_vec(): Vec<f32>;

fn double(x: f32): f32 {
    x * 2.0
}

fn main() {
    println(f32_sizeof())
    let a: f32 = 1.5
    let b = 2.25f32
    println(c_add(a, b))
    println(c_apply(double, 1.5f32))
    println(c_apply_mut((x: f32) => x + 0.5f32, 2.0f32))
    let p = Point { x: 1.0, y: 2.5 }
    println(c_point_sum(p))
    let q = c_point_make(2.0f32, 3.5f32)
    println(q.x)
    println(q.y)
    println(c_vsum(2, a, b))

    let mut v: Vec<f32> = Vec::new()
    v.push(1.0f32)
    v.push(2.0f32)
    v.push(3.0f32)
    println(c_sum_vec(v))
    c_scale_vec(v, 0.5f32)
    println(c_sum_vec(v))

    let mut arr = [1.0f32, 2.0f32, 3.0f32]
    println(c_sum_slice(&arr[..]))
    c_fill_slice(&mut arr[..], 0.25f32)
    println(arr[0])
    println(arr[2])

    let cv = c_get_vec()
    println(cv.len())
    println(cv[0] + cv[2])
}
"#;
    let out = run_project("full_chain", src, Some(ADAPTER));
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout_of(&out),
        stderr_of(&out)
    );
    assert_eq!(
        stdout_of(&out),
        "4\n3.75\n3\n3.5\n3.5\n2\n3.5\n3.75\n24\n12\n24\n0.25\n0.25\n3\n2.75\n",
        "stderr:\n{}",
        stderr_of(&out)
    );
}

#[test]
fn f32_emits_c_float_and_constant_suffix() {
    let file = project(
        "emit_c",
        r#"#[ffi(symbol = "f32_add")]
extern fn c_add(a: f32, b: f32): f32;

const THIRD: f32 = 1.0f32 / 3.0

fn main() {
    let a: f32 = 1.5
    let b = a + 2.0f32
    let c = c_add(a, b)
    println(c)
    println(THIRD == 1.0f32 / 3.0)
}
"#,
        Some(ADAPTER),
    );
    let cfile = file.parent().unwrap().join("out.c");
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
        c.contains("float f32_add(") && !c.contains("double f32_add("),
        "extern 声明应使用 C float：\n{c}"
    );
    assert!(c.contains("float v_a"), "f32 局部变量应落成 C float：\n{c}");
    assert!(
        c.contains("1.0f") && c.contains("3.0f"),
        "f32 字面量应带 f 后缀：\n{c}"
    );
    assert!(!c.contains("double v_a"), "f32 不应退化成 double：\n{c}");

    let run = lx().arg("run").arg(&file).output().unwrap();
    assert!(run.status.success(), "{}", stderr_of(&run));
    assert_eq!(stdout_of(&run), "5\ntrue\n");
}

#[test]
fn f32_const_fold_matches_runtime() {
    let out = run_project(
        "const_fold",
        r#"const A: f32 = 0.1f32 + 0.2f32
const B: f32 = 1.0f32 / 3.0
const C: f32 = 2.5f32 + 1
const D: f32 = 7.0f32 % 2.0
fn main() {
    let a: f32 = 0.1
    let b: f32 = 0.2
    println(A == a + b)
    println(B == 1.0f32 / 3.0)
    println(C == 3.5f32)
    println(D == 1.0f32)
    println(0.1f32 + 0.2f32 == 0.3f32)
    println(16777216.0f32 + 1.0f32 == 16777216.0f32)
}
"#,
        None,
    );
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(stdout_of(&out), "true\ntrue\ntrue\ntrue\ntrue\ntrue\n");
}
