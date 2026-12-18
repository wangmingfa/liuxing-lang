//! `RawBuf<T>` 阶段 C：FFI 借用展开、切片借用、`LX0393`、线程/共享口径。
//!
//! 覆盖：`#[ffi(borrow)]` 把 `RawBuf<T>` 展开为 `T *data, int64_t len`（不移动、
//! 不 `lx_gc_keep`）；C 原地写/读回与 lx 逐元素一致；`&mut [T]`/`&[T]` 切片借用；
//! 空 `RawBuf` 传 NULL/0；调用期 C 回调触发 GC 不移动数据/地址；多线程各自
//! `RawBuf` 结果一致；RawBuf 捕获进 `spawn`/`spawn_thread` 报 `LX0391` +
//! `E0502`/`E0503`；`LX0393` 覆盖所有不支持位置。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn lx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lx"))
}

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lx-rawbuf-ffi-{}-{name}", std::process::id()));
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

fn check_src(name: &str, src: &str) -> (bool, String, String) {
    let dir = tmp_dir(name);
    let file = dir.join("main.lx");
    write(&file, src);
    let out = lx().arg("check").arg(&file).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    (out.status.success(), stdout, stderr)
}

fn assert_check_err(name: &str, src: &str, code: &str) {
    let (ok, stdout, stderr) = check_src(name, src);
    assert!(
        !ok,
        "应当报 `{code}` 却通过了\nsource:\n{src}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("error[{code}]")),
        "期望 `{code}`\nsource:\n{src}\nstderr:\n{stderr}"
    );
}

fn run_project(name: &str, main_src: &str, adapter_c: &str, env: &[(&str, &str)]) -> Output {
    let dir = tmp_dir(name);
    let toml = "[package]\nname = \"rawbuf_ffi\"\n\n[[bin]]\nname = \"rawbuf_ffi\"\npath = \"main.lx\"\n\n[[ffi]]\nsource = \"ffi/adapter.c\"\n";
    write(&dir.join("lx.toml"), toml);
    write(&dir.join("main.lx"), main_src);
    write(&dir.join("ffi/adapter.c"), adapter_c);
    let mut cmd = lx();
    cmd.arg("run").arg(dir.join("main.lx"));
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn stdout_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

fn stderr_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n")
}

fn assert_run_ok(name: &str, out: &Output, want: &str) {
    assert!(
        out.status.success(),
        "{name} 运行失败\nstdout:\n{}\nstderr:\n{}",
        stdout_of(out),
        stderr_of(out)
    );
    assert_eq!(
        stdout_of(out),
        want,
        "{name} 输出不符\nstderr:\n{}",
        stderr_of(out)
    );
}

const ADAPTER_C: &str = r#"
#include <stdint.h>
#include <stddef.h>

float rb_sum(const float *a, int64_t n) {
    float s = 0.0f;
    for (int64_t i = 0; i < n; i++) s += a[i];
    return s;
}

void rb_fill(float *a, int64_t n, float v) {
    for (int64_t i = 0; i < n; i++) a[i] = v;
}

void rb_scale(float *a, int64_t n, float k) {
    for (int64_t i = 0; i < n; i++) a[i] *= k;
}

int64_t rb_is_null(const float *a, int64_t n) {
    return (a == NULL && n == 0) ? 1 : 0;
}

uint64_t rb_addr(float *a, int64_t n) {
    (void)n;
    return (uint64_t)(uintptr_t)a;
}

void rb_parallel_fill(float *a, int64_t n, float v) {
    for (int64_t i = 0; i < n; i++) a[i] = v;
}

float rb_churn(float *a, int64_t n, float v, void (*cb)(void)) {
    for (int64_t i = 0; i < n; i++) a[i] = v * (float)(i + 1);
    cb();
    float s = 0.0f;
    for (int64_t i = 0; i < n; i++) s += a[i];
    return s;
}
"#;

#[test]
fn rawbuf_borrow_read_write_roundtrip_matches_lx() {
    let src = r#"#[ffi(symbol = "rb_sum", borrow = ["a"])]
extern fn rb_sum(a: RawBuf<f32>): f32;

#[ffi(symbol = "rb_fill", borrow = ["a"])]
extern fn rb_fill(a: RawBuf<f32>, v: f32): ();

#[ffi(symbol = "rb_scale", borrow = ["a"])]
extern fn rb_scale(a: RawBuf<f32>, k: f32): ();

fn main() {
    let mut b = RawBuf<f32>::filled(4, 1.0)
    println(rb_sum(b))
    rb_fill(b, 2.0)
    println(b[0])
    println(b[3])
    println(rb_sum(b))
    rb_scale(b, 3.0)
    println(b[0])
    println(b[3])
    println(rb_sum(b))
    println(b.len())
}
"#;
    let out = run_project("roundtrip", src, ADAPTER_C, &[("LX_RAW_STATS", "1")]);
    assert_run_ok("roundtrip", &out, "4\n2\n2\n8\n6\n6\n24\n4\n");
    let err = stderr_of(&out);
    assert!(
        err.contains("rawbuf: allocs=1 frees=1 live=0"),
        "释放统计应平衡：\n{err}"
    );
}

