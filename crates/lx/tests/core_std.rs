//! 预置标准库 `core`（`core/str.lx`）的端到端回归：
//! 编译器把 core 内嵌进每个程序，`impl str` 覆盖内建方法，这里比对实际输出。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn core_str_methods_match_expectation() {
    let entry = repo_root().join("tests/core/str_core.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    // Windows 的 println 输出 CRLF，比较前统一成 LF
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
[a]
[a]
[]
[]
5
5
2
0
-1
true
false
true
true
true
false
2
0
4
[ba]
[abc]
[a | b | c]
[ababab]
[]
[]
4
0
1
0
1
4
1
0
1
a
1
3
[abc]
0
0
[body]
[body]
[none]
[none]
3
3
-1
true
false
3
3
3
97
195
169
true
false
false
ABC
abc 中文
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// core/vec.lx：`impl Vec<T>` 的只读组合子（泛型目标 impl，S5）
#[test]
fn core_vec_methods_match_expectation() {
    let entry = repo_root().join("tests/core/vec_core.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
7
8
1
-1
true
false
1
2
-1
-1
-1
a
true
2
1
1
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// core/vec.lx：会改内容的方法（reverse/insert/remove/truncate/retain）
/// 只靠切片 swap 重排字节，元素不需要 Copy/Ord，str 和 struct 元素同样可用
#[test]
fn core_vec_mutating_methods_match_expectation() {
    let entry = repo_root().join("tests/core/vec_mut.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
0
4
3
2
1
3
2
1
1
2
3
9
3
4
5
5
6
24
1
4
2
4
3
3
2
2
1
5
2
2
2
2
0
3
0
2
4
0
2
8
c
b
x
4
a
b
?
1
2
3
1
3
1
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// core/vec.lx：swap / extend / dedup 与 `Vec<str>::join`
#[test]
fn core_vec_swap_extend_dedup_join_match_expectation() {
    let entry = repo_root().join("tests/core/vec_more.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
3
1
2
3
3
5
7
8
5
5
3
4
1
2
3
4
2
1
5
1
0
2
b
a
a-b-c
abc
a | b | c
0

solo
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// core/char.lx：ASCII 判定、大小写转换、数字值
#[test]
fn core_char_methods_match_expectation() {
    let entry = repo_root().join("tests/core/char_core.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
true
true
true
false
true
true
true
false
true
false
true
true
false
A
a
5
0
9
15
16
99
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// core/map.lx：`impl Map<K,V>` 的判定组合子与就地改写（`&mut self` 走指针接收者）
#[test]
fn core_map_methods_match_expectation() {
    let entry = repo_root().join("tests/core/map_core.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
6
true
false
true
false
2
0
2
false
3
0
true
3
20
3
1
true
1
1
1
false
false
true
0
0
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// 内建容器 impl 的 `&mut self` 必须作用在调用方句柄上（Vec/Map 各一）
#[test]
fn container_mut_receiver_writes_through() {
    let entry = repo_root().join("tests/core/mut_receiver.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    // 按值传接收者时第一行会是 1、第三行会是 1（写入落在句柄副本上）
    let want = "3\n1\n2\n2\n1\n";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `fn` 能协变成 `fn mut`（不改捕获的闭包可以传给 `fn mut` 形参），
/// 反向必须仍然拒绝：`fn mut` 有独占要求，当 `fn` 传等于把同一份捕获环境
/// 变成两个可变别名。
#[test]
fn fn_covariance_into_fn_mut_only() {
    let dir = std::env::temp_dir().join(format!("lx-fnmut-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("建临时目录失败");

    // 正向：非捕获闭包（`fn`）传给 `mut f: fn mut(i32): i32`
    let ok = dir.join("ok.lx");
    std::fs::write(
        &ok,
        "fn twice(mut f: fn mut(i32): i32): i32 {\n    f(1) + f(2)\n}\n\nfn main() {\n    println(twice((x) => x * 2))\n}\n",
    )
    .expect("写 ok.lx 失败");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&ok)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "stdout:\n{stdout}");
    assert_eq!(stdout, "6\n");

    // 反向：改捕获的闭包（`fn mut`）传给 `fn(i32): i32`
    let bad = dir.join("bad.lx");
    std::fs::write(
        &bad,
        "fn pure(f: fn(i32): i32): i32 {\n    f(1)\n}\n\nfn main() {\n    let mut base = 10\n    println(pure((x) => { base = base + x; base }))\n}\n",
    )
    .expect("写 bad.lx 失败");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&bad)
        .output()
        .expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "应当报错；stderr:\n{stderr}");
    assert!(stderr.contains("LX0211"), "期望 LX0211；stderr:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `core` 是保留命名空间：用户自己定义同名模块应在加载阶段被挡住
#[test]
fn user_core_module_is_rejected() {
    let dir = std::env::temp_dir().join(format!("lx-core-reserved-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("core")).expect("建临时目录失败");
    let main = dir.join("main.lx");
    std::fs::write(&main, "fn main() { println(@core::mine::f()) }\n").expect("写 main.lx 失败");
    std::fs::write(dir.join("core/mine.lx"), "pub fn f(): i32 { 1 }\n")
        .expect("写 core/mine.lx 失败");

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&main)
        .output()
        .expect("启动 lx 失败");

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "应当报错；stderr:\n{stderr}");
    assert!(stderr.contains("LX0295"), "期望 LX0295；stderr:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}
