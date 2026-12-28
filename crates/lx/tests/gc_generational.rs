//! GC 阶段 3 非移动分代回归（设计稿 §3 阶段 3）。
//!
//! 验证三件事：
//! 1. 写屏障生效：老对象字段 / 数组元素 / Vec 元素 / Map 值 / 闭包捕获单元 /
//!    async 状态机 env 与 future 结果槽在写入新生代对象后，经多轮 minor 不被误收；
//! 2. minor/major 统计口径：压低 `LX_GC_NURSERY` 时 minor 触发且 promoted > 0、
//!    major 为 0；只靠 `LX_GC_THRESHOLD` 时走 major；
//! 3. 极低阈值（`LX_GC_NURSERY=4096`）下普通程序不死循环、语义不变。

use std::path::PathBuf;
use std::process::Command;

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lx-gc-gen-{tag}-{}", std::process::id()));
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

const WB_PROGRAM: &str = "\
struct Holder {
    s: str,
    arr: [str; 2],
    v: Vec<str>,
    m: Map<str, str>,
    n: i64,
}
fn make(n: i64): str {
    return \"x\".repeat(n)
}
fn churn(k: i64) {
    let mut i = 0_i64
    while i < k {
        let t = make(2000)
        if t.len() < 0 { println(\"no\") }
        i = i + 1
    }
}
async fn work(): str {
    let a = make(300)
    return a
}
fn closure_test() {
    let mut c = make(100)
    let f = () => c.len()
    churn(60)
    c = make(900)
    churn(60)
    println(f())
}
async fn main() {
    let mut h = Holder { s: make(100), arr: [make(100), make(100)], v: Vec::new(), m: Map::new(), n: 0 }
    h.v.push(make(100))
    h.m.insert(\"k0\", make(100))
    churn(60)
    // 此时 h 及其缓冲区、Map 表、捕获单元都已晋升老年代，往老槽位写新生代对象
    h.s = make(300)
    h.arr[1] = make(400)
    h.v.push(make(500))
    h.v[0] = make(600)
    h.m.insert(\"k1\", make(700))
    h.m.insert(\"k0\", make(800))
    let fut = work()
    churn(60)
    let got = fut.await
    churn(60)
    println(h.s.len())
    println(h.arr[0].len())
    println(h.arr[1].len())
    println(h.v[0].len())
    println(h.v[1].len())
    println(h.m[\"k0\"].len())
    println(h.m[\"k1\"].len())
    closure_test()
    println(got.len())
    println(h.n)
}
";

#[test]
fn write_barrier_keeps_young_alive() {
    let dir = temp_dir("wb");
    let p = dir.join("wb.lx");
    std::fs::write(&p, WB_PROGRAM).expect("写临时文件失败");
    let envs = [
        ("LX_GC_NURSERY", "4096"),
        ("LX_GC_THRESHOLD", "100000000"),
        ("LX_GC_STATS", "1"),
    ];
    let (ok, stdout, stderr) = run_entry(&p, &envs);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout, "300\n100\n400\n600\n500\n800\n700\n900\n300\n0\n",
        "写屏障未保住老对象里的新生代引用\nstderr:\n{stderr}"
    );
    assert!(stat(&stderr, "minor") > 0, "应触发 minor：\n{stderr}");
    assert_eq!(
        stat(&stderr, "major"),
        0,
        "阈值抬高后不应触发 major：\n{stderr}"
    );
    assert!(stat(&stderr, "promoted") > 0, "应有新生代晋升：\n{stderr}");
}

#[test]
fn minor_and_major_stats() {
    let dir = temp_dir("stats");
    let p = dir.join("stats.lx");
    std::fs::write(
        &p,
        "fn make(n: i64): str {\n\
    return \"x\".repeat(n)\n\
}\n\
fn main() {\n\
    let keep = make(100)\n\
    let mut i = 0_i64\n\
    while i < 80 {\n\
        let t = make(3000)\n\
        if t.len() < 0 { println(\"no\") }\n\
        i = i + 1\n\
    }\n\
    println(keep.len())\n\
}\n",
    )
    .expect("写临时文件失败");
    let (ok_m, out_m, err_m) = run_entry(
        &p,
        &[
            ("LX_GC_NURSERY", "4096"),
            ("LX_GC_THRESHOLD", "100000000"),
            ("LX_GC_STATS", "1"),
        ],
    );
    let (ok_j, out_j, err_j) = run_entry(
        &p,
        &[
            ("LX_GC_NURSERY", "100000000"),
            ("LX_GC_THRESHOLD", "4096"),
            ("LX_GC_STATS", "1"),
        ],
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok_m, "minor 场景失败\nstdout:\n{out_m}\nstderr:\n{err_m}");
    assert!(ok_j, "major 场景失败\nstdout:\n{out_j}\nstderr:\n{err_j}");
    assert_eq!(out_m, "100\n");
    assert_eq!(out_j, "100\n");
    let minor_m = stat(&err_m, "minor");
    let major_m = stat(&err_m, "major");
    let promoted = stat(&err_m, "promoted");
    assert!(minor_m > 0, "应触发 minor：\n{err_m}");
    assert_eq!(major_m, 0, "压低 nursery 后不应触发 major：\n{err_m}");
    assert!(promoted > 0, "应有晋升：\n{err_m}");
    let _ = stat(&err_m, "minor_ns");
    let _ = stat(&err_m, "major_ns");
    let minor_j = stat(&err_j, "minor");
    let major_j = stat(&err_j, "major");
    assert_eq!(minor_j, 0, "不设 nursery 时不应触发 minor：\n{err_j}");
    assert!(major_j > 0, "应触发 major：\n{err_j}");
}

#[test]
fn tiny_threshold_terminates_and_preserves_semantics() {
    let dir = temp_dir("tiny");
    let p = dir.join("tiny.lx");
    std::fs::write(
        &p,
        "struct Pair {\n\
    s: str,\n\
    n: i64,\n\
}\n\
fn make(n: i64): str {\n\
    return \"x\".repeat(n)\n\
}\n\
fn main() {\n\
    let mut bad = 0_i64\n\
    let mut i = 0_i64\n\
    while i < 30 {\n\
        let a = make(1000)\n\
        let la = a.len()\n\
        let b = make(1000)\n\
        let lb = b.len()\n\
        if la + lb != 2000 { bad += 1 }\n\
        let p = Pair { s: a, n: 1 }\n\
        let q = p\n\
        if q.s.len() != 1000 { bad += 1 }\n\
        let c = make(500)\n\
        let f = () => c.len()\n\
        let cl = c.len()\n\
        let fl = f()\n\
        if cl != 500 || fl != 500 { bad += 1 }\n\
        i = i + 1\n\
    }\n\
    println(bad)\n\
}\n",
    )
    .expect("写临时文件失败");
    let (ok, stdout, stderr) = run_entry(
        &p,
        &[
            ("LX_GC_NURSERY", "4096"),
            ("LX_GC_THRESHOLD", "4096"),
            ("LX_GC_STATS", "1"),
        ],
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "极低阈值运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "0\n", "stderr:\n{stderr}");
    assert!(stat(&stderr, "minor") > 0, "应触发 minor：\n{stderr}");
    assert!(stat(&stderr, "major") > 0, "应触发 major：\n{stderr}");
}

#[test]
fn call_arg_block_temp_is_rooted_during_sibling_gc() {
    // 回归：`combine({ 块值 }, alloc_arg())` 中，块表达式交出的结构体在块内
    // `lx_gc_scope_pop()` 之后只存在于 C 临时量里；后一个实参分配内存触发 GC
    // 时若实参未登记根，其 `kids` 缓冲区会被回收，调用后读出损坏的 children 链。
    // 现代码生成会把多实参调用逐项落临时量并 `lx_gc_push` 保活到调用返回。
    let dir = temp_dir("callarg");
    let p = dir.join("callarg.lx");
    std::fs::write(
        &p,
        r#"struct Node {
    kids: Vec<Node>,
    tag: str,
}

fn make(n: i32, tag: str): Node {
    let mut k: Vec<Node> = Vec::new()
    if n > 0 {
        k.push(make(n - 1, tag))
    }
    return Node { kids: k, tag: tag }
}

fn alloc_arg(): Node {
    let mut v: Vec<str> = Vec::new()
    let mut i = 0
    while i < 80 {
        v.push("padding-string-0123456789-" + to_string(i))
        i = i + 1
    }
    return make(2, "second-" + to_string(v.len() as i64))
}

fn combine(a: Node, b: Node): Node {
    return a
}

fn depth(n: &Node): i32 {
    let mut i = 0usize
    while i < n.kids.len() {
        if n.kids.len() > 3usize {
            return 999
        }
        return 1 + depth(&n.kids[i])
    }
    return 0
}

fn main() {
    let mut i = 0
    while i < 300 {
        let r = combine({
            let mut k: Vec<Node> = Vec::new()
            k.push(make(1, "inner"))
            Node { kids: k, tag: "block" }
        }, alloc_arg())
        if depth(&r) != 2 {
            panic("call arg temp collected")
        }
        i = i + 1
    }
    println("ok")
}
"#,
    )
    .expect("写临时文件失败");
    let (ok, stdout, stderr) = run_entry(
        &p,
        &[("LX_GC_NURSERY", "16384"), ("LX_GC_THRESHOLD", "131072")],
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "ok\n", "stderr:\n{stderr}");
}