#[test]
fn rawbuf_slice_borrow_readonly_and_mut() {
    let src = r#"#[ffi(symbol = "rb_sum", borrow = ["s"])]
extern fn rb_sum_slice(s: &[f32]): f32;

#[ffi(symbol = "rb_fill", borrow = ["s"])]
extern fn rb_fill_slice(s: &mut [f32], v: f32): ();

#[ffi(symbol = "rb_scale", borrow = ["s"])]
extern fn rb_scale_slice(s: &mut [f32], k: f32): ();

fn main() {
    let mut b = RawBuf<f32>::filled(5, 1.0)
    let all = b.as_slice()
    println(rb_sum_slice(all))
    let part = b.as_mut_slice()
    rb_fill_slice(part, 3.0)
    println(b[0])
    println(b[4])
    rb_scale_slice(b.as_mut_slice(), 2.0)
    println(b[2])
    println(rb_sum_slice(b.as_slice()))
    let tail = &mut b[1..3]
    rb_fill_slice(tail, 9.0)
    println(b[0])
    println(b[1])
    println(b[2])
    println(b[3])
}
"#;
    let out = run_project("slice", src, ADAPTER_C, &[]);
    assert_run_ok("slice", &out, "5\n3\n3\n6\n30\n6\n9\n9\n6\n");
}

#[test]
fn rawbuf_empty_and_gc_churn_keep_address() {
    let src = r#"#[ffi(symbol = "rb_is_null", borrow = ["a"])]
extern fn rb_is_null(a: RawBuf<f32>): i64;

#[ffi(symbol = "rb_addr", borrow = ["a"])]
extern fn rb_addr(a: RawBuf<f32>): u64;

#[ffi(symbol = "rb_churn", borrow = ["a"])]
extern fn rb_churn(a: RawBuf<f32>, v: f32, cb: fn(): ()): f32;

fn churn() {
    let mut junk: Vec<Vec<i32>> = Vec::new()
    for j in 0..500 {
        let mut v: Vec<i32> = Vec::new()
        for k in 0..32 {
            v.push(j + k)
        }
        junk.push(v)
    }
    println(junk.len())
}

fn main() {
    let empty = RawBuf<f32>::zeroed(0)
    println(rb_is_null(empty))
    let mut b = RawBuf<f32>::zeroed(4)
    let p1 = rb_addr(b)
    println(rb_churn(b, 5.0, churn))
    let p2 = rb_addr(b)
    println(p1 == p2)
    println(p1 != 0u64)
    println(b[0])
    println(b[3])
}
"#;
    let out = run_project("churn", src, ADAPTER_C, &[]);
    assert_run_ok("churn", &out, "1\n500\n50\ntrue\ntrue\n5\n20\n");
}

#[test]
fn rawbuf_multithread_each_owns_its_own_buffer() {
    let src = r#"fn worker(base: i64): i64 {
    let mut acc = 0i64
    for round in 0..100 {
        let mut b = RawBuf<i64>::zeroed(4)
        for i in 0..4 {
            b[i] = base + round + i
        }
        let mut s = 0i64
        for i in 0..4 {
            s = s + b[i]
        }
        acc = acc + s
    }
    acc
}

fn main() {
    let h1 = spawn_thread { worker(1) }
    let h2 = spawn_thread { worker(10) }
    let h3 = spawn_thread { worker(100) }
    let h4 = spawn_thread { worker(1000) }
    println(h1.await)
    println(h2.await)
    println(h3.await)
    println(h4.await)
}
"#;
    let out = run_project("threads", src, ADAPTER_C, &[("LX_RAW_STATS", "1")]);
    assert_run_ok("threads", &out, "20800\n24400\n60400\n420400\n");
    let err = stderr_of(&out);
    assert!(
        err.contains("rawbuf: allocs=400 frees=400 live=0"),
        "多线程分配/释放应平衡：\n{err}"
    );
}

#[test]
fn rawbuf_capture_into_spawn_rejected() {
    let spawn_src = r#"fn main() {
    let b = RawBuf<f32>::zeroed(2)
    let h = spawn {
        println(b.len())
    }
    h.await
}
"#;
    let (ok, stdout, stderr) = check_src("spawn_capture", spawn_src);
    assert!(!ok, "spawn 捕获 RawBuf 应失败：\n{stdout}\n{stderr}");
    assert!(
        stderr.contains("LX0391") && stderr.contains("E0502"),
        "期望 LX0391 + E0502：\n{stderr}"
    );

    let thread_src = r#"fn main() {
    let b = RawBuf<f32>::zeroed(2)
    let h = spawn_thread {
        println(b.len())
    }
    h.await
}
"#;
    let (ok, stdout, stderr) = check_src("thread_capture", thread_src);
    assert!(!ok, "spawn_thread 捕获 RawBuf 应失败：\n{stdout}\n{stderr}");
    assert!(
        stderr.contains("LX0391") && stderr.contains("E0503"),
        "期望 LX0391 + E0503：\n{stderr}"
    );
}

