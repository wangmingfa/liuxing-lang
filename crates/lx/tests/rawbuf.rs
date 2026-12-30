//! `RawBuf<T>` 无托管数据块核心（《流星语言 f32 与无托管数据块设计 v1》阶段 B）。
//!
//! 覆盖：语义诊断（LX0390/LX0391/LX0392、move 后使用 LX0201、借用期间扩容
//! LX0217）、越界与拷贝长度不符的运行期 panic、确定性释放可观测（`LX_RAW_STATS`
//! 统计 allocs/frees/live）、panic 展开与提前返回不泄漏、struct/Option/Result
//! 持有、GC 压力下数据不变。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn lx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lx"))
}

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lx-rawbuf-{}-{name}", std::process::id()));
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

fn run_src(name: &str, src: &str, stats: bool) -> Output {
    let dir = tmp_dir(name);
    let file = dir.join("main.lx");
    write(&file, src);
    let mut cmd = lx();
    cmd.arg("run").arg(&file);
    if stats {
        cmd.env("LX_RAW_STATS", "1");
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

/// 运行带 `LX_RAW_STATS=1` 的源码，断言退出成功、输出匹配、且释放统计平衡（live=0）。
fn assert_stats_clean(name: &str, src: &str, want_stdout: &str) {
    let out = run_src(name, src, true);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(
        out.status.success(),
        "{name}: 期望成功\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout, want_stdout,
        "{name}: stdout 不符\nstderr:\n{stderr}"
    );
    let line = stderr
        .lines()
        .find(|l| l.starts_with("rawbuf: allocs="))
        .unwrap_or_else(|| panic!("{name}: 未看到 rawbuf 统计行\nstderr:\n{stderr}"));
    let nums: Vec<i64> = line
        .split_whitespace()
        .filter_map(|p| p.split('=').nth(1))
        .filter_map(|v| v.parse().ok())
        .collect();
    assert_eq!(nums.len(), 3, "{name}: 统计行格式异常: {line}");
    let (allocs, frees, live) = (nums[0], nums[1], nums[2]);
    assert!(allocs > 0, "{name}: 应当发生过分配: {line}");
    assert_eq!(allocs, frees, "{name}: allocs/frees 不平衡: {line}");
    assert_eq!(live, 0, "{name}: 存在泄漏: {line}");
}

#[test]
fn bad_element_type_is_lx0390() {
    let cases = [
        (
            "str",
            "fn main() {\n    let _b = RawBuf<str>::zeroed(1)\n}\n",
        ),
        (
            "vec",
            "fn main() {\n    let _b = RawBuf<Vec<i32>>::zeroed(1)\n}\n",
        ),
        (
            "struct",
            "struct S { x: i32 }\nfn main() {\n    let _b = RawBuf<S>::zeroed(1)\n}\n",
        ),
        (
            "nested_rawbuf",
            "fn main() {\n    let _b = RawBuf<RawBuf<i32>>::zeroed(1)\n}\n",
        ),
    ];
    for (name, src) in cases {
        assert_check_err(&format!("bad_elem_{name}"), src, "LX0390");
    }
}

#[test]
fn bad_generic_arity_is_lx0392() {
    let cases = [
        (
            "bare",
            "fn main() {\n    let _b: RawBuf = RawBuf::zeroed(1)\n}\n",
        ),
        (
            "two_args",
            "fn main() {\n    let _b = RawBuf<i32, i32>::zeroed(1)\n}\n",
        ),
    ];
    for (name, src) in cases {
        assert_check_err(&format!("arity_{name}"), src, "LX0392");
    }
}

#[test]
fn rawbuf_in_gc_container_or_capture_is_lx0391() {
    let cases = [
        (
            "vec",
            "fn main() {\n    let _v: Vec<RawBuf<f32>> = Vec::new()\n}\n",
        ),
        (
            "map_value",
            "fn main() {\n    let _m: Map<str, RawBuf<f32>> = Map::new()\n}\n",
        ),
        (
            "set",
            "fn main() {\n    let _s: Set<RawBuf<f32>> = Set::new()\n}\n",
        ),
        (
            "box",
            "fn main() {\n    let _b: Box<RawBuf<f32>> = Box::new(RawBuf<f32>::zeroed(1))\n}\n",
        ),
        (
            "closure_capture",
            "fn main() {\n    let b = RawBuf<f32>::zeroed(1)\n    let f = () => b.len()\n    println(f())\n}\n",
        ),
    ];
    for (name, src) in cases {
        assert_check_err(&format!("container_{name}"), src, "LX0391");
    }
}

#[test]
fn unsafe_share_with_rawbuf_is_lx0391() {
    let cases = [
        (
            "struct",
            "unsafe share struct S { b: RawBuf<f32> }\nfn main() {\n    let _s = S { b: RawBuf<f32>::zeroed(1) }\n}\n",
        ),
        (
            "nested_struct",
            "struct Inner { b: RawBuf<i32> }\nunsafe share struct Outer { inner: Inner }\nfn main() {\n    let _o = Outer { inner: Inner { b: RawBuf<i32>::zeroed(1) } }\n}\n",
        ),
        (
            "enum",
            "unsafe share enum E { A(RawBuf<i32>), B }\nfn main() {\n    let _e = E::B\n}\n",
        ),
    ];
    for (name, src) in cases {
        assert_check_err(&format!("unsafe_share_{name}"), src, "LX0391");
    }
}

#[test]
fn move_then_use_is_lx0201() {
    let src = "fn main() {\n    let b = RawBuf<f32>::zeroed(1)\n    let c = b\n    let _n = b.len()\n    c.free()\n}\n";
    assert_check_err("move_then_use", src, "LX0201");
}

#[test]
fn resize_while_borrowed_is_lx0217() {
    let src = "fn main() {\n    let mut b = RawBuf<f32>::zeroed(2)\n    let s = b.as_slice()\n    b.resize(4, 1.0)\n    println(s[0])\n}\n";
    assert_check_err("resize_borrowed", src, "LX0217");
}

#[test]
fn split_at_mut_borrow_blocks_resize_and_move() {
    let resize = "fn main() {\n    let mut b = RawBuf<i32>::zeroed(4)\n    let (left, right) = b.split_at_mut(2)\n    b.push(1)\n    println(left[0] + right[0])\n}\n";
    assert_check_err("split_resize", resize, "LX0217");
    let moved = "fn main() {\n    let mut b = RawBuf<i32>::zeroed(4)\n    let (left, right) = b.split_at_mut(2)\n    let c = b\n    println(left[0] + right[0])\n    println(c.len())\n}\n";
    assert_check_err("split_move", moved, "LX0217");
    let ok = "\
fn main() {
    let mut b = RawBuf<i32>::zeroed(4)
    let (left, right) = b.split_at_mut(2)
    left[0] = 7
    right[0] = 9
    println(left[0] + right[0])
    b.push(5)
    println(b.len())
}
";
    assert_stats_clean("split_nll", ok, "16\n5\n");
}

#[test]
fn split_at_mut_halves_and_bounds_panics() {
    let src = "\
fn main() {
    let mut b = RawBuf<i32>::filled(5, 0)
    for i in 0..5 {
        b[i] = i
    }
    let (left, right) = b.split_at_mut(2)
    left[1] = 20
    right[0] = 30
    println(left.len())
    println(right.len())
    println(b[1])
    println(b[2])
    println(b[0] + b[4])
    let (empty, all) = b.split_at_mut(0)
    println(empty.len())
    println(all.len())
    println(all[3])
}
";
    assert_stats_clean("split_halves", src, "2\n3\n20\n30\n4\n0\n5\n3\n");

    for (name, mid) in [("oob_high", "6"), ("oob_negative", "-1")] {
        let bad = if name == "oob_negative" {
            "fn main() {\n    let mut b = RawBuf<i32>::zeroed(4)\n    let mid: i64 = -1\n    let (_left, _right) = b.split_at_mut(mid)\n}\n".to_string()
        } else {
            format!(
                "fn main() {{\n    let mut b = RawBuf<i32>::zeroed(4)\n    let (_left, _right) = b.split_at_mut({mid})\n}}\n"
            )
        };
        let out = run_src(&format!("split_{name}"), &bad, false);
        let stderr = stderr_of(&out);
        assert_eq!(out.status.code(), Some(1), "{name}: stderr:\n{stderr}");
        assert!(
            stderr.contains("panic: rawbuf split_at_mut out of bounds"),
            "{name}: stderr:\n{stderr}"
        );
    }
}

