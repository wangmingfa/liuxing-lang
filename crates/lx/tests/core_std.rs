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
3
|a|
2
4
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
4
流
星
✨
a
2
3
3
x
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
0
3
2
4
6
0
2
2
1
3
20
3
40
30
-9
3
30
7
8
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

/// core/vec.lx：`impl<T: Ord> Vec<T>` 的 sort 与 sort_by
#[test]
fn core_vec_sort_matches_expectation() {
    let entry = repo_root().join("tests/core/vec_sort.lx");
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
5
-1
-1
2
3
10
-0.5
2.5
apple
fig
pear
a
z
0
7
1
3
2
1
2
10
20
30
30
10
2
4
1
3
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// 界限机制本身：impl 头上的 `T: Ord` 决定方法体能否比大小，
/// 调用点再按接收者实参校验；两条路径都必须是硬错误。
#[test]
fn impl_generic_bounds_are_checked() {
    let dir = std::env::temp_dir().join(format!("lx-implbounds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("建临时目录失败");

    // 正向：写了 `impl<T: Ord>` 才能比大小
    let ok = dir.join("ok.lx");
    std::fs::write(
        &ok,
        "struct P { x: i32 }\n\nimpl<T: Ord> Vec<T> {\n    fn count_bigger_than_first(&self): usize {\n        let n = self.len() as i64\n        let mut c: usize = 0\n        let mut i: i64 = 1\n        while i < n {\n            if self[i] > self[0] {\n                c = c + 1\n            }\n            i = i + 1\n        }\n        return c\n    }\n}\n\nfn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(3)\n    v.push(9)\n    v.push(4)\n    println(v.count_bigger_than_first())\n}\n",
    )
    .expect("写 ok.lx 失败");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&ok)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "2\n");

    // 反向一：没写界限就比大小 → LX0221
    let bad1 = dir.join("bad1.lx");
    std::fs::write(
        &bad1,
        "impl Vec<T> {\n    fn biggest(&self): T {\n        let mut best = self[0]\n        if self[1] > best {\n            best = self[1]\n        }\n        return best\n    }\n}\n\nfn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    v.push(2)\n    println(v.biggest())\n}\n",
    )
    .expect("写 bad1.lx 失败");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&bad1)
        .output()
        .expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "应当报错；stderr:\n{stderr}");
    assert!(stderr.contains("LX0221"), "期望 LX0221；stderr:\n{stderr}");
    assert!(
        stderr.contains("T: Ord"),
        "诊断里应提示补 `T: Ord`；stderr:\n{stderr}"
    );

    // 反向二：元素类型不满足 Ord（结构体）→ 调用点 LX0249
    let bad2 = dir.join("bad2.lx");
    std::fs::write(
        &bad2,
        "struct P { x: i32 }\n\nimpl<T: Ord> Vec<T> {\n    fn sort(&mut self) {\n        let n = self.len() as i64\n        let mut i: i64 = 1\n        while i < n {\n            let mut j: i64 = i\n            while j > 0 {\n                let bigger = self[j - 1] > self[j]\n                if !bigger {\n                    break\n                }\n                self.swap((j - 1) as usize, j as usize)\n                j = j - 1\n            }\n            i = i + 1\n        }\n    }\n}\n\nfn main() {\n    let mut ps: Vec<P> = Vec::new()\n    ps.push(P { x: 2 })\n    ps.sort()\n}\n",
    )
    .expect("写 bad2.lx 失败");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&bad2)
        .output()
        .expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "应当报错；stderr:\n{stderr}");
    assert!(stderr.contains("LX0249"), "期望 LX0249；stderr:\n{stderr}");

    // 反向三：数组/元组落成 C 结构体，`<` 不能放行（Ord 只覆盖标量与 str）
    let bad3 = dir.join("bad3.lx");
    std::fs::write(
        &bad3,
        "fn main() {\n    let a = [1, 2]\n    let b = [2, 3]\n    println(a < b)\n}\n",
    )
    .expect("写 bad3.lx 失败");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&bad3)
        .output()
        .expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "应当报错；stderr:\n{stderr}");
    assert!(stderr.contains("LX0221"), "期望 LX0221；stderr:\n{stderr}");

    let _ = std::fs::remove_dir_all(&dir);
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
99
99
99
15
99
7
99
1
99
35
99
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `char` 是 32 位码点、`s[i]` 是 u8 字节、`chars()` 返回 `Vec<char>`、
/// `to_bytes()` 返回 `Vec<u8>`、`b'x'` 是 u8 字面量：同一轮口径改动一起钉住
#[test]
fn core_unicode_str_expectation() {
    let entry = repo_root().join("tests/core/unicode_str.lx");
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
中
20013
65
10024
中
💩
true
A
228
97
10
9
39
92
255
9
5
9
3
0
0
228
184
173
98
3
中
文
✨
10024
3
228
228
true
abc
4
true
中
文
abc
true
false
false
中!
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `m[k]` 下标读 `Map`：下标是键、取出来的是值（按值拷出）。整数 / str / char /
/// bool 键；值是标量 / str / struct；下标值直接参与运算与方法调用；`&Map` 接收者。
#[test]
fn map_subscript_matches_expectation() {
    let entry = repo_root().join("tests/core/map_subscript.lx");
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
10
20
15
hello
5
9
1
70
10
3
30
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `m[k]` 键不存在：走语言的 panic 通道（跑完 `defer`/`drop`，退出码 101），
/// 消息里指路 `get` / `get_or` 两条正路。
#[test]
fn map_subscript_missing_key_panics() {
    let entry = repo_root().join("tests/core/map_subscript_missing.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    assert_eq!(
        out.status.code(),
        Some(101),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains("map 下标：键不存在"),
        "panic 消息没指路 `get` / `get_or`：\n{stderr}"
    );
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

/// 用户声明 `fn f` 不能污染 `@core` 里同名的闭包参数（名字遮蔽）
#[test]
fn user_fn_named_f_does_not_shadow_core_closure_params() {
    let entry = repo_root().join("tests/core/fn_shadow.lx");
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
1
3
1
2
false
true
1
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

/// `impl Ord for P {}`：codegen 按字段声明顺序生成字典序比较，`Vec<P>::sort` 可用
#[test]
fn core_vec_ord_struct_matches_expectation() {
    let entry = repo_root().join("tests/core/vec_ord_struct.lx");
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
false
true
true
false
true
true
false
1
2
1
9
2
0
2
1
2
1
2
true
a
b
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `impl Ord` 的三种非法形态：字段不可比较、写了方法、目标不是 struct
#[test]
fn impl_ord_rejects_bad_shapes() {
    let dir = std::env::temp_dir().join(format!("lx-ord-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("建临时目录失败");

    let cases: [(&str, &str, &str); 3] = [
        (
            "vecfield.lx",
            "struct Holder {\n    xs: Vec<i32>\n}\n\nimpl Ord for Holder {}\n\nfn main() { println(1) }\n",
            "字段",
        ),
        (
            "method.lx",
            "struct P { x: i32 }\n\nimpl Ord for P {\n    fn cmp(&self, other: &P): i32 { 0 }\n}\n\nfn main() { println(1) }\n",
            "空体",
        ),
        (
            "enum.lx",
            "enum E { A, B }\n\nimpl Ord for E {}\n\nfn main() { println(1) }\n",
            "只能用在 struct",
        ),
    ];

    for (file, src, needle) in cases {
        let p = dir.join(file);
        std::fs::write(&p, src).expect("写用例失败");
        let out = Command::new(env!("CARGO_BIN_EXE_lx"))
            .arg("check")
            .arg(&p)
            .output()
            .expect("启动 lx 失败");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{file} 应当报错；stderr:\n{stderr}");
        assert!(
            stderr.contains("LX0249") && stderr.contains(needle),
            "{file} 期望 LX0249 且提到「{needle}」；stderr:\n{stderr}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `Vec::binary_search` / `sort_unstable(_by)` / `dedup_by`，以及 struct 的 `contains`/`index_of`
#[test]
fn core_vec_search_and_dedup_by_match_expectation() {
    let entry = repo_root().join("tests/core/vec_search.lx");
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
ok 2
ok 0
ok 3
err 0
err 2
err 4
err 0
ok 1
err 1
ok 1
err 2
1
3
1
2
2
1
3
true
1
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_impl_method_generics_match_expectation() {
    let entry = repo_root().join("tests/core/impl_method_generics.lx");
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
hi
42
9
42
7
cd
3
s
20
9
ch
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_vec_keyed_api_match_expectation() {
    let entry = repo_root().join("tests/core/vec_key.lx");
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
10
20
30
3
1
2
30
10
a
bb
ccc
3
10
20
30
1
2
1
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_ordering_cmp_match_expectation() {
    let entry = repo_root().join("tests/core/ord_cmp.lx");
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
true
less
true
true
true
true
true
true
10
20
30
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_vec_get_and_map_get_match_expectation() {
    let entry = repo_root().join("tests/core/vec_get.lx");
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
20
-1
-1
15
100
200
2
7
none
none
2
none
none
seven
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_vec_min_max_and_search_by_match_expectation() {
    let entry = repo_root().join("tests/core/vec_min_max.lx");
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
1
9
pear
empty
1
20
30
1
1
2
0
1
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_vec_iter_mut_expectation() {
    let entry = repo_root().join("tests/core/vec_iter_mut.lx");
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
2
4
6
3
3
7
2
zz
0
0
2
99
20
0
0
1
20
";
    assert_eq!(stdout, want, "vec_iter_mut.lx stdout 不符");
}

#[test]
fn core_set_ops_expectation() {
    let entry = repo_root().join("tests/core/set_ops.lx");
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
false
true
false
true
4
1
2
3
4
2
2
3
1
1
1
4
true
false
true
3
0
3
0
3
apple
banana
cherry
1
banana
true
1
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_map_sorted_expectation() {
    let entry = repo_root().join("tests/core/map_sorted.lx");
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
apple
fig
pear
1
2
3
10
a
20
b
30
c
1
2
0
0
only
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_str_split_expectation() {
    let entry = repo_root().join("tests/core/str_split.lx");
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
a|1=2
<none>
|abc
a=1|2
<none>
abc|
a-b,c
a,b,c
0
a+b+c
4
|a|b|c
x
x--
--x
0
a--b
文
中
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_vec_slices_and_rotate_expectation() {
    let entry = repo_root().join("tests/core/vec_slices.lx");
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
2
3
1
3
0
5
5
0
3
2
2
1
5
0
1
3
1
2
5
0
0
1
ac
2
3
4
5
1
2
4
5
1
2
3
2
1
0
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_ord_then_expectation() {
    let entry = repo_root().join("tests/core/ord_then.lx");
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
true
true
1
true
1
11
12
13
21
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_vec_sort_by_cmp_expectation() {
    let entry = repo_root().join("tests/core/vec_sort_cmp.lx");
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
1
2
3
3
2
1
2
4
1
3
0
x
4
7
9
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_map_upsert_expectation() {
    let entry = repo_root().join("tests/core/map_upsert.lx");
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
7
1
7
2
true
14
false
false
2
true
19
true
4
y
40
true
3
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_map_values_mut_expectation() {
    let entry = repo_root().join("tests/core/map_values_mut.lx");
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
10
20
6
1
k
10
5
1
5
7
2
6
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_map_get_mut_match_expectation() {
    let entry = repo_root().join("tests/core/map_get_mut.lx");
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
11
missing
2
9
new
11
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_vec_drain_expectation() {
    let entry = repo_root().join("tests/core/vec_drain.lx");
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
[2 3]
[1 4 5]
2
[7 8]
[9]
[1 2]
0
[]
[4 5]
0
[4 5]
0
bb
aacc
2
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `for (k, v) in ...` 双绑定循环头：Map.pairs() / 数组元组 / Vec 元组 /
/// iter_mut 就地改 / 通配符 / 嵌套元组。输出按桶序无关的累加，避免抖动。
#[test]
fn for_tuple_binding_matches_expectation() {
    let entry = repo_root().join("tests/core/for_tuple_binding.lx");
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
60
44
80
10
14
6
21
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `for i, v in xs` 双绑定循环头（下标 + 元素）：Vec / 定长数组 / 切片 /
/// 惰性迭代器 / iter_mut 就地改 / 元组元素 / 结构体元素 / 下标通配符 /
/// break-continue / 闭包捕获下标 / 嵌套同名遮蔽。下标类型是 `usize`。
#[test]
fn for_index_bind_matches_expectation() {
    let entry = repo_root().join("tests/core/for_index_bind.lx");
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
10
1
20
2
30
0
7
1
8
2
9
0
1
1
2
3
0
1
1
2
2
3
101
102
103
6
60
3
0
1
1
3
101
102
103
101
101
0
102
1
103
2
609
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `for x in <非变量表达式>`：方法返回值 / 字段 / 下标 / 切片借用 / 函数返回值
/// 都能直接当循环对象；临时值由 for 语句自己撞住寿命并在作用域退出时释放
/// （含元素带 `drop()` 与 `return` 提前退出）。
#[test]
fn for_temp_iter_matches_expectation() {
    let entry = repo_root().join("tests/core/for_temp_iter.lx");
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
a
b
c
7
8
7
8
1
2
7
8
0
only
a
2
3
102
101
42
1
2
3
1
2
3
102
101
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// 惰性 `Iter<T>` 的消费端 `nth(n)` / `last()`：返回 `Option<T>`，
/// 空流 / 越界 / 负数一律 `None`，`nth` 取到后游标停在其后。
#[test]
fn iter_nth_last_matches_expectation() {
    let entry = repo_root().join("tests/core/iter_nth_last.lx");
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
10
30
40
-1
-1
-1
40
20
40
40
20
30
40
-1
-1
-1
b
c
true
true
30
30
2
true
30
-1
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// 惰性 `Iter` 的 `chain(other)` / `step_by(n)`：首尾相接与按步长跳取
#[test]
fn iter_chain_step_matches_expectation() {
    let entry = repo_root().join("tests/core/iter_chain_step.lx");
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
21
10
20
30
40
3
0
10
5
4
0
3
6
9
1
3
4
3
3
1
2
3
4
5
6
-1
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `rev`：构造期把上游抽进内部缓冲再倒着吐（句柄没有反向游标、上游长度未知）。
/// 用例覆盖计数 / 逐项 / `nth` / `last` / `collect` / 空链 / 结构体元素、
/// 与 `map` / `flat_map` / `chain` / `step_by` / `take` 串联、`rev().rev()`
/// 回原序，以及手写 `next` 从尾往前推。
#[test]
fn iter_rev_matches_expectation() {
    let entry = repo_root().join("tests/core/iter_rev.lx");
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
3
2
1
2
1
3
3
0
-1
2
1
30
6
8
8
2
1
1
2
3
3
2
1
-1
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `flat_map`：每个元素摊成一个子迭代器再掏空（同 Rust）。用例覆盖嵌套 `Vec`
/// 摊平、空子链、块体闭包、与 `take` / `collect` / `next` / `map` / `filter` /
/// `step_by` / `chain` 串联，以及嵌套 `flat_map`。
#[test]
fn iter_flat_map_matches_expectation() {
    let entry = repo_root().join("tests/core/iter_flat_map.lx");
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
7
3
0
0
6
36
3
6
6
5
6
7
5
72
4
2
12
3
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `match` 在 enum 上发射成 `switch`，臂里的 break / continue 必须跳出循环本身：
/// 早期实现直接发 C 的 `break`，被 switch 抢走，退化成一到点就继续下一轮。
#[test]
fn core_loop_match_break_jumps_out_of_loop() {
    let entry = repo_root().join("tests/core/loop_match_break.lx");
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
tail 1
1
1
rest 1
3
rest 3
4
rest 4
1
99
2
33
body 1
defer 1
defer 2
done
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// 环境变量：`env(name) -> Option<str>` 缺键走 None（空值是 Some("")），
/// `set_env(name, value) -> bool` 覆盖写；读回的 str 能进容器、能被 `?` 传递。
#[test]
fn core_env_get_set_match_expectation() {
    let entry = repo_root().join("tests/core/env_core.lx");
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
fallback
true
hello
world
1
world
world
world
true
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// 伪随机数：`seed(n)` 后序列可复现、`rand_range(lo, hi)` 半开落界、
/// `random()` 非负；断言只看语义，不锁死具体数值。
#[test]
fn core_random_reproducible_and_in_range() {
    let entry = repo_root().join("tests/core/random_core.lx");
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
false
500
10
true
7
0
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// 墙钟时间：`utc_iso(sec)` 的格式化对 1970 前后、闰年、四位年两端都是确定值；
/// `unix_sec`/`unix_ms` 自洽且 `monotonic_ms` 只增不减（这两条只看形状，不锁真实时间）。
#[test]
fn core_wallclock_utc_iso_matches_expectation() {
    let entry = repo_root().join("tests/core/wallclock_core.lx");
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
1970-01-01T00:00:00Z
2025-12-06T05:46:40Z
1969-12-31T23:59:59Z
1969-12-31T00:00:00Z
2000-02-29T00:00:00Z
2024-02-29T00:00:00Z
2100-01-01T00:00:00Z
0000-01-01T00:00:00Z
9999-12-31T23:59:59Z
20
Z
true
true
20
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// 一次性文件读写（§17.x）：写 → 读 → 追加 → 空文件 → 缺文件 → 覆盖写。
/// 工作目录切到临时目录，用例里的相对路径不会落到仓库里。
#[test]
fn core_io_file_roundtrip() {
    let entry = repo_root().join("tests/core/io.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let dir = std::env::temp_dir().join(format!("lx_io_case_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
9
9
4
13
0
0
err
1
z
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `read_line()`：喂两行 + EOF，第三轮应得 `None`。
#[test]
fn core_io_read_line_stops_at_eof() {
    use std::io::Write;
    let entry = repo_root().join("tests/core/io_stdin.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let mut child = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("启动 lx 失败");
    child
        .stdin
        .take()
        .expect("拿不到 stdin")
        .write_all(b"abc\ndef\n")
        .expect("写 stdin 失败");
    let out = child.wait_with_output().expect("等待 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "abc\ndef\neof\n", "stderr:\n{stderr}");
}

/// `read_file_or_panic`：缺文件时 panic，消息里带路径。
#[test]
fn core_io_panic_reports_the_message() {
    let entry = repo_root().join("tests/core/io_panic.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let dir = std::env::temp_dir().join(format!("lx_io_panic_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("建临时目录失败");

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "应当 panic；stderr:\n{stderr}");
    assert!(
        stderr.contains("panic:"),
        "缺少 panic 前缀；stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("io_never_exists.txt"),
        "消息里应带路径；stderr:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 命令行参数：`lx run 文件 -- b a c` 把 `--` 之后原样透传，`args()` 只给用户参数
/// （不含程序名），元素能 join / sort；不带 `--` 时是空表。
#[test]
fn core_args_passthrough_with_dashdash() {
    let entry = repo_root().join("tests/core/args_core.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .arg("--")
        .args(["b", "a", "c"])
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "3\nb|a|c\na,b,c\n", "stderr:\n{stderr}");
}

/// 没有 `--` 时 `args()` 是空表（程序名本身也不暴露）。
#[test]
fn core_args_empty_without_dashdash() {
    let entry = repo_root().join("tests/core/args_core.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "0\n（无参数）\n", "stderr:\n{stderr}");
}

/// 统一数值提升（SPEC §12）：整数与浮点混算取 `f64`，同符号整型按宽度提升，
/// 无后缀字面量跟随对面类型；窄类型结果按窄宽度回绕。
#[test]
fn num_promo_matches_expectation() {
    let entry = repo_root().join("tests/core/num_promo.lx");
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
3.5
3.5
3.5
3.5
0.5
6
3
3.5
130000
160000
100100
60200
144
144
-56
54464
18446744073709551615
18446744073709551615
true
true
true
true
true
1
-1
6.5
6.5
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

/// `Map` 直接作 `for` 的迭代对象：元素是 `pairs()` 的 `(K, V)`，
/// `for k, v in m` 的第一个模式是键、第二个是值；元组模式与单绑定按元组走。
/// 覆盖结构体值、`break` / `continue`、空表、嵌套 `for i, x in xs`、
/// 以及遍历结束后表照常可用。
#[test]
fn map_for_matches_expectation() {
    let entry = repo_root().join("tests/core/map_for.lx");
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
a
1
b
2
1
a
2
b
a
1
b
2
5
3
1
0
row
2
7
9
3
3
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn core_source_files_check_clean() {
    let core_dir = repo_root().join("core");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&core_dir)
        .expect("读取 core 目录失败")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("lx"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "core 目录下没有 .lx 文件");
    for file in files {
        let out = Command::new(env!("CARGO_BIN_EXE_lx"))
            .arg("check")
            .arg(&file)
            .output()
            .expect("启动 lx check 失败");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "core 文件直接检查应当通过：{}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            file.display()
        );
        assert!(
            stderr.is_empty(),
            "不应有诊断输出：{}\n{stderr}",
            file.display()
        );
    }
}

#[test]
fn core_json_parse_stringify_match_expectation() {
    let entry = repo_root().join("tests/core/json.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = r##"{"a":[1,-2.50e+2,true,false,null],"b":{},"c":[],"d":"hi"}
123456789012345678901234567890.123456789
true
true
-9223372036854775808
a
	"\中😀
"a\n\t\"\\中😀"
"a/b"
""
2
true
none
{"k":1,"k":2,"z":null}
{"s":"a\tb\nc\u0001\"\\","i":-42,"f":3.5,"one":1.0,"nan":null,"a":[null,true]}
ERR 0 意外的输入结束
ERR 1 数字不能有前导零
ERR 3 数组不允许尾随逗号
ERR 7 对象不允许尾随逗号
ERR 5 对象的键后面缺少冒号
ERR 0 字符串没有闭合
ERR 1 高代理项后缺少低代理项 `\uXXXX`
ERR 5 意外的字符
ERR 4 JSON 末尾有多余内容
ERR 2 小数点后至少需要一位数字
ERR 128 嵌套过深（上限 128 层）
true
hi
none
1
4
true
3
true
none
lx
true
true
false
true
true
false
true
false
{
  "name": "lx",
  "tags": [
    "a",
    1,
    true
  ],
  "empty_obj": {},
  "empty_arr": [],
  "nested": {
    "k": "v\"x"
  }
}
"##;
    assert_eq!(stdout, want, "JSON 用例输出不符");
}

#[test]
fn core_json_literal_match_expectation() {
    let entry = repo_root().join("tests/core/json_literal.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = r##"{"name":"lx","version":4,"ratio":1.50,"big":123456789012345678901234567890,"ok":true,"none":null,"neg":-2.5,"empty_obj":{},"empty_arr":[],"tags":["a",2,false,null],"nested":{"k":"v"},"dup":1,"dup":2,"escaped":"a\"b\\c\n"}
{"direct":1}
[{"k":1},{"k":2}]
{"k":"v"}
{"opt":[1,2]}
42
"hello"
true
null
[1,true,"x"]
{}
{"underscore":1000,"neg_zero":-0,"exp":1e3,"inner":false,"empty":[]}
{"a":1,"b":["x","y"]}
"##;
    assert_eq!(stdout, want, "JSON 字面量用例输出不符");

    let dir = std::env::temp_dir().join(format!("lx-json-literal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bad_cases = [
        (
            "no-expected",
            "fn main() { let x = {\"a\": 1} }\n",
            "LX0337",
        ),
        (
            "variable",
            "use core::json::Json;\nfn main() {\n    let n = 3\n    let x: Json = {\"a\": n}\n}\n",
            "LX0338",
        ),
        (
            "suffix",
            "use core::json::Json;\nfn main() { let x: Json = {\"a\": 1i64} }\n",
            "LX0338",
        ),
        (
            "hex",
            "use core::json::Json;\nfn main() { let x: Json = 0x10 }\n",
            "LX0338",
        ),
        (
            "leading-zero",
            "use core::json::Json;\nfn main() { let x: Json = 01 }\n",
            "LX0338",
        ),
    ];
    for (name, src, code) in bad_cases {
        let file = dir.join(format!("{name}.lx"));
        std::fs::write(&file, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_lx"))
            .arg("check")
            .arg(&file)
            .output()
            .expect("启动 lx check 失败");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{name} 应当报 {code} 却通过了\nsource:\n{src}\nstderr:\n{stderr}"
        );
        assert!(
            stderr.contains(&format!("error[{code}]")),
            "{name} 期望 {code}\nsource:\n{src}\nstderr:\n{stderr}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn core_json_pattern_match_expectation() {
    let entry = repo_root().join("tests/core/json_pattern.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = r##"user-with-tags
wmf
"a"
{"user":"wmf","tags":["a","b"]}
user-plain
lx
array-1-2
array-end-9
array
hello
world-or-lx
int-one
int-one
neg-two
float-one
bool
null
object
with-rest
2
exact
1
2
with-rest
7
no-match
exact
1
2
strict
7
strict
1
strict
2
guard-ok
20
guard-fallback
no
object
array
string
number
bool
null
ok
10
30
42
42
variant-array-null
text
"text"
true
[null,true]
"z"
"z"
5
0
2
synchronize
7
10
40
2
20
1
2
2
1
opt-absent-miss
1
opt-present-miss
lx
one
one
one-five
zero
1.5/1.50
7
9
2.5
not-num
const:1
const:7
"hi"
null
true
false
number
string
empty
array
object
no-kind
has-kind
"##;
    assert_eq!(stdout, want, "JSON 模式匹配用例输出不符");

    let dir = std::env::temp_dir().join(format!("lx-json-pattern-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bad_cases = [
        (
            "duplicate-key",
            "use core::json::Json;\nfn main() {\n    let x: Json = null\n    match x {\n        { \"a\": 1, \"a\": 2 } => println(\"x\"),\n        _ => println(\"y\"),\n    }\n}\n",
            "LX0241",
        ),
        (
            "missing-variant",
            "use core::json::Json;\nfn main() {\n    let x: Json = null\n    let y = match x {\n        { .. } => \"o\",\n        [..] => \"a\",\n        \"s\" => \"s\",\n        1 => \"n\",\n        true => \"b\",\n    }\n    println(y)\n}\n",
            "LX0237",
        ),
        (
            "nested-bool-missing-false",
            "use core::json::Json;\nfn main() {\n    let x: Json = null\n    let y = match x {\n        { .. } => \"o\",\n        [..] => \"a\",\n        Str(_) => \"s\",\n        Number(..) => \"n\",\n        Bool(true) => \"t\",\n        Null => \"z\",\n    }\n    println(y)\n}\n",
            "LX0237",
        ),
        (
            "nested-array-missing-len",
            "use core::json::Json;\nfn main() {\n    let x: Json = null\n    let y = match x {\n        { .. } => \"o\",\n        [] => \"a\",\n        Str(_) => \"s\",\n        Number(..) => \"n\",\n        Bool(_) => \"b\",\n        Null => \"z\",\n    }\n    println(y)\n}\n",
            "LX0237",
        ),
        (
            "nested-object-missing-presence",
            "use core::json::Json;\nfn main() {\n    let x: Json = null\n    let y = match x {\n        [..] => \"a\",\n        { \"kind\"?: None } => \"o\",\n        Str(_) => \"s\",\n        Number(..) => \"n\",\n        Bool(_) => \"b\",\n        Null => \"z\",\n    }\n    println(y)\n}\n",
            "LX0237",
        ),
        (
            "refutable-json-not-exhaustive",
            "use core::json::Json;\nfn main() {\n    let x: Json = null\n    let y = match x {\n        { \"a\": 1 } => \"o\",\n        [1, ..] => \"a\",\n        \"s\" => \"s\",\n        1 => \"n\",\n        true => \"t\",\n        false => \"f\",\n        null => \"z\",\n    }\n    println(y)\n}\n",
            "LX0237",
        ),
        (
            "object-on-non-json",
            "fn main() {\n    let n = 1\n    match n {\n        { \"a\": 1 } => println(\"x\"),\n        _ => println(\"y\"),\n    }\n}\n",
            "LX0241",
        ),
        (
            "or-binding-mismatch",
            "fn main() {\n    let o: i32? = Some(1)\n    let y = match o {\n        Some(x) | None => x,\n    }\n    println(y)\n}\n",
            "LX0251",
        ),
        (
            "non-string-key",
            "use core::json::Json;\nfn main() {\n    let x: Json = null\n    match x {\n        { a: 1 } => println(\"x\"),\n        _ => println(\"y\"),\n    }\n}\n",
            "LX0241",
        ),
        (
            "const-key-not-str",
            "use core::json::Json;\nconst K: i32 = 1\nfn main() {\n    let x: Json = null\n    match x {\n        { K: 1 } => println(\"x\"),\n        _ => println(\"y\"),\n    }\n}\n",
            "LX0241",
        ),
        (
            "const-key-unknown",
            "use core::json::Json;\nfn main() {\n    let x: Json = null\n    match x {\n        { MISSING: 1 } => println(\"x\"),\n        _ => println(\"y\"),\n    }\n}\n",
            "LX0241",
        ),
        (
            "const-key-duplicate",
            "use core::json::Json;\nconst K: str = \"a\"\nfn main() {\n    let x: Json = null\n    match x {\n        { \"a\": 1, K: 2 } => println(\"x\"),\n        _ => println(\"y\"),\n    }\n}\n",
            "LX0241",
        ),
        (
            "variant-arity-without-rest",
            "use core::json::Json;\nfn main() {\n    let x: Json = 1\n    match x {\n        Number(n) => println(to_string(n)),\n        _ => println(\"x\"),\n    }\n}\n",
            "LX0242",
        ),
        (
            "optional-key-bad-pattern",
            "use core::json::Json;\nfn main() {\n    let x: Json = null\n    match x {\n        { \"a\"? : 1 } => println(\"x\"),\n        _ => println(\"y\"),\n    }\n}\n",
            "LX0241",
        ),
    ];
    for (name, src, code) in bad_cases {
        let file = dir.join(format!("{name}.lx"));
        std::fs::write(&file, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_lx"))
            .arg("check")
            .arg(&file)
            .output()
            .expect("启动 lx check 失败");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{name} 应当报 {code} 却通过了\nsource:\n{src}\nstderr:\n{stderr}"
        );
        assert!(
            stderr.contains(&format!("error[{code}]")),
            "{name} 期望 {code}\nsource:\n{src}\nstderr:\n{stderr}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn core_json_unreachable_arm_warning_expectation() {
    let dir = std::env::temp_dir().join(format!("lx-json-unreachable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let warn_src = "use core::json::Json;\nfn main() {\n    let j: core::json::Json = 1\n    let s = match j {\n        Str(\"a\") => \"a\",\n        Str(_) => \"str\",\n        1 => \"one\",\n        Number(..) => \"num\",\n        true | false => \"bool\",\n        Null => \"null\",\n        [..] => \"arr\",\n        { .. } => \"obj\",\n        _ => \"dead\",\n    }\n    println(s)\n}\n";
    let warn_file = dir.join("unreachable.lx");
    std::fs::write(&warn_file, warn_src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&warn_file)
        .output()
        .expect("启动 lx check 失败");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "不可达分支只该告警不阻断：\n{stderr}");
    assert!(
        stderr.contains("warning[W0127]"),
        "期望 W0127 不可达分支告警：\n{stderr}"
    );

    let dup_src = "use core::json::Json;\nfn main() {\n    let j: core::json::Json = \"a\"\n    let s = match j {\n        Str(\"a\") => \"1\",\n        Str(\"a\") => \"2\",\n        _ => \"other\",\n    }\n    println(s)\n}\n";
    let dup_file = dir.join("duplicate.lx");
    std::fs::write(&dup_file, dup_src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&dup_file)
        .output()
        .expect("启动 lx check 失败");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "重复模式只该告警不阻断：\n{stderr}");
    assert!(
        stderr.contains("warning[W0127]"),
        "重复模式应报 W0127：\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn core_is_pattern_expectation() {
    let entry = repo_root().join("tests/core/is_pattern.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = r##"admin:wmf
user:lx
empty
array:7
other
true
false
true
and-right
five
wild
stmt-empty
10
0
6
5
8
3
-1
"##;
    assert_eq!(stdout, want, "is 模式表达式输出不符");

    let dir = std::env::temp_dir().join(format!("lx-is-pattern-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bad = dir.join("bind.lx");
    std::fs::write(
        &bad,
        "use core::json::Json;\nfn main() {\n    let j: core::json::Json = 1\n    let b = j is Str(s)\n    println(b)\n}\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&bad)
        .output()
        .expect("启动 lx check 失败");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "独立 is 表达式绑定变量应报错：\n{stderr}"
    );
    assert!(stderr.contains("LX1010"), "期望 LX1010：\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn core_json_derive_expectation() {
    let entry = repo_root().join("tests/core/json_derive.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = r##"{"id":42,"name":"wmf","active":true,"score":1.5,"big":18446744073709551615,"email":"a@b","tags":["a","b"],"home":{"x":7,"y":8},"points":[{"x":1,"y":2},{"x":-3,"y":4}],"extra":"extra"}
42
wmf
true
1.5
18446744073709551615
email:a@b
2
home:7,8
2
"extra"
1
email:none
home:none
"Empty"
true
{"Circle":2.5}
true
{"Rect":[3,4]}
true
{"Label":{"text":"hi","size":null}}
true
{"Label":{"text":"yo","size":7}}
true
{"a":3,"b":4}
{"pair":{"a":3,"b":4}}
7
$.x: 期望整数
$.y: 缺少字段
$.big: 期望整数
$.tags[1]: 期望字符串
$.Rect: 期望 2 个元素的数组
$: 未知枚举变体
$: 期望单键对象
"##;
    assert_eq!(stdout, want, "json_derive 输出不符");
}

#[test]
fn core_json_stream_expectation() {
    let entry = repo_root().join("tests/core/json_stream.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = r##"step1={"a":[1,-2.5e+3,true,false,null],"b":"hi\n中😀","c":{}}
step2={"a":[1,-2.5e+3,true,false,null],"b":"hi\n中😀","c":{}}
step7={"a":[1,-2.5e+3,true,false,null],"b":"hi\n中😀","c":{}}
big={"a":[1,-2.5e+3,true,false,null],"b":"hi\n中😀","c":{}}
split={"key":"a😀\n","n":12.5e+3,"t":true,"f":false,"z":null}
ws="ok"
ws-again="ok"
early=true
trailing=ERR 偏移 5: JSON 末尾有多余内容
sticky=ERR 偏移 3: 数组不允许尾随逗号
leading-zero=ERR 偏移 1: 数字不能有前导零
empty=ERR 偏移 0: 意外的输入结束
open-arr=ERR 偏移 3: 意外的输入结束
open-obj=ERR 偏移 6: 对象没有闭合
key-eof=ERR 偏移 4: 对象的键后面缺少冒号
colon-eof=ERR 偏移 5: 意外的输入结束
str-eof=ERR 偏移 0: 字符串没有闭合
esc-eof=ERR 偏移 2: 字符串中的转义不完整
hex-eof=ERR 偏移 3: `\u` 转义需要 4 位十六进制
hex-bad=ERR 偏移 5: `\u` 转义需要 4 位十六进制
sur-eof=ERR 偏移 1: 高代理项后缺少低代理项 `\uXXXX`
sur-bad=ERR 偏移 1: 高代理项后缺少低代理项 `\uXXXX`
low=ERR 偏移 1: 孤立的低代理项
minus=ERR 偏移 0: 数字不完整
dot=ERR 偏移 2: 小数点后至少需要一位数字
exp=ERR 偏移 2: 指数部分至少需要一位数字
expsign=ERR 偏移 3: 指数部分至少需要一位数字
lit=ERR 偏移 0: 期待 `true`
depth128=256
depth129=ERR 偏移 128: 嵌套过深（上限 128 层）
"##;
    assert_eq!(stdout, want, "json_stream 输出不符");
}

#[test]
fn f32_matches_expectation() {
    let entry = repo_root().join("tests/core/f32.lx");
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
2.5
1.5
1
1000
1000.5
4
1
3.75
1.66667
1
3.5
3.5
3.5
1.5
true
true
true
2.5
-2.5
2.5
-1
1.5
2
3
11.3906
3.375
2.5
0.1
3
3
0.333333
0.333333
3.5
3.5
3
2
4
";
    assert_eq!(stdout, want, "f32 输出不符");
}

#[test]
fn rawbuf_matches_expectation() {
    let entry = repo_root().join("tests/core/rawbuf.lx");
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
true
true
3
1
3
3
0
4
1.5
3
6
2.5
true
true
1
true
true
2
6
7
18
3
7
9
5
5
1
1
2
7
9
0.5
0.5
6
2
2
0.5
true
0.5
0
true
true
3
6
5
12
1
0
3
3
7
455
20000000000
true
x
4
3
1.5
4
3
2
6048
500
2
3
0
1
2
4
20
30
0
5
4
0
";
    assert_eq!(stdout, want, "rawbuf 输出不符");
}

#[test]
fn alloc_stats_matches_expectation() {
    let entry = repo_root().join("tests/core/alloc_stats.lx");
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
true
true
";
    assert_eq!(stdout, want, "alloc_stats 输出不符");
}

/// 惰性 `Iter<T>` 的消费与适配补齐：find / find_map / position / partition /
/// reduce / sum / product / min / max / take_while / skip_while / peekable /
/// peek / flatten，与 Rust `Iterator` 同名语义对齐。
#[test]
fn iter_consumers_matches_expectation() {
    let entry = repo_root().join("tests/core/iter_consumers.lx");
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
4
-1
-1
2
99
99
2
4
40
10
-1
two
3
2
6
3
1
5
0
0
21
-1
1
21
0
720
1
4
3.75
1
6
-1
-1
apple
pear
1
2
1
3
0
21
4
0
15
2
1
1
1
2
5
4
3
-1
1
3
4
3
1
2
3
0
";
    assert_eq!(stdout, want, "iter_consumers 输出不符");
}

/// str 常用补齐回归：replace_n / pad_left / pad_right / split_terminator /
/// to_u8/u16/u32/u64 / to_f32 / to_bool / to_hex / str::from_utf8。
#[test]
fn str_common_matches_expectation() {
    let entry = repo_root().join("tests/core/str_common.lx");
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
a;b;c,d
a,b,c,d
a;b;c;d
abc
bba
   hi
hi   
hi
00a
a**
3
a
c
0
1
x
1
abc
42
-1
0
65535
-1
4294967295
-1
18446744073709551615
-1
-1
-1
3.14
-1
-1
true
false
-1
-1
-1
255
255
255
26
-1
-1
-1
hi
bad
😀

bad
";
    assert_eq!(stdout, want, "str_common 输出不符");
}
/// core/fmt.lx 回归：fmt_fixed / fmt_ns / pad_left / pad_right / json_quote。
#[test]
fn fmt_core_matches_expectation() {
    let entry = repo_root().join("tests/core/fmt_core.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = r#"3.14
3.15
0.00
100
-3.14
0.00
1000.00
500.00 ns
1.50 µs
1.50 ms
1.50 s
   hi
hi   
hi
hi
"hello"
"he\"llo"
"he\\llo"
"line1\nline2"
"tab\there"
"\u0001\u0002"
""
"#;
    assert_eq!(stdout, want, "fmt_core 输出不符");
}
/// core/xml.lx 回归：parse / serialize / escape_xml / unescape_xml / text()。
#[test]
fn xml_core_matches_expectation() {
    let entry = repo_root().join("tests/core/xml_core.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = r#"root
2
item
id
1
hello
<root><item id="1">hello</item><item id="2">world</item></root>
br
0
<br/>
&lt;tag&gt;&amp;&quot;&apos;
<>&"'
A
A
1

helloend
<tag>
book
book
"#;
    assert_eq!(stdout, want, "xml_core 输出不符");
}

#[test]
fn core_math_methods_match_expectation() {
    let entry = repo_root().join("tests/core/math_methods.lx");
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
-3
2
-2
3
-3
2
-2
true
false
false
true
0
1
1
0
true
true
true
true
true
true
true
true
127
true
true
true
true
true
true
3
1
-128
127
-2
-128
127
-128
true
-4
true
-128
1
-128
-4
-4
true
true
true
0
255
0
128
1
1
true
65534
true
-32768
true
-32768
true
-2147483648
true
0
true
-2147483648
true
-9223372036854775808
true
true
true
-9223372036854775808
true
true
true
0
true
true
-9223372036854775808
0
4
-3
-3
4
3
-3
4
128
-1
-3
-5
0
8
0
32
64
8
64
8
7
0
0
64
63
32
31
255
255
5
-5
7
1295
0
9223372036854775807
-9223372036854775808
true
true
9223372036854775808
18446744073709551615
true
true
true
true
true
true
true
true
true
true
true
true
true
35
1
9223372036854775807
-9223372036854775808
true
true
true
true
true
true
true
true
true
true
true
true
true
true
true
false
false
true
true
false
true
false
false
true
true
false
true
false
true
8
0
7
7
0
16
32
3
64
32
31
64
63
64
64
129
3
129
3
192
129
192
1
-128
1
64
-1
3
32769
3
49152
1
3
2147483649
3
3221225472
-2147483648
1
3
9223372036854775809
3
13835058055282163712
-9223372036854775808
1
2
-9223372036854775808
1
";
    assert_eq!(stdout, want);
}