#[test]
fn rawbuf_ffi_misuse_lx0393() {
    // 缺 borrow
    assert_check_err(
        "rb_missing_borrow",
        "#[ffi(symbol = \"f\")]\nextern fn f(a: RawBuf<f32>): ();\nfn main() {}\n",
        "LX0393",
    );
    // owned
    assert_check_err(
        "rb_owned",
        "#[ffi(owned = [\"a\"], symbol = \"f\")]\nextern fn f(a: RawBuf<f32>): ();\nfn main() {}\n",
        "LX0393",
    );
    // 返回 RawBuf
    assert_check_err(
        "rb_return",
        "#[ffi(symbol = \"f\")]\nextern fn f(): RawBuf<f32>;\nfn main() {}\n",
        "LX0393",
    );
    // 未标 borrow 的包装 struct 含 RawBuf
    assert_check_err(
        "rb_struct_by_value",
        "struct W { b: RawBuf<i32> }\n#[ffi(symbol = \"f\")]\nextern fn f(w: W): ();\nfn main() {}\n",
        "LX0393",
    );
    // 返回包装 struct 含 RawBuf
    assert_check_err(
        "rb_struct_ret",
        "struct W { b: RawBuf<i32> }\n#[ffi(symbol = \"f\")]\nextern fn f(): W;\nfn main() {}\n",
        "LX0393",
    );
    // 回调形参含 RawBuf
    assert_check_err(
        "rb_cb_param",
        "#[ffi(symbol = \"f\")]\nextern fn f(cb: fn(RawBuf<f32>): ()): ();\nfn main() {}\n",
        "LX0393",
    );
    // 回调返回 RawBuf
    assert_check_err(
        "rb_cb_ret",
        "#[ffi(symbol = \"f\")]\nextern fn f(cb: fn(): RawBuf<f32>): ();\nfn main() {}\n",
        "LX0393",
    );
    // C 返回函数指针带 RawBuf 形参
    assert_check_err(
        "rb_fnptr_param",
        "#[ffi(symbol = \"f\")]\nextern fn f(): fn mut(RawBuf<f32>): i32;\nfn main() {}\n",
        "LX0393",
    );
    // C 返回函数指针返回 RawBuf
    assert_check_err(
        "rb_fnptr_ret",
        "#[ffi(symbol = \"f\")]\nextern fn f(): fn mut(): RawBuf<f32>;\nfn main() {}\n",
        "LX0393",
    );
    // 变参额外实参 RawBuf
    assert_check_err(
        "rb_variadic",
        "#[ffi(symbol = \"f\")]\nextern fn f(n: i32, ...);\nfn main() {\n    let b = RawBuf<f32>::zeroed(1)\n    f(1, b)\n}\n",
        "LX0393",
    );
    // 合法 borrow 通过
    let (ok, stdout, stderr) = check_src(
        "rb_ok",
        "#[ffi(symbol = \"f\", borrow = [\"a\"])]\nextern fn f(a: RawBuf<f32>): ();\nfn main() { let b = RawBuf<f32>::zeroed(1)\n f(b) }\n",
    );
    assert!(ok, "合法 RawBuf borrow 应通过：\n{stdout}\n{stderr}");
}

#[test]
fn rawbuf_borrow_codegen_prototype_and_no_keep() {
    let dir = tmp_dir("codegen");
    let file = dir.join("main.lx");
    write(
        &file,
        r#"#[ffi(symbol = "rb_sum", borrow = ["a"])]
extern fn rb_sum(a: RawBuf<f32>): f32;

fn main() {
    let b = RawBuf<f32>::filled(2, 1.0)
    println(rb_sum(b))
}
"#,
    );
    let cpath = dir.join("out.c");
    let out = lx()
        .arg("build")
        .arg(&file)
        .arg("--emit-c")
        .arg("--c")
        .arg(&cpath)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "emit-c 失败：\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let c = std::fs::read_to_string(&cpath).unwrap();
    assert!(
        c.contains("float rb_sum(float *a0, int64_t a0_len);"),
        "C 原型应为 T *data, int64_t len：\n{}",
        c.lines()
            .filter(|l| l.contains("rb_sum"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let call_line = c
        .lines()
        .find(|l| l.contains("rb_sum(") && !l.trim_start().starts_with("extern"))
        .unwrap_or("");
    assert!(
        call_line.contains("float *)") && call_line.contains(".data") && call_line.contains(".len"),
        "调用应展开 data/len：{call_line}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