#[test]
fn index_out_of_bounds_panics() {
    for (name, access) in [("read", "let _x = b[2]"), ("write", "b[2] = 1.0")] {
        let src = format!(
            "fn main() {{\n    let mut b = RawBuf<f32>::zeroed(2)\n    {} \n    b.free()\n}}\n",
            access
        );
        let out = run_src(&format!("oob_{name}"), &src, false);
        let stderr = stderr_of(&out);
        assert_eq!(out.status.code(), Some(1), "{name}: stderr:\n{stderr}");
        assert!(
            stderr.contains("panic: rawbuf index out of bounds"),
            "{name}: 缺少越界 panic 信息\nstderr:\n{stderr}"
        );
    }
}

#[test]
fn copy_mismatch_and_within_panics() {
    let mismatch = "fn main() {\n    let mut b = RawBuf<f32>::zeroed(2)\n    let s = [1.0f32]\n    b.copy_from_slice(&s[..])\n}\n";
    let out = run_src("copy_mismatch", mismatch, false);
    let stderr = stderr_of(&out);
    assert_eq!(out.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(
        stderr.contains("panic: copy_from_slice length mismatch"),
        "stderr:\n{stderr}"
    );

    let within =
        "fn main() {\n    let mut b = RawBuf<f32>::zeroed(2)\n    b.copy_within(1, 0, 2)\n}\n";
    let out = run_src("copy_within", within, false);
    let stderr = stderr_of(&out);
    assert_eq!(out.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(
        stderr.contains("panic: copy_within out of bounds"),
        "stderr:\n{stderr}"
    );
}

#[test]
fn drops_are_observable_and_balanced() {
    // 普通作用域、提前 return、传参、struct 字段、Option/Result 局部量。
    let normal = "\
fn main() {
    let a = RawBuf<f32>::zeroed(2)
    let mut b = RawBuf<i32>::filled(3, 7)
    b.push(8)
    println(a.len())
    println(b[3])
}
";
    assert_stats_clean("stats_normal", normal, "2\n8\n");

    let early = "\
fn f(flag: bool) {
    let b = RawBuf<f32>::filled(2, 4.0)
    if flag {
        println(b[0])
        return
    }
    println(b[1])
}
fn take(b: RawBuf<f32>): f32 {
    b[0]
}
fn main() {
    f(true)
    f(false)
    let c = RawBuf<f32>::filled(1, 9.0)
    println(take(c))
}
";
    assert_stats_clean("stats_early", early, "4\n4\n9\n");

    let struct_fields = "\
struct Holder {
    a: RawBuf<i32>,
    b: RawBuf<f32>,
}
fn main() {
    let h = Holder { a: RawBuf<i32>::zeroed(2), b: RawBuf<f32>::filled(1, 2.5) }
    println(h.b[0])
}
";
    assert_stats_clean("stats_struct", struct_fields, "2.5\n");

    let option_result = "\
fn maybe(flag: bool): RawBuf<i32>? {
    if flag {
        return Some(RawBuf<i32>::filled(2, 5))
    }
    None
}
fn main() {
    match maybe(true) {
        Some(x) => println(x[1]),
        None => println(0),
    }
    let y = maybe(false)
    println(y.is_none())
}
";
    assert_stats_clean("stats_option", option_result, "5\ntrue\n");
}

