//! 全局存储（顶层 `let` / `let mut`）的端到端回归。
//!
//! 用例主体在 `tests/core/global_storage.lx`，这里补诊断、多线程、GC 根与
//! `lx test` 隔离等 Rust 侧断言；`--split` 也跑同一份用例，确认全局定义只在
//! `*entry` 单元出现一次且各单元能链接到 accessor。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lx-globals-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("建临时目录失败");
    d
}

fn run_entry(entry: &PathBuf, extra: &[&str], envs: &[(&str, &str)]) -> (bool, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.arg("run");
    cmd.args(extra);
    cmd.arg(entry);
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

const CORE_WANT: &str = "\
3
2
1
2
2
b
9
8
8
2
40
bye
20
";

#[test]
fn global_storage_matches_expectation() {
    let entry = repo_root().join("tests/core/global_storage.lx");
    let (ok, stdout, stderr) = run_entry(&entry, &[], &[]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, CORE_WANT);
}

#[test]
fn global_storage_example_matches_in_single_and_split_modes() {
    let entry = repo_root().join("examples/memory/global_storage.lx");
    let want = "\
10
11
1
2
12
2
b
50
10
99
3
3
30
";
    let (ok, stdout, stderr) = run_entry(&entry, &[], &[]);
    assert!(ok, "单单元失败 stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, want, "单单元输出");

    let (ok, stdout, stderr) = run_entry(&entry, &["--split"], &[]);
    assert!(ok, "split 失败 stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, want, "split 输出");
}

#[test]
fn global_storage_diagnostics() {
    let dir = temp_dir("diag");
    let cases: &[(&str, &str, &str)] = &[
        (
            "immut_assign",
            "let X: i32 = 1\nfn main() { X = 2 }\n",
            "LX0204",
        ),
        (
            "immut_refmut",
            "let X: i32 = 1\nfn main() { let r = &mut X }\n",
            "LX0204",
        ),
        (
            "immut_method",
            "struct B { n: i32 }\nimpl B { fn inc(&mut self) { self.n += 1 } }\nlet B0: B = B { n: 1 }\nfn main() { B0.inc() }\n",
            "LX0204",
        ),
        (
            "move_noncopy",
            "let V: Vec<i32> = Vec::new()\nfn main() { let w = V }\n",
            "LX0374",
        ),
        (
            "init_cycle",
            "let A: i32 = B\nlet B: i32 = A\nfn main() { println(A) }\n",
            "LX0373",
        ),
        (
            "ref_ty",
            "let X: i32 = 1\nlet G: &i32 = &X\nfn main() { println(*G) }\n",
            "LX0372",
        ),
        (
            "slice_ty",
            "let s: str = \"abc\"\nlet G: [i32] = s\nfn main() {}\n",
            "LX0372",
        ),
    ];
    for (tag, src, code) in cases {
        let p = dir.join(format!("{tag}.lx"));
        std::fs::write(&p, src).expect("写临时文件失败");
        let out = Command::new(env!("CARGO_BIN_EXE_lx"))
            .arg("check")
            .arg(&p)
            .output()
            .expect("启动 lx 失败");
        let all = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!out.status.success(), "[{tag}] 应失败：{all}");
        assert!(all.contains(code), "[{tag}] 应报 {code}：{all}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn immutable_global_readable_across_threads() {
    let dir = temp_dir("thr-ok");
    let p = dir.join("t.lx");
    std::fs::write(
        &p,
        "let X: i32 = 7\nfn main() {\n    let h = spawn_thread { println(X); X + 1 }\n    println(h.await)\n}\n",
    )
    .expect("写临时文件失败");
    let (ok, stdout, stderr) = run_entry(&p, &[], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "stderr:\n{stderr}");
    assert_eq!(stdout, "7\n8\n");
}

#[test]
fn mutable_global_rejected_from_other_thread() {
    let dir = temp_dir("thr-bad");
    let p = dir.join("t.lx");
    std::fs::write(
        &p,
        "let mut Y: i32 = 1\nfn main() {\n    let h = spawn_thread { Y += 1; 1 }\n    println(h.await)\n}\n",
    )
    .expect("写临时文件失败");
    let (ok, _stdout, stderr) = run_entry(&p, &[], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!ok, "跨线程写可变全局应 panic");
    assert!(
        stderr.contains("可变全局变量") && stderr.contains("初始化它的线程"),
        "stderr:\n{stderr}"
    );
}

#[test]
fn gc_roots_keep_global_values_alive() {
    let dir = temp_dir("gc");
    let p = dir.join("g.lx");
    std::fs::write(
        &p,
        "let mut S: str = \"hello\"\nlet mut V: Vec<str> = Vec::new()\nlet mut GOT: str = \"\"\nfn main() {\n    V.push(\"world\")\n    let mut i = 0\n    while i < 5000 {\n        let t = \"x\" + to_string(i)\n        if i % 1000 == 0 { GOT = t }\n        i += 1\n    }\n    println(S)\n    println(V[0])\n    println(GOT.len() > 0)\n}\n",
    )
    .expect("写临时文件失败");
    let (ok, stdout, stderr) = run_entry(&p, &[], &[("LX_GC_THRESHOLD", "1")]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "stderr:\n{stderr}");
    assert_eq!(stdout, "hello\nworld\ntrue\n");
}

#[test]
fn vec_push_roots_temporary_value_across_gc() {
    let dir = temp_dir("push-gc");
    let p = dir.join("p.lx");
    std::fs::write(
        &p,
        "fn make(i: i64): str {\n    return \"packages/linc/item_\" + to_string(i) + \".lx\"\n}\nfn main() {\n    let mut v: Vec<str> = Vec::new()\n    let mut i: i64 = 0\n    while i < 200 {\n        v.push(make(i))\n        i += 1\n    }\n    let mut bad: i64 = 0\n    let mut j: usize = 0\n    while j < v.len() {\n        let s = v[j]\n        if !s.starts_with(\"packages/linc/item_\") || !s.ends_with(\".lx\") { bad += 1 }\n        j += 1\n    }\n    println(bad)\n}\n",
    )
    .expect("写临时文件失败");
    let (ok, stdout, stderr) = run_entry(&p, &[], &[("LX_GC_THRESHOLD", "1")]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "stderr:\n{stderr}");
    assert_eq!(stdout, "0\n");
}

#[test]
fn returned_temporaries_survive_gc_in_struct_literals_and_call_args() {
    // 回归：函数返回的 str/Vec 在返回时弹出函数作用域根栈，调用方把它暂存在
    // 结构体字面量或实参位置时若随后的字段/实参求值触发 GC，旧值会被误回收。
    // 修复后返回临时量会重新保活到调用方作用域（lx_gc_set_ret / scope_pop）。
    let dir = temp_dir("ret-keep-gc");
    let p = dir.join("p.lx");
    std::fs::write(
        &p,
        "struct Pair { name: str, data: Vec<u8> }\n\
fn mk_name(i: i64): str {\n    return \"keep_\" + to_string(i)\n}\n\
fn big(): Vec<u8> {\n    return Vec::filled(20000usize, 7u8)\n}\n\
fn check(name: str, data: Vec<u8>, i: i64): i64 {\n    let mut bad: i64 = 0\n    if !name.starts_with(\"keep_\") || name != \"keep_\" + to_string(i) { bad += 1 }\n    if data.len() != 20000usize { bad += 1 }\n    return bad\n}\n\
fn main() {\n    let mut bad: i64 = 0\n    let mut i: i64 = 0\n    while i < 20 {\n        let p = Pair { name: mk_name(i), data: big() }\n        if !p.name.starts_with(\"keep_\") || p.name != \"keep_\" + to_string(i) { bad += 1 }\n        if p.data.len() != 20000usize { bad += 1 }\n        bad += check(mk_name(i), big(), i)\n        i += 1\n    }\n    println(bad)\n}\n",
    )
    .expect("写临时文件失败");
    let (ok, stdout, stderr) = run_entry(&p, &[], &[("LX_GC_THRESHOLD", "5000")]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "stderr:\n{stderr}");
    assert_eq!(stdout, "0\n");
}

#[test]
fn lx_test_isolates_globals_per_test_process() {
    let dir = temp_dir("test");
    let p = dir.join("g.lx");
    std::fs::write(
        &p,
        "let mut N: i32 = 0\n#[test]\nfn t1() {\n    N += 1\n    assert_eq(N, 1)\n}\n#[test]\nfn t2() {\n    N += 1\n    assert_eq(N, 1)\n}\n",
    )
    .expect("写临时文件失败");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("test")
        .arg(&p)
        .output()
        .expect("启动 lx test 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("2 passed"), "stdout:\n{stdout}");
}
