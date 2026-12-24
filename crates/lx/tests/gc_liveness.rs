//! GC 根活跃性收窄回归（设计稿 §3 阶段 2）。
//!
//! 编译期块级活跃性分析会在局部量最后一次使用之后提前摘根；这里验证两件事：
//! 1. 长循环里临时大对象的驻留峰值确实下降（`LX_GC_STATS` 的 `peak`）；
//! 2. 提前摘根不会破坏捕获、defer、结构体复制、遮蔽、嵌套块与循环控制流语义。

use std::path::PathBuf;
use std::process::Command;

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lx-gc-liveness-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("建临时目录失败");
    d
}

fn run_entry(entry: &PathBuf, envs: &[(&str, &str)]) -> (bool, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.arg("run").arg(entry);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("启动 lx 失败");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn stat(stderr: &str, key: &str) -> u64 {
    let line = stderr
        .lines()
        .find(|l| l.starts_with("lx gc:"))
        .unwrap_or_else(|| panic!("stderr 里没有 GC 统计行：\n{stderr}"));
    let prefix = format!("{key}=");
    line.split_whitespace()
        .find_map(|tok| tok.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("GC 统计行缺少 {key}：{line}"))
        .parse()
        .unwrap_or_else(|_| panic!("GC 统计 {key} 不是整数：{line}"))
}

#[test]
fn root_liveness_narrows_peak() {
    let dir = temp_dir("peak");
    let narrow = dir.join("narrow.lx");
    let wide = dir.join("wide.lx");
    let make = "fn make(n: i64): str {\n\
    return \"x\".repeat(n)\n\
}\n";
    std::fs::write(
        &narrow,
        format!(
            "{make}fn main() {{\n\
    let mut i = 0_i64\n\
    while i < 21 {{\n\
        let a = make(1_000_000)\n\
        let la = a.len()\n\
        let b = make(1_000_000)\n\
        let lb = b.len()\n\
        if la + lb < 0 {{ println(\"no\") }}\n\
        i = i + 1\n\
    }}\n\
    println(\"done\")\n\
}}\n"
        ),
    )
    .expect("写临时文件失败");
    std::fs::write(
        &wide,
        format!(
            "{make}fn main() {{\n\
    let mut i = 0_i64\n\
    while i < 21 {{\n\
        let a = make(1_000_000)\n\
        let b = make(1_000_000)\n\
        let lb = b.len()\n\
        let la = a.len()\n\
        if la + lb < 0 {{ println(\"no\") }}\n\
        i = i + 1\n\
    }}\n\
    println(\"done\")\n\
}}\n"
        ),
    )
    .expect("写临时文件失败");
    let envs = [("LX_GC_THRESHOLD", "1500000"), ("LX_GC_STATS", "1")];
    let (ok_n, out_n, err_n) = run_entry(&narrow, &envs);
    let (ok_w, out_w, err_w) = run_entry(&wide, &envs);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok_n, "narrow 运行失败\nstdout:\n{out_n}\nstderr:\n{err_n}");
    assert!(ok_w, "wide 运行失败\nstdout:\n{out_w}\nstderr:\n{err_w}");
    assert_eq!(out_n, "done\n");
    assert_eq!(out_w, "done\n");
    let peak_n = stat(&err_n, "peak");
    let peak_w = stat(&err_w, "peak");
    assert!(
        peak_n * 2 <= peak_w,
        "提前摘根未把峰值压到约一半：narrow peak={peak_n}, wide peak={peak_w}\n\
         narrow: {err_n}\nwide: {err_w}"
    );
}

#[test]
fn root_liveness_preserves_semantics() {
    let dir = temp_dir("semantics");
    let p = dir.join("s.lx");
    std::fs::write(
        &p,
        "struct Pair {\n\
    s: str,\n\
    n: i64,\n\
}\n\
fn make(n: i64): str {\n\
    return \"x\".repeat(n)\n\
}\n\
fn with_defer(n: i64): usize {\n\
    let d = make(n)\n\
    let dl = d.len()\n\
    defer println(d.len())\n\
    return dl\n\
}\n\
fn main() {\n\
    let mut bad = 0_i64\n\
    let mut i = 0_i64\n\
    while i < 10 {\n\
        let a = make(1000)\n\
        let la = a.len()\n\
        let b = make(1000)\n\
        let lb = b.len()\n\
        if la + lb != 2000 { bad += 1 }\n\
        let p = Pair { s: a, n: 1 }\n\
        let pa = p.s.len()\n\
        let q = p\n\
        let qa = q.s.len()\n\
        if pa != 1000 || qa != 1000 { bad += 1 }\n\
        let c = make(500)\n\
        let f = () => c.len()\n\
        let cl = c.len()\n\
        let fl = f()\n\
        if cl != 500 || fl != 500 { bad += 1 }\n\
        if with_defer(300) != 300 { bad += 1 }\n\
        let x = make(200)\n\
        let xl = x.len()\n\
        let x = make(400)\n\
        let xl2 = x.len()\n\
        if xl != 200 || xl2 != 400 { bad += 1 }\n\
        let y = make(600)\n\
        if i >= 0 {\n\
            let yl = y.len()\n\
            if yl != 600 { bad += 1 }\n\
        }\n\
        let yl2 = y.len()\n\
        if yl2 != 600 { bad += 1 }\n\
        let mut k = 0_i64\n\
        while k < 3 {\n\
            let z = make(100)\n\
            let zl = z.len()\n\
            k += 1\n\
            if k == 2 { continue }\n\
            if zl != 100 { bad += 1 }\n\
            if k == 3 { break }\n\
        }\n\
        i = i + 1\n\
    }\n\
    println(bad)\n\
}\n",
    )
    .expect("写临时文件失败");
    let (ok, stdout, stderr) = run_entry(&p, &[("LX_GC_THRESHOLD", "1")]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "stderr:\n{stderr}");
    let mut lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.pop(), Some("0"), "stdout:\n{stdout}");
    assert_eq!(lines.len(), 10, "defer 应执行 10 次：\n{stdout}");
    assert!(lines.iter().all(|l| *l == "300"), "stdout:\n{stdout}");
}