#[test]
fn panic_unwind_releases_rawbuf() {
    // 局部量、形参、struct 字段、嵌套块、match 绑定在 panic 展开时都要释放。
    let src = "\
struct Holder {
    a: RawBuf<i32>,
    b: RawBuf<f32>,
}
fn with_param(p: RawBuf<f32>) {
    let local = RawBuf<i32>::zeroed(2)
    println(local.len())
    panic(\"boom\")
}
fn main() {
    let h = Holder { a: RawBuf<i32>::filled(1, 1), b: RawBuf<f32>::filled(2, 2.0) }
    let opt: RawBuf<i32>? = Some(RawBuf<i32>::filled(1, 3))
    match opt {
        Some(x) => {
            println(x[0])
            let param = RawBuf<f32>::filled(1, 4.0)
            with_param(param)
        }
        None => println(0),
    }
    println(h.b[0])
}
";
    let out = run_src("panic_unwind", src, true);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert_eq!(
        out.status.code(),
        Some(101),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(stdout, "3\n2\n", "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        stderr.contains("panic: boom"),
        "缺少 panic 信息\nstderr:\n{stderr}"
    );
    let line = stderr
        .lines()
        .find(|l| l.starts_with("rawbuf: allocs="))
        .unwrap_or_else(|| panic!("未看到 rawbuf 统计行\nstderr:\n{stderr}"));
    let nums: Vec<i64> = line
        .split_whitespace()
        .filter_map(|p| p.split('=').nth(1))
        .filter_map(|v| v.parse().ok())
        .collect();
    assert_eq!(nums.len(), 3, "统计行格式异常: {line}");
    assert!(nums[0] >= 5, "期望至少 5 次分配: {line}");
    assert_eq!(nums[0], nums[1], "panic 展开泄漏: {line}");
    assert_eq!(nums[2], 0, "panic 展开泄漏: {line}");
}

#[test]
fn gc_pressure_keeps_data() {
    let src = "\
fn main() {
    let mut b = RawBuf<i64>::zeroed(128)
    for i in 0..128 {
        b[i] = (i as i64) * 1000000007
    }
    let mut junk: Vec<Vec<i32>> = Vec::new()
    for j in 0..3000 {
        let mut v: Vec<i32> = Vec::new()
        for k in 0..32 {
            v.push(j + k)
        }
        junk.push(v)
    }
    let mut ok = true
    for i in 0..128 {
        if b[i] != (i as i64) * 1000000007 {
            ok = false
        }
    }
    println(ok)
    println(b[127])
    println(junk.len())
}
";
    assert_stats_clean(
        "gc_pressure",
        src,
        &format!("true\n{}\n3000\n", 127i64 * 1000000007),
    );
}

#[test]
fn free_is_idempotent_and_reusable() {
    let src = "\
fn main() {
    let mut b = RawBuf<f32>::filled(2, 1.0)
    let cap0 = b.capacity()
    b.clear()
    println(b.capacity() == cap0)
    b.free()
    b.free()
    println(b.len())
    println(b.capacity())
    b.push(3.5)
    println(b[0])
    b.free()
}
";
    assert_stats_clean("free_idempotent", src, "true\n0\n0\n3.5\n");
}

#[test]
fn element_types_work() {
    let src = "\
fn main() {
    let a = RawBuf<u8>::filled(2, 200)
    let b = RawBuf<i16>::filled(1, 1234)
    let c = RawBuf<i64>::filled(1, 5000000000)
    let d = RawBuf<isize>::filled(1, 7)
    let e = RawBuf<u16>::filled(1, 60000)
    let f = RawBuf<u32>::filled(1, 4000000000)
    let g = RawBuf<u64>::filled(1, 9000000000)
    let h = RawBuf<usize>::filled(1, 5)
    let i = RawBuf<f32>::filled(1, 1.5)
    let j = RawBuf<f64>::filled(1, 2.5)
    let k = RawBuf<bool>::filled(1, true)
    let l = RawBuf<char>::filled(1, 'z')
    let m = RawBuf<i8>::filled(1, -3)
    println(a[1])
    println(b[0])
    println(c[0])
    println(d[0])
    println(e[0])
    println(f[0])
    println(g[0])
    println(h[0])
    println(i[0])
    println(j[0])
    println(k[0])
    println(l[0])
    println(m[0])
}
";
    assert_stats_clean(
        "element_types",
        src,
        "200\n1234\n5000000000\n7\n60000\n4000000000\n9000000000\n5\n1.5\n2.5\ntrue\nz\n-3\n",
    );
}
