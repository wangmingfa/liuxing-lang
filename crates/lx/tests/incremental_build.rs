//! 增量编译第一批回归：
//! - 对象缓存 + 链接产物缓存：未改源码时第二次 `lx build` / `lx run` 不再调用 cc；
//! - `--split` 按模块复用 `.o`：改 A 模块只重编 A 的单元，其余单元与未改构建命中；
//! - async poll 定义落回所属模块单元，改 A 的 async fn 不会牵动公共头与 B 模块；
//! - `LX_NO_BUILD_CACHE=1` 关闭缓存后统计为 0/0 且构建仍正常。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn with_build_env(cmd: &mut Command, root: &Path) {
    cmd.env("LX_BUILD_CACHE_DIR", root.join("build-cache"))
        .env("LX_RT_CACHE_DIR", root.join("rt-cache"))
        .env("LX_CODEGEN_CACHE_DIR", root.join("codegen-cache"))
        .env("LX_BUILD_CACHE_STATS", "1");
}

fn stats(stderr: &[u8]) -> (usize, usize) {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .find(|l| l.starts_with("build-cache: "))
        .unwrap_or_else(|| panic!("stderr 里没有 build-cache 统计行：\n{text}"));
    let body = line.trim_start_matches("build-cache: ");
    let (hits, misses) = body
        .split_once(", ")
        .unwrap_or_else(|| panic!("统计行格式不对：{line}"));
    let hits = hits
        .strip_suffix(" hit")
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("hit 数解析失败：{line}"));
    let misses = misses
        .strip_suffix(" miss")
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("miss 数解析失败：{line}"));
    (hits, misses)
}

fn run_ok(cmd: &mut Command, what: &str) -> Output {
    let out = cmd.output().expect("启动 lx 失败");
    assert!(
        out.status.success(),
        "{what} 失败：\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn run_exe(exe: &Path) -> String {
    let out = Command::new(exe).output().expect("运行构建产物失败");
    assert!(
        out.status.success(),
        "产物退出失败：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

fn exe_name() -> &'static str {
    if cfg!(windows) { "app.exe" } else { "app" }
}

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-inc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    dir
}

#[test]
fn second_build_hits_object_and_link_cache() {
    let dir = temp_root("plain");
    let src = dir.join("main.lx");
    std::fs::write(&src, "fn main() {\n    println(\"hi\")\n}\n").expect("写 main.lx 失败");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "首次 build");
    let build_stdout = String::from_utf8_lossy(&out1.stdout);
    assert!(
        build_stdout
            .lines()
            .last()
            .is_some_and(|line| line.starts_with("总耗时 ")),
        "lx build 最后一行应打印总耗时：\n{build_stdout}"
    );
    let (h1, m1) = stats(&out1.stderr);
    assert!(m1 >= 1, "首次构建应有未命中，实际 hit={h1} miss={m1}");
    assert_eq!(run_exe(&exe), "hi\n");

    // 删掉输出再构建：应直接从缓存复制可执行文件，对象与链接都不重算
    std::fs::remove_file(&exe).expect("删输出失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "热 build");
    let (h2, m2) = stats(&out2.stderr);
    assert_eq!(m2, 0, "未改源码不应有未命中：hit={h2} miss={m2}");
    assert!(h2 >= 1, "应命中对象/链接缓存：hit={h2} miss={m2}");
    assert_eq!(run_exe(&exe), "hi\n");

    // `lx run` 同样走缓存（输出仍是 hi）
    let mut r = Command::new(env!("CARGO_BIN_EXE_lx"));
    r.arg("run").arg(&src);
    with_build_env(&mut r, &dir);
    let out3 = run_ok(&mut r, "热 run");
    let (_h3, m3) = stats(&out3.stderr);
    assert_eq!(m3, 0, "热 run 不应重新编译或链接");
    assert_eq!(
        String::from_utf8_lossy(&out3.stdout).replace("\r\n", "\n"),
        "hi\n"
    );

    // 关闭缓存：不读不写缓存，统计为 0/0
    let mut off = Command::new(env!("CARGO_BIN_EXE_lx"));
    off.arg("build").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut off, &dir);
    off.env("LX_NO_BUILD_CACHE", "1");
    let out4 = run_ok(&mut off, "关闭缓存 build");
    assert_eq!(
        stats(&out4.stderr),
        (0, 0),
        "关闭缓存时统计应为 0 hit, 0 miss"
    );
    assert_eq!(run_exe(&exe), "hi\n");

    let _ = std::fs::remove_dir_all(&dir);
}

fn write_split_project(root: &Path) {
    let p = root.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    std::fs::write(
        p.join("main.lx"),
        "use @a::fa\nuse @b::fb\n\nfn main() {\n    println(fa(1))\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(p.join("a.lx"), "pub fn fa(n: i32): i32 {\n    n + 1\n}\n")
        .expect("写 a.lx 失败");
    std::fs::write(
        p.join("b.lx"),
        "pub fn fb(n: i32): i32 {\n    let k = 10\n    let g = (x: i32) => x + k\n    g(n)\n}\n",
    )
    .expect("写 b.lx 失败");
}

#[test]
fn split_edit_module_only_recompiles_changed_unit() {
    let dir = temp_root("split");
    write_split_project(&dir);
    let src = dir.join("proj").join("main.lx");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build").arg("--split").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "首次 split build");
    let (_h1, m1) = stats(&out1.stderr);
    assert!(m1 >= 2, "首次 split 构建应编译多个单元：miss={m1}");
    assert_eq!(run_exe(&exe), "2\n12\n");

    // 未改源码：整轮零未命中（不改输出也能重建）
    std::fs::remove_file(&exe).expect("删输出失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build").arg("--split").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "热 split build");
    let (h2, m2) = stats(&out2.stderr);
    assert_eq!(m2, 0, "未改源码的 split 构建应全命中：hit={h2} miss={m2}");
    assert!(h2 >= 2);
    assert_eq!(run_exe(&exe), "2\n12\n");

    // 只改 A：新增闭包 + match（检验闭包编号不漂移、头文件不变）
    let a = dir.join("proj").join("a.lx");
    std::fs::write(
        &a,
        "pub fn fa(n: i32): i32 {\n    let k = 5\n    let g = (x: i32) => x + k\n    match g(n) {\n        6 => 6\n        other => other\n    }\n}\n",
    )
    .expect("改 a.lx 失败");
    let mut b3 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b3.arg("build").arg("--split").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut b3, &dir);
    let out3 = run_ok(&mut b3, "改 A 后 split build");
    let (h3, m3) = stats(&out3.stderr);
    // 只应重编 A 单元（1）并重新链接（1）；B / root / core 单元复用
    assert_eq!(
        m3, 2,
        "改 A 模块应只重编 A 的单元并重新链接：hit={h3} miss={m3}"
    );
    assert!(h3 >= 2, "其余单元应命中对象缓存：hit={h3}");
    assert_eq!(run_exe(&exe), "6\n12\n");

    // 改完后 `lx run --split` 应直接复用构建缓存
    let mut r = Command::new(env!("CARGO_BIN_EXE_lx"));
    r.arg("run").arg("--split").arg(&src);
    with_build_env(&mut r, &dir);
    let out4 = run_ok(&mut r, "改 A 后 run --split");
    let (_h4, m4) = stats(&out4.stderr);
    assert_eq!(m4, 0, "run --split 未改源码不应再调用 cc");
    assert_eq!(
        String::from_utf8_lossy(&out4.stdout).replace("\r\n", "\n"),
        "6\n12\n"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_async_poll_change_stays_out_of_public_header() {
    // async main 的状态机 / 闭包 env typedef 在整段模式下都进公共区；切分模式
    // 下状态机定义必须落进所属单元（这里只有 root / b 两个用户单元）。只改
    // async 函数体里的表达式（不新增 env 字段）时，公共头不变，只应重编 root
    // 单元并重新链接，b 单元继续命中对象缓存。
    let dir = temp_root("split-async");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    std::fs::write(
        p.join("main.lx"),
        "use @b::fb\n\nasync fn main() {\n    yield_now().await\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n * 10\n}\n")
        .expect("写 b.lx 失败");
    let main = p.join("main.lx");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "首次 async split build");
    let (_h1, m1) = stats(&out1.stderr);
    assert!(m1 >= 2, "首次 async split 构建应编译多个单元：miss={m1}");
    assert_eq!(run_exe(&exe), "20\n");

    // 只改 async main 里的表达式（签名、局部量与 env 字段都不变）
    std::fs::write(
        &main,
        "use @b::fb\n\nasync fn main() {\n    yield_now().await\n    println(fb(2) + 1)\n}\n",
    )
    .expect("改 main.lx 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "改 async main 后 split build");
    let (h2, m2) = stats(&out2.stderr);
    assert_eq!(
        m2, 2,
        "只改 async 函数体应只重编 root 单元并重新链接：hit={h2} miss={m2}"
    );
    assert!(h2 >= 2);
    assert_eq!(run_exe(&exe), "21\n");

    let _ = std::fs::remove_dir_all(&dir);
}

/// C14 增量第二批：async 函数/方法的 env typedef、poll/cancel、启动器与
/// 用户函数/方法原型都不再进公共头——模块内修改/新增 async 函数与方法时，
/// 其它模块（含 B、root、core）的对象缓存保持命中，只重编 A 单元并重新链接。
#[test]
fn split_async_and_method_changes_stay_out_of_public_header() {
    let dir = temp_root("split-async-header");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    std::fs::write(
        p.join("main.lx"),
        "use @a::fa\nuse @a::S\nuse @b::fb\n\nasync fn main() {\n    let x = fa(2).await\n    let y = fb(x).await\n    let s = S { v: y }\n    let z = s.aget().await\n    println(z)\n}\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(
        p.join("a.lx"),
        "pub async fn fa(n: i32): i32 {\n    yield_now().await\n    n + 1\n}\n\npub struct S { v: i32 }\n\nimpl S {\n    fn get(&self): i32 { self.v }\n    async fn aget(&self): i32 {\n        yield_now().await\n        self.v + 1\n    }\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(
        p.join("b.lx"),
        "pub async fn fb(n: i32): i32 {\n    yield_now().await\n    n * 10\n}\n",
    )
    .expect("写 b.lx 失败");
    let main = p.join("main.lx");
    let a = p.join("a.lx");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "首次 async/method split build");
    let (_h1, m1) = stats(&out1.stderr);
    assert!(m1 >= 2, "首次构建应编译多个单元：miss={m1}");
    assert_eq!(run_exe(&exe), "31\n");

    // 同一模块 A 里：改 async 函数体 + 新增 suspending async fn + 新增普通/async 方法。
    // 新增的 env typedef / poll / cancel / 启动器与原型都只属于 A 单元，公共头不变；
    // main / B / core 的单元继续命中，只重编 A 并重新链接。
    std::fs::write(
        &a,
        "pub async fn fa(n: i32): i32 {\n    yield_now().await\n    n + 2\n}\n\npub async fn extra(n: i32): i32 {\n    let k = 7\n    yield_now().await\n    n + k\n}\n\npub struct S { v: i32 }\n\nimpl S {\n    fn get(&self): i32 { self.v }\n    fn get2(&self): i32 { self.v + 2 }\n    async fn aget(&self): i32 {\n        yield_now().await\n        self.v + 1\n    }\n    async fn aget2(&self, k: i32): i32 {\n        yield_now().await\n        self.v + k\n    }\n}\n",
    )
    .expect("改 a.lx 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "改 A async/方法后 split build");
    let (h2, m2) = stats(&out2.stderr);
    assert_eq!(
        m2, 2,
        "A 模块新增/修改 async 与方法应只重编 A 单元并重新链接：hit={h2} miss={m2}"
    );
    assert!(h2 >= 2, "其余单元应命中对象缓存：hit={h2}");
    assert_eq!(run_exe(&exe), "41\n");

    let _ = std::fs::remove_dir_all(&dir);
}

/// C14 增量第二批：迭代器状态 typedef/next 与 with_timeout/race 站点 poll 都只在
/// 所属单元内生成。B 预先实例化相同的 Vec<i32> 迭代器与 `Result<i64, Timeout>`
/// 相关类型/泛型方法后，A 新增迭代器循环或 with_timeout 站点只重编 A 并链接。
#[test]
fn split_iterator_and_timer_polls_stay_out_of_public_header() {
    let dir = temp_root("split-iter-timer");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    std::fs::write(
        p.join("main.lx"),
        "use @a::fa\nuse @a::a_wait\nuse @b::sum\nuse @b::b_wait\n\nasync fn main() {\n    println(fa(1))\n    println(sum())\n    let a = a_wait().await\n    let b = b_wait().await\n    println(a)\n    println(b)\n}\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(
        p.join("a.lx"),
        "pub fn fa(n: i32): i32 {\n    n + 1\n}\n\npub async fn a_wait(): i64 {\n    yield_now().await\n    1\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(
        p.join("b.lx"),
        "pub fn sum(): i32 {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(4)\n    v.push(5)\n    let mut s: i32 = 0\n    for x in v.iter() {\n        s += x\n    }\n    s\n}\n\nasync fn quick(): i64 { 2 }\n\npub async fn b_wait(): i64 {\n    with_timeout(deadline_in(1000), quick()).await or -1i64\n}\n",
    )
    .expect("写 b.lx 失败");
    let main = p.join("main.lx");
    let a = p.join("a.lx");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "首次 iter/timer split build");
    let (_h1, m1) = stats(&out1.stderr);
    assert!(m1 >= 2, "首次构建应编译多个单元：miss={m1}");
    assert_eq!(run_exe(&exe), "2\n9\n1\n2\n");

    // 步骤 1：A 新增迭代器循环（Vec<i32> 的类型与迭代器相关泛型实例 B 已实例化）。
    std::fs::write(
        &a,
        "pub fn fa(n: i32): i32 {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(n)\n    v.push(n + 1)\n    let mut s: i32 = 0\n    for x in v.iter() {\n        s += x\n    }\n    s\n}\n\npub async fn a_wait(): i64 {\n    yield_now().await\n    1\n}\n",
    )
    .expect("改 a.lx 迭代器失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "A 新增迭代器后 split build");
    let (h2, m2) = stats(&out2.stderr);
    assert_eq!(
        m2, 2,
        "A 新增迭代器应只重编 A 单元并重新链接：hit={h2} miss={m2}"
    );
    assert_eq!(run_exe(&exe), "3\n9\n1\n2\n");

    // 步骤 2：A 的 async 函数（已是挂起形态）新增 with_timeout 站点与辅助 async fn。
    std::fs::write(
        &a,
        "pub fn fa(n: i32): i32 {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(n)\n    v.push(n + 1)\n    let mut s: i32 = 0\n    for x in v.iter() {\n        s += x\n    }\n    s\n}\n\nasync fn aquick(): i64 { 1 }\n\npub async fn a_wait(): i64 {\n    with_timeout(deadline_in(1000), aquick()).await or -1i64\n}\n",
    )
    .expect("改 a.lx timeout 失败");
    let mut b3 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b3.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b3, &dir);
    let out3 = run_ok(&mut b3, "A 新增 with_timeout 后 split build");
    let (h3, m3) = stats(&out3.stderr);
    assert_eq!(
        m3, 2,
        "A 新增 with_timeout 站点应只重编 A 单元并重新链接：hit={h3} miss={m3}"
    );
    assert_eq!(run_exe(&exe), "3\n9\n1\n2\n");

    let _ = std::fs::remove_dir_all(&dir);
}

/// 第二十三批：此前未预热过 `Timeout` 的工程第一次使用 `with_timeout` 时，
/// `Timeout` 枚举 typedef 也按引用注入到实际使用它的单元，不改动公共头。
#[test]
fn split_first_timeout_use_keeps_public_header_stable() {
    let dir = temp_root("split-first-timeout");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::aw\nuse @b::fb\n\nasync fn main() {\n    let x = aw().await\n    println(x)\n    println(fb())\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    std::fs::write(
        &a,
        "pub async fn aw(): i64 {\n    yield_now().await\n    1\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(): i32 {\n    2\n}\n").expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let cdir1 = dir.join("split-c1");
    let mut e1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e1.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir1)
        .arg(&main);
    with_build_env(&mut e1, &dir);
    run_ok(&mut e1, "首次 timeout 工程 emit-c");
    let hdr1 = std::fs::read_to_string(cdir1.join("lx_prog.h")).expect("读初始 lx_prog.h 失败");
    assert!(
        !hdr1.contains("Timeout"),
        "未用 with_timeout 时公共头不应出现 Timeout：\n{hdr1}"
    );

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "首次 timeout 工程 split build");
    assert!(stats(&out1.stderr).1 >= 2);
    assert_eq!(run_exe(&exe), "1\n2\n");

    // 第一步首次使用 with_timeout（此前全工程没有任何 Timeout 实例）。
    std::fs::write(
        &a,
        "async fn quick(): i64 { 3 }\n\npub async fn aw(): i64 {\n    with_timeout(deadline_in(1000), quick()).await or -1i64\n}\n",
    )
    .expect("改 a.lx 加入 with_timeout 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "首次使用 with_timeout 后 split build");
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "首次使用 with_timeout 应只重编 A 与链接，公共头不变"
    );
    assert_eq!(run_exe(&exe), "3\n2\n");

    let cdir2 = dir.join("split-c2");
    let mut e2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e2.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir2)
        .arg(&main);
    with_build_env(&mut e2, &dir);
    run_ok(&mut e2, "首次使用 with_timeout 后 emit-c");
    let hdr2 = std::fs::read_to_string(cdir2.join("lx_prog.h")).expect("读修改后 lx_prog.h 失败");
    assert_eq!(hdr1, hdr2, "首次引入 Timeout 前后公共头应逐字节一致");
    let ua2 = std::fs::read_to_string(cdir2.join("u_a.c")).expect("读修改后 u_a.c 失败");
    let ub2 = std::fs::read_to_string(cdir2.join("u_b.c")).expect("读修改后 u_b.c 失败");
    assert!(
        ua2.contains("typedef struct Timeout") && ua2.contains("Result__i64__TTimeout"),
        "A 单元应注入 Timeout 与 Result<i64, Timeout> 定义"
    );
    assert!(
        !ub2.contains("Timeout"),
        "未使用 with_timeout 的 B 单元不应注入 Timeout 类型"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

fn codegen_stats(stderr: &[u8]) -> (usize, usize) {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .find(|l| l.starts_with("codegen-cache: "))
        .unwrap_or_else(|| panic!("stderr 里没有 codegen-cache 统计行：\n{text}"));
    let body = line.trim_start_matches("codegen-cache: ");
    let (hits, misses) = body
        .split_once(", ")
        .unwrap_or_else(|| panic!("统计行格式不对：{line}"));
    let hits = hits
        .strip_suffix(" hit")
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("hit 数解析失败：{line}"));
    let misses = misses
        .strip_suffix(" miss")
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("miss 数解析失败：{line}"));
    (hits, misses)
}

#[test]
fn split_reuses_codegen_cache_and_invalidates_on_edit() {
    let dir = temp_root("split-codegen-cache");
    write_split_project(&dir);
    let src = dir.join("proj").join("main.lx");
    let exe = dir.join(exe_name());

    // 首次构建：前端 + codegen 运行一次，产物写入 `.split` 缓存。
    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build").arg("--split").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut b1, &dir);
    b1.env("LX_CODEGEN_CACHE_STATS", "1");
    let out1 = run_ok(&mut b1, "首次 split build");
    assert_eq!(codegen_stats(&out1.stderr), (0, 1));
    assert_eq!(run_exe(&exe), "2\n12\n");

    // 未改源码：整份 split 产物命中，跳过前端；对象与链接也全命中（零 cc）。
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build").arg("--split").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut b2, &dir);
    b2.env("LX_CODEGEN_CACHE_STATS", "1");
    let out2 = run_ok(&mut b2, "热 split build");
    assert_eq!(codegen_stats(&out2.stderr), (1, 0));
    assert_eq!(
        stats(&out2.stderr).1,
        0,
        "热 split build 不应重编对象或链接"
    );
    assert_eq!(run_exe(&exe), "2\n12\n");

    // `--split --emit-c` 也走同一份缓存：命中时直接写出切分文件。
    let cdir = dir.join("cached-split");
    let mut e1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e1.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .arg(&src);
    with_build_env(&mut e1, &dir);
    e1.env("LX_CODEGEN_CACHE_STATS", "1");
    let out_e1 = run_ok(&mut e1, "split emit-c 命中 codegen 缓存");
    assert_eq!(codegen_stats(&out_e1.stderr), (1, 0));
    assert!(cdir.join("lx_prog.h").is_file());
    assert!(cdir.join("u_a.c").is_file());

    // 改 A：整份 split 缓存失效，重新跑前端+codegen，只重编 A 单元并链接。
    std::fs::write(
        dir.join("proj").join("a.lx"),
        "pub fn fa(n: i32): i32 {\n    n + 5\n}\n",
    )
    .expect("改 a.lx 失败");
    let mut b3 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b3.arg("build").arg("--split").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut b3, &dir);
    b3.env("LX_CODEGEN_CACHE_STATS", "1");
    let out3 = run_ok(&mut b3, "改 A 后 split build");
    assert_eq!(codegen_stats(&out3.stderr), (0, 1));
    assert_eq!(stats(&out3.stderr).1, 2, "改 A 应只重编 A 单元并重新链接");
    assert_eq!(run_exe(&exe), "6\n12\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn multi_file_build_auto_splits_and_opts_out() {
    let dir = temp_root("auto-split");
    write_split_project(&dir);
    let src = dir.join("proj").join("main.lx");
    let exe = dir.join(exe_name());
    let stdout = |o: &Output| String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
    let stderr = |o: &Output| String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n");

    // 多文件项目不加 --split 也自动切分（默认开箱获得模块级 .o 复用）。
    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut b1, &dir);
    b1.env("LX_CODEGEN_CACHE_STATS", "1");
    let out1 = run_ok(&mut b1, "多文件首次自动切分 build");
    assert!(
        stdout(&out1).contains("已切出"),
        "应自动切分：{}",
        stdout(&out1)
    );
    assert!(stderr(&out1).contains("自动启用 --split"));
    assert_eq!(run_exe(&exe), "2\n12\n");

    // 改 A 模块：自动切分下只重编 A 单元并重新链接（2 miss），前端整份重跑。
    std::fs::write(
        dir.join("proj").join("a.lx"),
        "pub fn fa(n: i32): i32 {\n    n + 5\n}\n",
    )
    .expect("改 a.lx 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut b2, &dir);
    b2.env("LX_CODEGEN_CACHE_STATS", "1");
    let out2 = run_ok(&mut b2, "改 A 后自动切分 build");
    assert_eq!(codegen_stats(&out2.stderr), (0, 1));
    assert_eq!(stats(&out2.stderr).1, 2, "改 A 应只重编 A 单元 + 链接");
    assert_eq!(run_exe(&exe), "6\n12\n");

    // 未改源码：codegen 整份切分缓存与对象/链接缓存全命中（零 cc、跳过前端）。
    let mut b3 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b3.arg("build").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut b3, &dir);
    b3.env("LX_CODEGEN_CACHE_STATS", "1");
    let out3 = run_ok(&mut b3, "自动切分热 build");
    assert_eq!(codegen_stats(&out3.stderr), (1, 0));
    assert_eq!(stats(&out3.stderr).1, 0);

    // 环境变量可强制回单文件构建。
    let mut off = Command::new(env!("CARGO_BIN_EXE_lx"));
    off.arg("build").arg(&src).arg("-o").arg(&exe);
    with_build_env(&mut off, &dir);
    off.env("LX_NO_AUTO_SPLIT", "1");
    let out_off = run_ok(&mut off, "LX_NO_AUTO_SPLIT build");
    assert!(!stdout(&out_off).contains("已切出"), "关闭后不应切分");
    assert!(stdout(&out_off).contains("已生成可执行文件"));
    assert_eq!(run_exe(&exe), "6\n12\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_global_decl_change_stays_out_of_public_header() {
    let dir = temp_root("split-globals");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::bump\nuse @b::fb\n\nfn main() {\n    println(bump())\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    std::fs::write(
        &a,
        "pub let mut g: i32 = 1\n\npub fn bump(): i32 {\n    g = g + 1\n    g\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    b1.env("LX_CODEGEN_CACHE_STATS", "1");
    let out1 = run_ok(&mut b1, "全局变量工程首次 split build");
    assert_eq!(codegen_stats(&out1.stderr), (0, 1));
    assert_eq!(run_exe(&exe), "2\n12\n");

    // 在 A 新增一个全局：全局声明按引用注入，公共头不变；除引用它的 A 单元外，
    // 只有持有存储/初始化代码的 `*entry` 单元随代码生成重编，其余模块全部命中。
    std::fs::write(
        &a,
        "pub let mut g: i32 = 1\npub let mut h: i32 = 5\n\npub fn bump(): i32 {\n    g = g + 1\n    h = h + 1\n    g + h\n}\n",
    )
    .expect("改 a.lx 新增全局失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    b2.env("LX_CODEGEN_CACHE_STATS", "1");
    let out2 = run_ok(&mut b2, "新增全局后 split build");
    assert_eq!(codegen_stats(&out2.stderr), (0, 1));
    assert_eq!(
        stats(&out2.stderr).1,
        3,
        "新增全局应只重编 A + *entry + 链接，不应牵动公共头与其余单元"
    );
    assert_eq!(run_exe(&exe), "8\n12\n");

    // 导出的公共头不再含任何全局槽/访问器声明；引用方单元顶部拿到 chunk。
    let cdir = dir.join("split-c");
    let mut e = Command::new(env!("CARGO_BIN_EXE_lx"));
    e.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .arg(&main);
    with_build_env(&mut e, &dir);
    run_ok(&mut e, "emit-c 检查公共头");
    let hdr = std::fs::read_to_string(cdir.join("lx_prog.h")).expect("读 lx_prog.h 失败");
    assert!(!hdr.contains("lx_gslot_a__g"), "公共头不应含全局槽 typedef");
    assert!(
        !hdr.contains("lx_gslot_a__h"),
        "公共头不应含新增全局槽 typedef"
    );
    assert!(
        !hdr.contains("lx_glob_a__h_ptr"),
        "公共头不应含全局访问器原型"
    );
    let ua = std::fs::read_to_string(cdir.join("u_a.c")).expect("读 u_a.c 失败");
    assert!(ua.contains("lx_gslot_a__h"), "A 单元应注入新增全局声明");
    assert!(
        ua.contains("lx_glob_a__h_ptr"),
        "A 单元应注入新增全局访问器原型"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_type_def_change_stays_out_of_public_header() {
    let dir = temp_root("split-types");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::bump\nuse @b::fb\n\nfn main() {\n    println(bump())\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    std::fs::write(
        &a,
        "pub struct Inner { pub v: i32 }\npub struct Pt { pub x: i32, pub inner: Inner }\n\npub fn bump(): i32 {\n    let p = Pt { x: 2, inner: Inner { v: 3 } }\n    p.x + p.inner.v\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    b1.env("LX_CODEGEN_CACHE_STATS", "1");
    let out1 = run_ok(&mut b1, "类型定义工程首次 split build");
    assert_eq!(codegen_stats(&out1.stderr), (0, 1));
    assert_eq!(run_exe(&exe), "5\n12\n");

    // 只改 A 模块内部的普通 struct（嵌套引用另一 struct）：类型 typedef 按引用
    // 注入到 A 单元，公共头不变，其余模块与 `*entry` 均命中，仅 A + 链接重来。
    std::fs::write(
        &a,
        "pub struct Inner { pub v: i32 }\npub struct Pt { pub x: i32, pub z: i32, pub inner: Inner }\n\npub fn bump(): i32 {\n    let p = Pt { x: 2, z: 4, inner: Inner { v: 3 } }\n    p.x + p.z + p.inner.v\n}\n",
    )
    .expect("改 a.lx 修改 struct 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    b2.env("LX_CODEGEN_CACHE_STATS", "1");
    let out2 = run_ok(&mut b2, "修改 struct 后 split build");
    assert_eq!(codegen_stats(&out2.stderr), (0, 1));
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "只改 A 内部普通 struct 应仅重编 A + 链接，不应牵动公共头与其余单元"
    );
    assert_eq!(run_exe(&exe), "9\n12\n");

    let cdir = dir.join("split-c");
    let mut e = Command::new(env!("CARGO_BIN_EXE_lx"));
    e.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .arg(&main);
    with_build_env(&mut e, &dir);
    run_ok(&mut e, "emit-c 检查类型 chunk");
    let hdr = std::fs::read_to_string(cdir.join("lx_prog.h")).expect("读 lx_prog.h 失败");
    assert!(!hdr.contains("a__Pt"), "公共头不应含只在 A 内使用的 struct");
    assert!(!hdr.contains("a__Inner"), "公共头不应含 A 的嵌套 struct");
    let ua = std::fs::read_to_string(cdir.join("u_a.c")).expect("读 u_a.c 失败");
    assert!(ua.contains("typedef struct a__Pt"), "A 单元应注入 Pt 定义");
    assert!(
        ua.contains("typedef struct a__Inner"),
        "A 单元应通过依赖闭包注入 Inner 定义"
    );
    let ub = std::fs::read_to_string(cdir.join("u_b.c")).expect("读 u_b.c 失败");
    assert!(
        !ub.contains("a__Pt"),
        "未引用 A 类型的 B 单元不应注入其定义"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_drop_glue_change_stays_out_of_public_header() {
    let dir = temp_root("split-glue");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::count\nuse @b::fb\n\nfn main() {\n    println(count())\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    std::fs::write(
        &a,
        "pub struct Bag { pub tag: str }\n\nimpl Bag {\n    fn drop() {\n        println(\"drop\")\n    }\n}\n\npub fn count(): usize {\n    let b = Bag { tag: \"abc\" }\n    b.tag.len()\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    b1.env("LX_CODEGEN_CACHE_STATS", "1");
    let out1 = run_ok(&mut b1, "drop glue 工程首次 split build");
    assert_eq!(codegen_stats(&out1.stderr), (0, 1));
    assert_eq!(run_exe(&exe), "drop\n3\n12\n");

    // 只改 A 内带用户 drop 的 struct（增加字段并改 drop 输出）：typedef 与
    // drop glue 都按引用注入 A 单元，公共头不变，其余单元与链接缓存全命中。
    std::fs::write(
        &a,
        "pub struct Bag { pub tag: str, pub extra: str }\n\nimpl Bag {\n    fn drop() {\n        println(\"drop2\")\n    }\n}\n\npub fn count(): usize {\n    let b = Bag { tag: \"abcd\", extra: \"xy\" }\n    b.tag.len() + b.extra.len()\n}\n",
    )
    .expect("改 a.lx 修改带 drop 的 struct 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    b2.env("LX_CODEGEN_CACHE_STATS", "1");
    let out2 = run_ok(&mut b2, "修改带 drop 的 struct 后 split build");
    assert_eq!(codegen_stats(&out2.stderr), (0, 1));
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "只改 A 内带 drop 的 struct 应仅重编 A + 链接，不应改动公共头"
    );
    assert_eq!(run_exe(&exe), "drop2\n6\n12\n");

    let cdir = dir.join("split-c");
    let mut e = Command::new(env!("CARGO_BIN_EXE_lx"));
    e.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .arg(&main);
    with_build_env(&mut e, &dir);
    run_ok(&mut e, "emit-c 检查 drop glue chunk");
    let hdr = std::fs::read_to_string(cdir.join("lx_prog.h")).expect("读 lx_prog.h 失败");
    assert!(
        !hdr.contains("a__Bag"),
        "公共头不应含只在 A 内使用的 struct"
    );
    assert!(
        !hdr.contains("lx_drop_a__Bag"),
        "公共头不应含 A 的 drop glue 原型/定义"
    );
    let ua = std::fs::read_to_string(cdir.join("u_a.c")).expect("读 u_a.c 失败");
    assert!(
        ua.contains("typedef struct a__Bag"),
        "A 单元应注入 Bag 定义"
    );
    assert!(
        ua.contains("static void lx_drop_a__Bag_skip"),
        "A 单元应注入 drop glue 定义"
    );
    assert!(
        ua.contains("a__Bag_drop("),
        "glue 调用的用户 drop 原型应由固定点解析带进 A 单元"
    );
    let ub = std::fs::read_to_string(cdir.join("u_b.c")).expect("读 u_b.c 失败");
    assert!(
        !ub.contains("a__Bag"),
        "未引用 A 的 B 单元不应注入其类型/glue"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_dyn_table_change_stays_out_of_public_header() {
    let dir = temp_root("split-dyn");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::count\nuse @a::owned\nuse @b::fb\n\nfn main() {\n    println(count())\n    println(owned())\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    std::fs::write(
        &a,
        "pub trait Shape {\n    fn area(&self): i64\n}\n\npub trait Labeled: Shape {\n    fn label(&self): i64\n}\n\npub struct Rect { w: i64 }\n\nimpl Shape for Rect {\n    fn area(&self): i64 { self.w }\n}\n\nimpl Labeled for Rect {\n    fn label(&self): i64 { 1 }\n}\n\npub fn count(): i64 {\n    let r = Rect { w: 4 }\n    let l: &dyn Labeled = &r\n    let s: &dyn Shape = l\n    s.area() + l.label()\n}\n\npub fn owned(): i64 {\n    let r = Rect { w: 3 }\n    let s: dyn Shape = r\n    s.area()\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    b1.env("LX_CODEGEN_CACHE_STATS", "1");
    let out1 = run_ok(&mut b1, "dyn 工程首次 split build");
    assert_eq!(codegen_stats(&out1.stderr), (0, 1));
    assert_eq!(run_exe(&exe), "5\n3\n12\n");

    // 只改 A 内 trait 签名与 impl（`Shape::area` 返回 i64→i32，impl 改输出
    // 值；保持行数不变避免全局站点表所在 `*entry` 单元因行号变化重编）：
    // vtable 布局、shim、调用 helper 都按引用注入 A 单元，公共头不变，其余
    // 单元与链接缓存全命中。
    std::fs::write(
        &a,
        "pub trait Shape {\n    fn area(&self): i32\n}\n\npub trait Labeled: Shape {\n    fn label(&self): i64\n}\n\npub struct Rect { w: i64 }\n\nimpl Shape for Rect {\n    fn area(&self): i32 { self.w as i32 }\n}\n\nimpl Labeled for Rect {\n    fn label(&self): i64 { 2 }\n}\n\npub fn count(): i64 {\n    let r = Rect { w: 4 }\n    let l: &dyn Labeled = &r\n    let s: &dyn Shape = l\n    s.area() as i64 + l.label()\n}\n\npub fn owned(): i64 {\n    let r = Rect { w: 3 }\n    let s: dyn Shape = r\n    s.area() as i64\n}\n",
    )
    .expect("改 a.lx 修改 trait impl 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    b2.env("LX_CODEGEN_CACHE_STATS", "1");
    let out2 = run_ok(&mut b2, "修改 dyn trait impl 后 split build");
    assert_eq!(codegen_stats(&out2.stderr), (0, 1));
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "只改 A 内 dyn trait/vtable 应仅重编 A + 链接，不应改动公共头"
    );
    assert_eq!(run_exe(&exe), "6\n3\n12\n");

    let cdir = dir.join("split-c");
    let mut e = Command::new(env!("CARGO_BIN_EXE_lx"));
    e.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .arg(&main);
    with_build_env(&mut e, &dir);
    run_ok(&mut e, "emit-c 检查 dyn chunk");
    let hdr = std::fs::read_to_string(cdir.join("lx_prog.h")).expect("读 lx_prog.h 失败");
    assert!(
        !hdr.contains("lx_vtable_a__"),
        "公共头不应含只在 A 内使用的 dyn vtable 结构体"
    );
    assert!(
        !hdr.contains("lx_dyn_a__"),
        "公共头不应含只在 A 内使用的 dyn 胖指针 typedef"
    );
    assert!(
        !hdr.contains("lx_vt_a__") && !hdr.contains("lx_vt_drop_Ta__Rect"),
        "公共头不应含 A 的 vtable 实例或 drop shim"
    );
    assert!(
        !hdr.contains("a__Rect"),
        "公共头不应含只在 A 内使用的具体类型"
    );
    let ua = std::fs::read_to_string(cdir.join("u_a.c")).expect("读 u_a.c 失败");
    assert!(
        ua.contains("typedef struct lx_vtable_a__Labeled") && ua.contains("} lx_dyn_a__Shape"),
        "A 单元应注入 dyn 前置 typedef 与 vtable 结构体"
    );
    assert!(
        ua.contains("lx_dyn_upcast_a__Labeled_a__Shape("),
        "A 单元应通过引用注入向上强转 helper"
    );
    assert!(
        ua.contains("lx_dyn_call_a__Labeled_label(")
            && ua.contains("lx_dyn_call_a__Shape_area(")
            && ua.contains("lx_dyn_drop_a__Shape("),
        "A 单元应注入 dyn 调用/析构 helper"
    );
    assert!(
        ua.contains("lx_vt_a__Labeled_Ta__Rect") && ua.contains("lx_vt_a__Shape_Ta__Rect"),
        "A 单元应注入具体 trait 的 vtable 实例"
    );
    assert!(
        ua.contains("lx_vt_drop_Ta__Rect("),
        "A 单元应注入对应具体类型的 vtable drop shim"
    );
    let ub = std::fs::read_to_string(cdir.join("u_b.c")).expect("读 u_b.c 失败");
    assert!(
        !ub.contains("lx_vtable_a__") && !ub.contains("lx_dyn_a__") && !ub.contains("a__Rect"),
        "未引用 A 的 B 单元不应注入其 dyn 声明与表"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_rawbuf_iter_change_stays_out_of_public_header() {
    let dir = temp_root("split-rawbuf");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "fn main() {\n    println(@a::iter_sum())\n    println(@a::raw_len())\n    println(@b::fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    std::fs::write(
        &a,
        "pub struct Item { pub v: i32 }\npub fn keep_f32(s: &[f32]): usize {\n    let mut v: Vec<f32> = Vec::new()\n    v.push(1.0)\n    let _ = v.pop()\n    s.len()\n}\npub fn keep_items(): usize {\n    let mut v: Vec<Item> = Vec::new()\n    v.push(Item { v: 0 })\n    v.len()\n}\npub fn iter_sum(): i32 {\n    let mut items: Vec<Item> = Vec::new()\n    items.push(Item { v: 2 })\n    items.push(Item { v: 4 })\n    let mut total = 0\n    for x in items.iter() { total = total + x.v }\n    total\n}\npub fn raw_len(): usize {\n    let mut b = RawBuf<f32>::with_capacity(2)\n    b.push(1.5)\n    b.push(2.5)\n    b.len()\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    b1.env("LX_CODEGEN_CACHE_STATS", "1");
    let out1 = run_ok(&mut b1, "rawbuf/iter 工程首次 split build");
    assert_eq!(codegen_stats(&out1.stderr), (0, 1));
    assert_eq!(run_exe(&exe), "6\n2\n12\n");

    // 只改 A：迭代元素从自定义 Item 换成 i64（`lx_iter_a__Item` 消失、
    // `lx_iter_i64` 出现），RawBuf 元素从 f32 换成 i64（对应 typedef 与
    // 运行时 helper 整组替换）。`keep_items` 保留 Vec<Item> 使用，且 f32/i64
    // 的 Vec/slice helper 本就在公共头里，所以公共头保留文本不变；保持行数
    // 不变；但局部变量类型变化会让集中放在 `*entry` 的 `lx_sites[]` 类型列
    // 变化，因此允许 `*entry` 合法重编（共 3 miss：A、`*entry`、链接），B 与
    // 其余单元和公共头仍命中。这些定义现在按引用注入 A 单元。
    std::fs::write(
        &a,
        "pub struct Item { pub v: i32 }\npub fn keep_f32(s: &[f32]): usize {\n    let mut v: Vec<f32> = Vec::new()\n    v.push(1.0)\n    let _ = v.pop()\n    s.len()\n}\npub fn keep_items(): usize {\n    let mut v: Vec<Item> = Vec::new()\n    v.push(Item { v: 0 })\n    v.len()\n}\npub fn iter_sum(): i32 {\n    let mut items: Vec<i64> = Vec::new()\n    items.push(2)\n    items.push(6)\n    let mut total: i64 = 0\n    for x in items.iter() { total = total + x }\n    total as i32\n}\npub fn raw_len(): usize {\n    let mut b = RawBuf<i64>::with_capacity(2)\n    b.push(3)\n    b.push(4)\n    b.len()\n}\n",
    )
    .expect("改 a.lx 修改 iter 元素与 RawBuf 类型失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    b2.env("LX_CODEGEN_CACHE_STATS", "1");
    let out2 = run_ok(&mut b2, "修改 iter/rawbuf 类型后 split build");
    assert_eq!(codegen_stats(&out2.stderr), (0, 1));
    assert_eq!(
        stats(&out2.stderr).1,
        3,
        "只改 A 内 iter/rawbuf 应仅重编 A + 全局站点表所在 *entry + 链接，不应改动公共头"
    );
    assert_eq!(run_exe(&exe), "8\n2\n12\n");

    let cdir = dir.join("split-c");
    let mut e = Command::new(env!("CARGO_BIN_EXE_lx"));
    e.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .arg(&main);
    with_build_env(&mut e, &dir);
    run_ok(&mut e, "emit-c 检查 rawbuf/iter chunk");
    let hdr = std::fs::read_to_string(cdir.join("lx_prog.h")).expect("读 lx_prog.h 失败");
    assert!(
        !hdr.contains("lx_rawbuf_f32") && !hdr.contains("lx_rawbuf_i64"),
        "公共头不应含只在 A 内实例化的 RawBuf typedef/helper"
    );
    assert!(
        !hdr.contains("lx_rawbuf_alloc") && !hdr.contains("lx_rawbuf_free"),
        "公共头不应含 RawBuf 运行时 alloc/free 与统计代码"
    );
    assert!(
        !hdr.contains("lx_iter_a__Item") && !hdr.contains("typedef struct { void *st; bool (*nx)"),
        "公共头不应含只在 A 内使用的迭代器句柄 typedef"
    );
    let ua = std::fs::read_to_string(cdir.join("u_a.c")).expect("读 u_a.c 失败");
    assert!(
        ua.contains("typedef struct lx_rawbuf_i64")
            && ua.contains("static void lx_rawbuf_i64_push(")
            && ua.contains("static int64_t lx_rawbuf_i64_len("),
        "A 单元应注入 RawBuf<i64> typedef 与 helper"
    );
    assert!(
        ua.contains("static void *lx_rawbuf_alloc(") && ua.contains("static void lx_rawbuf_free("),
        "A 单元应通过 helper 引用带出 RawBuf 运行时 chunk"
    );
    assert!(
        ua.contains("} lx_iter_i64;"),
        "A 单元应注入迭代器句柄 typedef"
    );
    assert!(
        !ua.contains("lx_rawbuf_f32") && !ua.contains("lx_iter_a__Item"),
        "修改后旧 iter/rawbuf 定义不应残留"
    );
    let ub = std::fs::read_to_string(cdir.join("u_b.c")).expect("读 u_b.c 失败");
    assert!(
        !ub.contains("lx_rawbuf_") && !ub.contains("lx_iter_"),
        "未引用 A 的 B 单元不应注入 RawBuf/迭代器定义"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_vec_slice_change_stays_out_of_public_header() {
    let dir = temp_root("split-vec");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "fn main() {\n    println(@a::sum_vec())\n    println(@a::slice_val())\n    println(@b::fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    std::fs::write(
        &a,
        "pub struct Bag { pub v: i32 }\npub fn sum_vec(): i32 {\n    let mut v: Vec<Bag> = Vec::new()\n    v.push(Bag { v: 2 })\n    v.push(Bag { v: 3 })\n    v.len() as i32 + v[0].v\n}\nfn len_slice(s: &[Bag]): i32 {\n    s.len() as i32\n}\npub fn slice_val(): i32 {\n    let arr = [Bag { v: 1 }, Bag { v: 9 }]\n    len_slice(&arr[..])\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    b1.env("LX_CODEGEN_CACHE_STATS", "1");
    let out1 = run_ok(&mut b1, "vec/slice 工程首次 split build");
    assert_eq!(codegen_stats(&out1.stderr), (0, 1));
    assert_eq!(run_exe(&exe), "4\n2\n12\n");

    // 只改 A：Vec 与切片元素类型从自定义 Bag 换成 f64（`lx_vec_Ta__Bag` /
    // `lx_slice_Ta__Bag` 整组 typedef+helper 替换为 f64 版本）；保持行数不变，
    // 公共头与 B/core 单元都应命中。
    std::fs::write(
        &a,
        "pub struct Bag { pub v: i32 }\npub fn sum_vec(): i32 {\n    let mut v: Vec<f64> = Vec::new()\n    v.push(2.0)\n    v.push(3.0)\n    v.len() as i32 + v[0] as i32\n}\nfn len_slice(s: &[f64]): i32 {\n    s.len() as i32\n}\npub fn slice_val(): i32 {\n    let arr: [f64; 2] = [1.0, 9.0]\n    len_slice(&arr[..])\n}\n",
    )
    .expect("改 a.lx 修改 Vec/slice 元素类型失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    b2.env("LX_CODEGEN_CACHE_STATS", "1");
    let out2 = run_ok(&mut b2, "修改 Vec/slice 元素类型后 split build");
    assert_eq!(codegen_stats(&out2.stderr), (0, 1));
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "只改 A 内 Vec/slice 应仅重编 A + 链接，不应改动公共头"
    );
    assert_eq!(run_exe(&exe), "4\n2\n12\n");

    let cdir = dir.join("split-c");
    let mut e = Command::new(env!("CARGO_BIN_EXE_lx"));
    e.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .arg(&main);
    with_build_env(&mut e, &dir);
    run_ok(&mut e, "emit-c 检查 vec/slice chunk");
    let hdr = std::fs::read_to_string(cdir.join("lx_prog.h")).expect("读 lx_prog.h 失败");
    assert!(
        !hdr.contains("Ta__Bag") && !hdr.contains("lx_vec_f64") && !hdr.contains("lx_slice_f64"),
        "公共头不应含只在 A 内使用的 Vec/slice typedef/helper"
    );
    assert!(
        !hdr.contains("static lx_vec_") && !hdr.contains("static lx_slice_"),
        "公共头不应含 Vec/slice 运行时 helper 定义"
    );
    let ua = std::fs::read_to_string(cdir.join("u_a.c")).expect("读 u_a.c 失败");
    assert!(
        ua.contains("typedef struct lx_vec_f64")
            && ua.contains("static inline void lx_vec_f64_push(")
            && ua.contains("static lx_vec_f64 lx_vec_f64_new("),
        "A 单元应注入 Vec<f64> typedef 与 helper"
    );
    assert!(
        ua.contains("typedef struct lx_slice_f64")
            && ua.contains("static lx_slice_f64 lx_slice_f64_range(")
            && ua.contains("static void lx_slice_f64_swap("),
        "A 单元应注入 slice<f64> typedef 与 helper"
    );
    assert!(
        !ua.contains("lx_vec_Ta__Bag") && !ua.contains("lx_slice_Ta__Bag"),
        "修改后旧 Bag 的 Vec/slice 定义不应残留"
    );
    let ub = std::fs::read_to_string(cdir.join("u_b.c")).expect("读 u_b.c 失败");
    assert!(
        !ub.contains("lx_vec_f64") && !ub.contains("lx_slice_f64") && !ub.contains("Ta__Bag"),
        "未引用 A 的 B 单元不应注入 Vec/slice 定义"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_map_runtime_change_stays_out_of_public_header() {
    let dir = temp_root("split-map");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "fn main() {\n    println(@a::map_val())\n    println(@b::fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    let a_bag = "copy struct Bag { pub v: i32 }\nimpl Eq for Bag {\n    fn eq(&self, other: &Bag): bool { self.v == other.v }\n}\nimpl Hash for Bag {\n    fn hash(&self, seed: u64): u64 { self.v.hash(seed) }\n}\npub fn map_val(): i32 {\n    let mut m: Map<Bag, i32> = Map::new()\n    m.insert(Bag { v: 5 }, 7)\n    m.get_or(Bag { v: 5 }, 0)\n}\n";
    std::fs::write(&a, a_bag).expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    b1.env("LX_CODEGEN_CACHE_STATS", "1");
    let out1 = run_ok(&mut b1, "map 工程首次 split build");
    assert_eq!(codegen_stats(&out1.stderr), (0, 1));
    assert_eq!(run_exe(&exe), "7\n12\n");

    // 修改前：具名键 Bag 的键 helper 与 Map 运行时只进 A 单元，不进公共头。
    let cdir0 = dir.join("split-c0");
    let mut e0 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e0.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir0)
        .arg(&main);
    with_build_env(&mut e0, &dir);
    run_ok(&mut e0, "emit-c 检查具名键 map chunk");
    let hdr0 = std::fs::read_to_string(cdir0.join("lx_prog.h")).expect("读 lx_prog.h 失败");
    assert!(
        !hdr0.contains("lx_map_Ta__Bag")
            && !hdr0.contains("lx_hash_Ta__Bag")
            && !hdr0.contains("lx_eq_Ta__Bag")
            && !hdr0.contains("static lx_map_"),
        "公共头不应含只在 A 内使用的 Map 运行时与具名键 helper"
    );
    let ua0 = std::fs::read_to_string(cdir0.join("u_a.c")).expect("读 u_a.c 失败");
    assert!(
        ua0.contains("typedef struct lx_map_Ta__Bag_i32")
            && ua0.contains("static uint64_t lx_hash_Ta__Bag(")
            && ua0.contains("static int lx_eq_Ta__Bag(")
            && ua0.contains("static lx_map_Ta__Bag_i32 lx_map_Ta__Bag_i32_new("),
        "A 单元应注入 Bag 键 helper 与 Map 运行时"
    );

    // 只改 A：Map 键从自定义 Bag 换成 f64（`lx_hash_Ta__Bag` / `lx_map_Ta__Bag_i32`
    // 整组 key helper 与运行时替换为 f64 版本）；保持行数不变，公共头与 B/core 单元都应命中。
    std::fs::write(
        &a,
        "copy struct Bag { pub v: i32 }\nimpl Eq for Bag {\n    fn eq(&self, other: &Bag): bool { self.v == other.v }\n}\nimpl Hash for Bag {\n    fn hash(&self, seed: u64): u64 { self.v.hash(seed) }\n}\npub fn map_val(): i32 {\n    let mut m: Map<f64, i32> = Map::new()\n    m.insert(5.0, 7)\n    m.get_or(5.0, 0)\n}\n",
    )
    .expect("改 a.lx 修改 Map 键类型失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    b2.env("LX_CODEGEN_CACHE_STATS", "1");
    let out2 = run_ok(&mut b2, "修改 Map 键类型后 split build");
    assert_eq!(codegen_stats(&out2.stderr), (0, 1));
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "只改 A 内 Map 键类型应仅重编 A + 链接，不应改动公共头"
    );
    assert_eq!(run_exe(&exe), "7\n12\n");

    let cdir = dir.join("split-c");
    let mut e = Command::new(env!("CARGO_BIN_EXE_lx"));
    e.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .arg(&main);
    with_build_env(&mut e, &dir);
    run_ok(&mut e, "emit-c 检查 map chunk");
    let hdr = std::fs::read_to_string(cdir.join("lx_prog.h")).expect("读 lx_prog.h 失败");
    assert!(
        !hdr.contains("Ta__Bag")
            && !hdr.contains("lx_map_f64")
            && !hdr.contains("lx_hash_Ta__Bag")
            && !hdr.contains("lx_hash_f64")
            && !hdr.contains("lx_eq_f64"),
        "公共头不应含只在 A 内使用的 Map 运行时与键 helper"
    );
    assert!(
        !hdr.contains("static lx_map_") && !hdr.contains("static uint64_t lx_hash_"),
        "公共头不应含 Map 运行时或键 helper 定义"
    );
    let ua = std::fs::read_to_string(cdir.join("u_a.c")).expect("读 u_a.c 失败");
    assert!(
        ua.contains("typedef struct lx_map_f64_i32")
            && ua.contains("static uint64_t lx_hash_f64(")
            && ua.contains("static int lx_eq_f64(")
            && ua.contains("static lx_map_f64_i32 lx_map_f64_i32_new(")
            && ua.contains("static void lx_map_f64_i32_clear("),
        "A 单元应注入 f64 键 helper 与 Map 运行时"
    );
    assert!(
        !ua.contains("lx_map_Ta__Bag") && !ua.contains("lx_hash_Ta__Bag"),
        "修改后旧 Bag 的 Map 运行时与键 helper 不应残留"
    );
    let ub = std::fs::read_to_string(cdir.join("u_b.c")).expect("读 u_b.c 失败");
    assert!(
        !ub.contains("lx_map_f64")
            && !ub.contains("lx_hash_f64")
            && !ub.contains("lx_eq_f64")
            && !ub.contains("Ta__Bag"),
        "未引用 A 的 B 单元不应注入 Map 运行时与键 helper"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_json_pat_helper_stays_out_of_public_header() {
    let dir = temp_root("split-json");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "fn main() {\n    println(@a::check())\n    println(@b::fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    std::fs::write(
        &a,
        "use core::json::Json\npub fn check(): i32 {\n    let j: Json = { \"user\": \"lx\", \"age\": 1 }\n    match &j {\n        { \"user\": \"lx\", .. } => 1,\n        _ => 0,\n    }\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    b1.env("LX_CODEGEN_CACHE_STATS", "1");
    let out1 = run_ok(&mut b1, "json 工程首次 split build");
    assert_eq!(codegen_stats(&out1.stderr), (0, 1));
    assert_eq!(run_exe(&exe), "1\n12\n");

    // 只改 A：Json 对象模式匹配的 key 从 user 改成 name；公共头与 B/core 单元都应命中。
    std::fs::write(
        &a,
        "use core::json::Json\npub fn check(): i32 {\n    let j: Json = { \"name\": \"lx\", \"age\": 1 }\n    match &j {\n        { \"name\": \"lx\", .. } => 1,\n        _ => 0,\n    }\n}\n",
    )
    .expect("改 a.lx 修改 JSON 匹配 key 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    b2.env("LX_CODEGEN_CACHE_STATS", "1");
    let out2 = run_ok(&mut b2, "修改 JSON 匹配 key 后 split build");
    assert_eq!(codegen_stats(&out2.stderr), (0, 1));
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "只改 A 内 JSON 模式匹配应仅重编 A + 链接，不应改动公共头"
    );
    assert_eq!(run_exe(&exe), "1\n12\n");

    let cdir = dir.join("split-c");
    let mut e = Command::new(env!("CARGO_BIN_EXE_lx"));
    e.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .arg(&main);
    with_build_env(&mut e, &dir);
    run_ok(&mut e, "emit-c 检查 json_pat chunk");
    let hdr = std::fs::read_to_string(cdir.join("lx_prog.h")).expect("读 lx_prog.h 失败");
    assert!(
        !hdr.contains("lx_json_pat_obj_") && !hdr.contains("core__json__Json"),
        "公共头不应含 JSON 模式匹配辅助及被其引用的 Json 类型"
    );
    let ua = std::fs::read_to_string(cdir.join("u_a.c")).expect("读 u_a.c 失败");
    assert!(
        ua.contains("static inline const core__json__Json *lx_json_pat_obj_get(")
            && ua.contains("static inline bool lx_json_pat_obj_only(")
            && ua.contains("typedef struct core__json__Json {"),
        "A 单元应注入 JSON 模式匹配辅助及依赖的 Json 类型"
    );
    let ub = std::fs::read_to_string(cdir.join("u_b.c")).expect("读 u_b.c 失败");
    assert!(
        !ub.contains("lx_json_pat_obj_") && !ub.contains("core__json__Json"),
        "未引用 JSON 模式匹配的 B 单元不应注入辅助或 Json 类型"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_ffi_vec_copy_helpers_stay_out_of_public_header() {
    // 第十三批：C 返回 Vec<T> 的逐元素深拷贝 helper 按引用注入使用方单元，
    // 公共头只保留 extern 声明及其直接引用的 lx_ffi_vec_view 视图 typedef。
    let dir = temp_root("split-ffivec");
    let p = dir.join("proj");
    std::fs::create_dir_all(p.join("ffi")).expect("建工程目录失败");
    std::fs::write(
        p.join("lx.toml"),
        "[package]\nname = \"split_ffivec\"\n\n[[bin]]\nname = \"app\"\npath = \"main.lx\"\n\n[[ffi]]\nsource = \"ffi/adapter.c\"\n",
    )
    .expect("写 lx.toml 失败");
    std::fs::write(
        p.join("ffi/adapter.c"),
        "#include <stdint.h>\n#include <stddef.h>\ntypedef struct { const void *data; int64_t len; } LxVecView;\nstatic int32_t s13_ints[2] = {1, 2};\nstatic double s13_floats[3] = {1.5, 2.5, 3.5};\nLxVecView s13_get_ints(void) { return (LxVecView){ s13_ints, 2 }; }\nLxVecView s13_get_floats(void) { return (LxVecView){ s13_floats, 3 }; }\n",
    )
    .expect("写 adapter.c 失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::fa\nuse @b::fb\n\nfn main() {\n    println(fa())\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    std::fs::write(
        &a,
        "#[ffi(symbol = \"s13_get_ints\")]\nextern fn get_ints(): Vec<i32>;\n#[ffi(symbol = \"s13_get_floats\")]\nextern fn get_floats(): Vec<f64>;\n\npub fn fa(): usize {\n    let v = get_ints()\n    v.len()\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "FFI Vec 工程首次 split build");
    assert!(stats(&out1.stderr).1 >= 2);
    assert_eq!(run_exe(&exe), "2\n12\n");

    // 只改 A 的函数体（从调用返回 Vec<i32> 改为调用已声明的返回 Vec<f64>）：
    // 公共头里的 extern 声明不变，A 单元与链接重编，B/core 单元命中对象缓存。
    std::fs::write(
        &a,
        "#[ffi(symbol = \"s13_get_ints\")]\nextern fn get_ints(): Vec<i32>;\n#[ffi(symbol = \"s13_get_floats\")]\nextern fn get_floats(): Vec<f64>;\n\npub fn fa(): usize {\n    let v = get_floats()\n    v.len()\n}\n",
    )
    .expect("改 a.lx 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "切换 FFI Vec 返回元素类型后 split build");
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "只改 A 函数体应仅重编 A + 链接，公共头不变"
    );
    assert_eq!(run_exe(&exe), "3\n12\n");

    let cdir = dir.join("split-c");
    let mut e = Command::new(env!("CARGO_BIN_EXE_lx"));
    e.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .arg(&main);
    with_build_env(&mut e, &dir);
    run_ok(&mut e, "emit-c 检查 ffi vec chunk");
    let hdr = std::fs::read_to_string(cdir.join("lx_prog.h")).expect("读 lx_prog.h 失败");
    assert!(
        !hdr.contains("lx_ffi_vec_")
            && !hdr.contains("s13_get_")
            && !hdr.contains("lx_vec_i32")
            && !hdr.contains("lx_vec_f64"),
        "公共头不应含 FFI extern 声明、视图 typedef、拷贝 helper 或 Vec 类型"
    );
    let ua = std::fs::read_to_string(cdir.join("u_a.c")).expect("读 u_a.c 失败");
    assert!(
        ua.contains("extern lx_ffi_vec_view s13_get_floats(void);")
            && !ua.contains("s13_get_ints")
            && ua.contains("typedef struct { const void *data; int64_t len; } lx_ffi_vec_view;")
            && ua.contains("static lx_vec_f64 lx_ffi_vec_copy_f64(")
            && ua.contains("typedef struct lx_vec_f64 {"),
        "A 单元应只注入其当前引用的 extern 声明、视图 typedef、f64 拷贝 helper 与 Vec 类型"
    );
    assert!(
        !ua.contains("lx_ffi_vec_copy_i32("),
        "A 单元已不再调用 i32 返回，不应注入未引用的 i32 拷贝 helper"
    );
    let ub = std::fs::read_to_string(cdir.join("u_b.c")).expect("读 u_b.c 失败");
    assert!(
        !ub.contains("lx_ffi_vec_") && !ub.contains("s13_get_") && !ub.contains("lx_vec_f64"),
        "未引用 FFI Vec 返回的 B 单元不应注入 extern 声明、helper 或 Vec 类型"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_ffi_signature_change_stays_out_of_public_header() {
    // 第十四批：FFI extern C 声明按符号拆 chunk 注入真正调用它的单元；改 FFI
    // 签名（含返回类型从 Vec<T> 变为标量、符号改名）不应改动公共头。
    let dir = temp_root("split-ffiext");
    let p = dir.join("proj");
    std::fs::create_dir_all(p.join("ffi")).expect("建工程目录失败");
    std::fs::write(
        p.join("lx.toml"),
        "[package]\nname = \"split_ffiext\"\n\n[[bin]]\nname = \"app\"\npath = \"main.lx\"\n\n[[ffi]]\nsource = \"ffi/adapter.c\"\n",
    )
    .expect("写 lx.toml 失败");
    std::fs::write(
        p.join("ffi/adapter.c"),
        "#include <stdint.h>\n#include <stddef.h>\ntypedef struct { const void *data; int64_t len; } LxVecView;\nstatic int32_t s14_ints[2] = {1, 2};\nLxVecView s14_get_ints(void) { return (LxVecView){ s14_ints, 2 }; }\nint32_t s14_count(void) { return 7; }\n",
    )
    .expect("写 adapter.c 失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::fa\nuse @b::fb\n\nfn main() {\n    println(fa())\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    std::fs::write(
        &a,
        "#[ffi(symbol = \"s14_get_ints\")]\nextern fn get_ints(): Vec<i32>;\n\npub fn fa(): i32 {\n    let v = get_ints()\n    if v.len() == 2 { 2 } else { 0 }\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let cdir1 = dir.join("split-c1");
    let mut e1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e1.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir1)
        .arg(&main);
    with_build_env(&mut e1, &dir);
    run_ok(&mut e1, "FFI extern 工程初始 emit-c");
    let hdr1 = std::fs::read_to_string(cdir1.join("lx_prog.h")).expect("读初始 lx_prog.h 失败");
    assert!(
        !hdr1.contains("s14_get_ints") && !hdr1.contains("lx_ffi_vec_"),
        "公共头不应含 FFI extern 声明与视图 typedef"
    );
    let ua1 = std::fs::read_to_string(cdir1.join("u_a.c")).expect("读初始 u_a.c 失败");
    assert!(
        ua1.contains("extern lx_ffi_vec_view s14_get_ints(void);")
            && ua1.contains("static lx_vec_i32 lx_ffi_vec_copy_i32("),
        "A 单元应注入 extern 声明与 Vec<i32> 拷贝 helper"
    );

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "FFI extern 工程首次 split build");
    assert!(stats(&out1.stderr).1 >= 2);
    assert_eq!(run_exe(&exe), "2\n12\n");

    // 改 A：extern 符号改名且返回类型从 Vec<i32> 变成 i32；fa 签名不变。
    std::fs::write(
        &a,
        "#[ffi(symbol = \"s14_count\")]\nextern fn count(): i32;\n\npub fn fa(): i32 {\n    count()\n}\n",
    )
    .expect("改 a.lx 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "改 FFI 签名后 split build");
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "改 A 的 FFI 声明应仅重编 A + 链接，公共头不变"
    );
    assert_eq!(run_exe(&exe), "7\n12\n");

    let cdir2 = dir.join("split-c2");
    let mut e2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e2.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir2)
        .arg(&main);
    with_build_env(&mut e2, &dir);
    run_ok(&mut e2, "FFI extern 工程修改后 emit-c");
    let hdr2 = std::fs::read_to_string(cdir2.join("lx_prog.h")).expect("读修改后 lx_prog.h 失败");
    assert_eq!(hdr1, hdr2, "改 FFI 声明前后公共头应逐字节一致");
    assert!(
        !hdr2.contains("s14_count") && !hdr2.contains("s14_get_ints"),
        "公共头不应含修改后的 FFI extern 声明"
    );
    let ua2 = std::fs::read_to_string(cdir2.join("u_a.c")).expect("读修改后 u_a.c 失败");
    assert!(
        ua2.contains("extern int32_t s14_count(void);")
            && !ua2.contains("s14_get_ints")
            && !ua2.contains("lx_ffi_vec_"),
        "A 单元应只注入修改后的标量 extern 声明，不再带旧声明或 FFI Vec 辅助"
    );
    let ub2 = std::fs::read_to_string(cdir2.join("u_b.c")).expect("读修改后 u_b.c 失败");
    assert!(
        !ub2.contains("s14_") && !ub2.contains("lx_ffi_vec_"),
        "B 单元不应注入 FFI extern 声明"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_public_header_layout_ignores_dyn_feature_presence() {
    // 第十五批：切分模式下各功能 chunk 的占位符无条件发射，公共头行结构不随
    // “某功能最后一次使用被删掉”变化。这里 A 先使用 &dyn Shape（触发 dyn
    // forward/typedef/tables/async 占位符），再把整段 dyn 定义删掉：公共头应
    // 逐字节一致，只有 A 单元与链接重编（dyn 类型不产生清理站点，不牵动站点表）。
    let dir = temp_root("split-stable-header");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::fa\nuse @b::fb\n\nfn main() {\n    println(fa())\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    let a_dyn = "trait Shape {\n    fn area(&self): i32\n}\n\nstruct Circle { r: i32 }\n\nimpl Shape for Circle {\n    fn area(&self): i32 {\n        self.r\n    }\n}\n\nstruct Holder { s: &dyn Shape }\n\npub fn fa(): i64 {\n    let c = Circle { r: 3 }\n    let h = Holder { s: &c }\n    h.s.area() as i64\n}\n";
    let a_plain = "pub fn fa(): i64 {\n    9\n}\n";
    std::fs::write(&a, a_dyn).expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let cdir1 = dir.join("split-c1");
    let mut e1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e1.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir1)
        .arg(&main);
    with_build_env(&mut e1, &dir);
    run_ok(&mut e1, "dyn 功能初始 emit-c");
    let hdr1 = std::fs::read_to_string(cdir1.join("lx_prog.h")).expect("读初始 lx_prog.h 失败");
    assert!(
        !hdr1.contains("/*__LX_") && !hdr1.contains("lx_dyn_a__Shape"),
        "公共头不应残留占位符或 A 的 dyn 类型"
    );
    let ua1 = std::fs::read_to_string(cdir1.join("u_a.c")).expect("读初始 u_a.c 失败");
    assert!(
        ua1.contains("lx_dyn_a__Shape") && ua1.contains("lx_vtable_a__Shape"),
        "A 单元应注入 dyn 前后置 typedef 与表"
    );

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "dyn 功能首次 split build");
    assert!(stats(&out1.stderr).1 >= 2);
    assert_eq!(run_exe(&exe), "3\n12\n");

    std::fs::write(&a, a_plain).expect("改 a.lx 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "删掉 dyn 功能后 split build");
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "删除 A 的 dyn 定义应仅重编 A + 链接，公共头行结构不变"
    );
    assert_eq!(run_exe(&exe), "9\n12\n");

    let cdir2 = dir.join("split-c2");
    let mut e2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e2.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir2)
        .arg(&main);
    with_build_env(&mut e2, &dir);
    run_ok(&mut e2, "dyn 功能移除后 emit-c");
    let hdr2 = std::fs::read_to_string(cdir2.join("lx_prog.h")).expect("读修改后 lx_prog.h 失败");
    assert_eq!(hdr1, hdr2, "dyn 功能有无不应改变公共头文本");
    let ua2 = std::fs::read_to_string(cdir2.join("u_a.c")).expect("读修改后 u_a.c 失败");
    assert!(
        !ua2.contains("lx_dyn_a__Shape") && !ua2.contains("lx_vtable_a__Shape"),
        "移除后 A 单元不应再注入 dyn 类型"
    );
    let ub2 = std::fs::read_to_string(cdir2.join("u_b.c")).expect("读 u_b.c 失败");
    assert!(
        !ub2.contains("lx_dyn_a__Shape") && !ub2.contains("lx_vtable_a__Shape"),
        "B 单元不应注入 A 的 dyn 类型"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_ffi_callback_helpers_stay_out_of_public_header() {
    // 第十六批：FFI 回调调用点静态槽、cfn trampoline 与保活回调适配器按引用
    // 注入使用方单元；删掉 A 的全部回调用法后公共头不变，只重编 A 与链接。
    let dir = temp_root("split-fficb");
    let p = dir.join("proj");
    std::fs::create_dir_all(p.join("ffi")).expect("建工程目录失败");
    std::fs::write(
        p.join("lx.toml"),
        "[package]\nname = \"split_fficb\"\n\n[[bin]]\nname = \"app\"\npath = \"main.lx\"\n\n[[ffi]]\nsource = \"ffi/adapter.c\"\n",
    )
    .expect("写 lx.toml 失败");
    std::fs::write(
        p.join("ffi/adapter.c"),
        "#include <stdint.h>\ntypedef int32_t (*Cb)(int32_t);\nint32_t s16_call(Cb cb, int32_t x) { return cb(x); }\nstatic int32_t s16_inc(int32_t x) { return x + 1; }\nint32_t s16_run_nested(int32_t (*cb)(Cb, int32_t), int32_t x) { return cb(s16_inc, x); }\n",
    )
    .expect("写 adapter.c 失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::fa\nuse @b::fb\n\nfn main() {\n    println(fa())\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    let a_cb = "#[ffi(symbol = \"s16_call\")]\nextern fn call_cb(cb: fn(i32): i32, x: i32): i32;\n#[ffi(symbol = \"s16_run_nested\")]\nextern fn run_nested(cb: fn(fn(i32): i32, i32): i32, x: i32): i32;\nfn apply(f: fn(i32): i32, x: i32): i32 {\n    f(x) + 1\n}\npub fn fa(): i64 {\n    let base = 10\n    let a = call_cb((x: i32) => x + base, 5)\n    let h: FfiCallback<fn(i32): i32> = ffi_cb_keep((x: i32) => x + base)\n    ffi_cb_release(h)\n    let b = run_nested(apply, 5)\n    (a + b) as i64\n}\n";
    let a_plain = "pub fn fa(): i64 {\n    9\n}\n";
    std::fs::write(&a, a_cb).expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let cdir1 = dir.join("split-c1");
    let mut e1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e1.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir1)
        .arg(&main);
    with_build_env(&mut e1, &dir);
    run_ok(&mut e1, "FFI 回调工程初始 emit-c");
    let hdr1 = std::fs::read_to_string(cdir1.join("lx_prog.h")).expect("读初始 lx_prog.h 失败");
    assert!(
        !hdr1.contains("/*__LX_")
            && !hdr1.contains("lx_ffi_cb_slot_")
            && !hdr1.contains("lx_cfn_tramp_")
            && !hdr1.contains("lx_ffi_keep_cb_"),
        "公共头不应含 FFI 回调槽/trampoline/保活适配器或占位符残留"
    );
    let ua1 = std::fs::read_to_string(cdir1.join("u_a.c")).expect("读初始 u_a.c 失败");
    assert!(
        ua1.contains("static lx_closure lx_ffi_cb_slot_1;")
            && ua1.contains("lx_cfn_tramp_")
            && ua1.contains("lx_ffi_keep_cb_save_s1(")
            && ua1.contains("lx_ffi_keep_cb_adapters_s1["),
        "A 单元应注入调用点槽、cfn trampoline 与保活适配器"
    );
    let ub1 = std::fs::read_to_string(cdir1.join("u_b.c")).expect("读初始 u_b.c 失败");
    assert!(
        !ub1.contains("lx_ffi_cb_slot_")
            && !ub1.contains("lx_cfn_tramp_")
            && !ub1.contains("lx_ffi_keep_cb_"),
        "B 单元不应注入 FFI 回调辅助"
    );

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "FFI 回调工程首次 split build");
    assert!(stats(&out1.stderr).1 >= 2);
    assert_eq!(run_exe(&exe), "22\n12\n");

    std::fs::write(&a, a_plain).expect("改 a.lx 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "删掉 FFI 回调后 split build");
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "删除 A 的 FFI 回调用法应仅重编 A + 链接，公共头不变"
    );
    assert_eq!(run_exe(&exe), "9\n12\n");

    let cdir2 = dir.join("split-c2");
    let mut e2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e2.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir2)
        .arg(&main);
    with_build_env(&mut e2, &dir);
    run_ok(&mut e2, "删掉 FFI 回调后 emit-c");
    let hdr2 = std::fs::read_to_string(cdir2.join("lx_prog.h")).expect("读修改后 lx_prog.h 失败");
    assert_eq!(hdr1, hdr2, "FFI 回调用法有无不应改变公共头文本");
    let ua2 = std::fs::read_to_string(cdir2.join("u_a.c")).expect("读修改后 u_a.c 失败");
    assert!(
        !ua2.contains("lx_ffi_cb_slot_")
            && !ua2.contains("lx_cfn_tramp_")
            && !ua2.contains("lx_ffi_keep_cb_"),
        "删除后 A 单元不应再注入 FFI 回调辅助"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_ord_prototypes_stay_out_of_public_header() {
    // 第十七批：`impl Ord for P {}` 的 `lx_ord_<P>` 原型按引用注入各单元，
    // 定义仍在 `*inst` 单元；删掉 A 的 Ord 类型后公共头不变，只重编 A、`*inst`
    // 与重新链接，B/core 全部命中。
    let dir = temp_root("split-ordproto");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    std::fs::write(
        p.join("lx.toml"),
        "[package]\nname = \"split_ordproto\"\n\n[[bin]]\nname = \"app\"\npath = \"main.lx\"\n",
    )
    .expect("写 lx.toml 失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::fa\nuse @b::fb\n\nfn main() {\n    println(fa())\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    let a_ord = "struct Bag {\n    v: i32\n}\n\nimpl Ord for Bag {}\n\npub fn fa(): i64 {\n    let a = Bag { v: 1 }\n    let b = Bag { v: 2 }\n    if a < b {\n        3\n    } else {\n        4\n    }\n}\n";
    let a_plain = "pub fn fa(): i64 {\n    9\n}\n";
    std::fs::write(&a, a_ord).expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let cdir1 = dir.join("split-c1");
    let mut e1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e1.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir1)
        .arg(&main);
    with_build_env(&mut e1, &dir);
    run_ok(&mut e1, "Ord 工程初始 emit-c");
    let hdr1 = std::fs::read_to_string(cdir1.join("lx_prog.h")).expect("读初始 lx_prog.h 失败");
    assert!(
        !hdr1.contains("/*__LX_") && !hdr1.contains("lx_ord_"),
        "公共头不应含 lx_ord_ 原型或占位符残留"
    );
    let ua1 = std::fs::read_to_string(cdir1.join("u_a.c")).expect("读初始 u_a.c 失败");
    assert!(
        ua1.contains("int lx_ord_a__Bag(const a__Bag *a, const a__Bag *b);"),
        "A 单元应注入 lx_ord_a__Bag 原型"
    );
    let ub1 = std::fs::read_to_string(cdir1.join("u_b.c")).expect("读初始 u_b.c 失败");
    assert!(!ub1.contains("lx_ord_"), "B 单元不应注入 Ord 原型");
    let ui1 = std::fs::read_to_string(cdir1.join("u_inst_ord_a__Bag.c"))
        .expect("读初始 Ord 实例单元失败");
    assert!(
        ui1.contains("int lx_ord_a__Bag(const a__Bag *a, const a__Bag *b) {"),
        "Ord 定义应落在按类型细化的 *inst:ord 单元"
    );
    let ubad = cdir1.join("u_inst.c");
    assert!(
        !ubad.exists() || !std::fs::read_to_string(&ubad).unwrap().contains("lx_ord_"),
        "普通 *inst 单元不应再混入 Ord 定义"
    );

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "Ord 工程首次 split build");
    assert!(stats(&out1.stderr).1 >= 2);
    assert_eq!(run_exe(&exe), "3\n12\n");

    std::fs::write(&a, a_plain).expect("改 a.lx 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "删掉 Ord 类型后 split build");
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "删除 A 的 Ord 类型应仅重编 A 与移除细化 Ord 单元，公共头不变"
    );
    assert_eq!(run_exe(&exe), "9\n12\n");

    let cdir2 = dir.join("split-c2");
    let mut e2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e2.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir2)
        .arg(&main);
    with_build_env(&mut e2, &dir);
    run_ok(&mut e2, "删掉 Ord 类型后 emit-c");
    let hdr2 = std::fs::read_to_string(cdir2.join("lx_prog.h")).expect("读修改后 lx_prog.h 失败");
    assert_eq!(hdr1, hdr2, "Ord 类型有无不应改变公共头文本");
    let ua2 = std::fs::read_to_string(cdir2.join("u_a.c")).expect("读修改后 u_a.c 失败");
    let ub2 = std::fs::read_to_string(cdir2.join("u_b.c")).expect("读修改后 u_b.c 失败");
    assert!(
        !ua2.contains("lx_ord_") && !ub2.contains("lx_ord_"),
        "删除后各单元不应再出现 Ord 原型或定义"
    );
    assert!(
        !cdir2.join("u_inst_ord_a__Bag.c").exists(),
        "删除后细化 Ord 单元文件不应再生成"
    );
    let stale_ord_units: Vec<_> = std::fs::read_dir(&cdir2)
        .expect("读 split-c2 目录失败")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.contains("inst_ord"))
        .collect();
    assert!(
        stale_ord_units.is_empty(),
        "split-c2 不应残留 Ord 实例单元：{stale_ord_units:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_first_async_function_keeps_public_header_stable() {
    // 公共头固定骨架：从纯同步工程首次新增 async 函数（poll_cache 由空变非空）
    // 不应多出/少掉空行改动 lx_prog.h，只重编所属模块并重新链接。
    let dir = temp_root("split-first-async");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::fa\nuse @b::fb\n\nfn main() {\n    println(fa())\n    println(fb())\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    std::fs::write(&a, "pub fn fa(): i32 { 1 }\n").expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(): i32 { 2 }\n").expect("写 b.lx 失败");

    let cdir1 = dir.join("c1");
    let mut e1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e1.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir1)
        .arg(&main);
    with_build_env(&mut e1, &dir);
    run_ok(&mut e1, "首次同步工程 emit-c");
    let hdr1 = std::fs::read_to_string(cdir1.join("lx_prog.h")).expect("读初始 lx_prog.h 失败");

    let exe = dir.join(exe_name());
    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    run_ok(&mut b1, "首次构建");
    assert_eq!(run_exe(&exe), "1\n2\n");

    std::fs::write(
        &a,
        "pub fn fa(): i32 { 1 }\n\npub async fn slow(): i64 {\n    yield_now().await\n    2\n}\n",
    )
    .expect("给 a.lx 新增 async 函数失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "新增首个 async 函数后构建");
    let (h2, m2) = stats(&out2.stderr);
    assert_eq!(m2, 2, "只应重编 A 单元并重新链接：hit={h2} miss={m2}");
    assert!(h2 >= 2, "其余单元应命中：hit={h2}");
    assert_eq!(run_exe(&exe), "1\n2\n");

    let cdir2 = dir.join("c2");
    let mut e2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e2.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir2)
        .arg(&main);
    with_build_env(&mut e2, &dir);
    run_ok(&mut e2, "新增 async 后 emit-c");
    let hdr2 = std::fs::read_to_string(cdir2.join("lx_prog.h")).expect("读修改后 lx_prog.h 失败");
    assert_eq!(hdr1, hdr2, "同步工程首次出现 async 函数不应改变公共头文本");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_site_count_change_keeps_runtime_and_public_header_stable() {
    // 清理站点数量变化只应改动站点表所在根单元与真正改动的模块，
    // 不再改 `lx_rt.h` 的宏常量把全部单元对象缓存打掉。
    let dir = temp_root("split-site-count");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::fa\nuse @b::fb\n\nfn main() {\n    println(fa())\n    println(fb())\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    let a_base = "pub struct Bag { pub tag: str }\n\nimpl Bag {\n    fn drop() {\n    }\n}\n\npub fn fa(): i32 {\n    let b = Bag { tag: \"a\" }\n    b.tag.len() as i32\n}\n";
    std::fs::write(&a, &a_base).expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(): i32 { 2 }\n").expect("写 b.lx 失败");

    let cdir1 = dir.join("c1");
    let mut e1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e1.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir1)
        .arg(&main);
    with_build_env(&mut e1, &dir);
    run_ok(&mut e1, "站点工程初始 emit-c");
    let rt_h1 = std::fs::read_to_string(cdir1.join("lx_rt.h")).expect("读初始 lx_rt.h 失败");
    let rt_c1 = std::fs::read_to_string(cdir1.join("lx_rt.c")).expect("读初始 lx_rt.c 失败");
    let prog_h1 = std::fs::read_to_string(cdir1.join("lx_prog.h")).expect("读初始 lx_prog.h 失败");

    let exe = dir.join(exe_name());
    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    run_ok(&mut b1, "站点工程首次构建");
    assert_eq!(run_exe(&exe), "1\n2\n");

    std::fs::write(
        &a,
        "pub struct Bag { pub tag: str }\n\nimpl Bag {\n    fn drop() {\n    }\n}\n\npub fn fa(): i32 {\n    let b = Bag { tag: \"a\" }\n    let r = RawBuf<f32>::with_capacity(2)\n    (b.tag.len() + r.len()) as i32\n}\n",
    )
    .expect("给 a.lx 增加清理站点失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "站点数量变化后构建");
    let (h2, m2) = stats(&out2.stderr);
    assert_eq!(
        m2, 3,
        "站点数变化只应重编 A、站点表所在根单元并重新链接：hit={h2} miss={m2}"
    );
    assert!(h2 >= 2, "B/core 等未改单元应命中：hit={h2}");
    assert_eq!(run_exe(&exe), "1\n2\n");

    let cdir2 = dir.join("c2");
    let mut e2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e2.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir2)
        .arg(&main);
    with_build_env(&mut e2, &dir);
    run_ok(&mut e2, "站点变化后 emit-c");
    let rt_h2 = std::fs::read_to_string(cdir2.join("lx_rt.h")).expect("读修改后 lx_rt.h 失败");
    let rt_c2 = std::fs::read_to_string(cdir2.join("lx_rt.c")).expect("读修改后 lx_rt.c 失败");
    let prog_h2 =
        std::fs::read_to_string(cdir2.join("lx_prog.h")).expect("读修改后 lx_prog.h 失败");
    assert_eq!(rt_h1, rt_h2, "清理站点数量不应改变 lx_rt.h");
    assert_eq!(rt_c1, rt_c2, "清理站点数量不应改变 lx_rt.c");
    assert_eq!(prog_h1, prog_h2, "清理站点数量不应改变 lx_prog.h");
    let root2 = std::fs::read_to_string(cdir2.join("u_root.c")).expect("读修改后 u_root.c 失败");
    assert!(
        root2.contains("lx_site_count =")
            && root2.contains("lx_site lx_sites[] =")
            && root2.contains("RawBuf<float>"),
        "新的站点表与计数应落在根单元，供跨单元 extern 引用"
    );
    assert!(
        !rt_h2.contains("LX_SITE_COUNT"),
        "运行库公共头不应再出现会随站点数变化的 LX_SITE_COUNT 宏"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_generic_function_instances_are_separate_units() {
    // 泛型实例细化：同一泛型函数的不同具体类型各自一个 `*inst` 单元；
    // 删除某一类型的调用只移除该实例，别的实例单元对象缓存继续命中。
    let dir = temp_root("split-generic-inst");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::fa\nuse @b::fb\n\nfn main() {\n    println(fa())\n    println(fb())\n}\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(
        p.join("a.lx"),
        "pub fn id<T>(x: T): T { x }\n\npub fn fa(): i32 { id(1) }\n",
    )
    .expect("写 a.lx 失败");
    let b = p.join("b.lx");
    std::fs::write(
        &b,
        "use @a::id\n\npub fn fb(): i64 { let x: i64 = 2; id(x) }\n",
    )
    .expect("写 b.lx 失败");

    let cdir1 = dir.join("c1");
    let mut e1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e1.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir1)
        .arg(&main);
    with_build_env(&mut e1, &dir);
    run_ok(&mut e1, "泛型实例工程初始 emit-c");
    let ci32 = cdir1.join("u_inst_fn_a__id__i32.c");
    let ci64 = cdir1.join("u_inst_fn_a__id__i64.c");
    assert!(
        ci32.is_file() && ci64.is_file(),
        "两个具体类型应各占一个细化实例单元"
    );
    let hdr1 = std::fs::read_to_string(cdir1.join("lx_prog.h")).expect("读初始 lx_prog.h 失败");

    let exe = dir.join(exe_name());
    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    run_ok(&mut b1, "泛型实例工程首次构建");
    assert_eq!(run_exe(&exe), "1\n2\n");

    std::fs::write(&b, "pub fn fb(): i64 { 2 }\n").expect("删除 b 的 i64 实例调用失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "删除 i64 实例后构建");
    let (h2, m2) = stats(&out2.stderr);
    assert_eq!(
        m2, 2,
        "只应重编 B 单元并重新链接，i32 实例应命中：hit={h2} miss={m2}"
    );
    assert!(h2 >= 2, "其余单元应命中对象缓存：hit={h2}");
    assert_eq!(run_exe(&exe), "1\n2\n");

    let cdir2 = dir.join("c2");
    let mut e2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e2.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir2)
        .arg(&main);
    with_build_env(&mut e2, &dir);
    run_ok(&mut e2, "删除 i64 实例后 emit-c");
    assert!(cdir2.join("u_inst_fn_a__id__i32.c").is_file());
    assert!(
        !cdir2.join("u_inst_fn_a__id__i64.c").exists(),
        "不再实例化的 i64 单元不应继续生成"
    );
    let hdr2 = std::fs::read_to_string(cdir2.join("lx_prog.h")).expect("读修改后 lx_prog.h 失败");
    assert_eq!(hdr1, hdr2, "增删泛型实例不应改变公共头");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_tuple_to_string_helpers_stay_out_of_public_header() {
    // 第十八批：元组 `to_string` 辅助（含嵌套元组递归依赖）改为完整 static
    // 定义 chunk 按引用注入使用方单元，公共头不再留原型，定义也不再落最后一个单元。
    // 删掉 A 的元组打印后公共头不变，只重编 A 与重新链接。
    let dir = temp_root("split-tuple-to-string");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    std::fs::write(
        p.join("lx.toml"),
        "[package]\nname = \"split_tuple_to_string\"\n\n[[bin]]\nname = \"app\"\npath = \"main.lx\"\n",
    )
    .expect("写 lx.toml 失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::fa\nuse @b::fb\n\nfn main() {\n    println(fa())\n    println(fb(2))\n}\n",
    )
    .expect("写 main.lx 失败");
    let a = p.join("a.lx");
    let a_tuple = "pub fn fa(): i64 {\n    let t = ((1, 2), 3)\n    println(t)\n    7\n}\n";
    let a_plain = "pub fn fa(): i64 {\n    9\n}\n";
    std::fs::write(&a, a_tuple).expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), "pub fn fb(n: i32): i32 {\n    n + 10\n}\n")
        .expect("写 b.lx 失败");
    let exe = dir.join(exe_name());

    let cdir1 = dir.join("split-c1");
    let mut e1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e1.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir1)
        .arg(&main);
    with_build_env(&mut e1, &dir);
    run_ok(&mut e1, "元组 to_string 工程初始 emit-c");
    let hdr1 = std::fs::read_to_string(cdir1.join("lx_prog.h")).expect("读初始 lx_prog.h 失败");
    assert!(
        !hdr1.contains("/*__LX_")
            && !hdr1.contains("lx_tup_i32_i32_to_string")
            && !hdr1.contains("lx_tup_ti32_i32_i32_to_string"),
        "公共头不应含元组 to_string 辅助或占位符残留"
    );
    let ua1 = std::fs::read_to_string(cdir1.join("u_a.c")).expect("读初始 u_a.c 失败");
    assert!(
        ua1.contains("static lx_str lx_tup_i32_i32_to_string(lx_tup_i32_i32 v) {")
            && ua1.contains("static lx_str lx_tup_ti32_i32_i32_to_string(lx_tup_ti32_i32_i32 v) {")
            && ua1.contains("lx_tup_i32_i32_to_string(v.f0)"),
        "A 单元应注入内层与外层元组 to_string 完整定义（含嵌套依赖）"
    );
    let ub1 = std::fs::read_to_string(cdir1.join("u_b.c")).expect("读初始 u_b.c 失败");
    assert!(
        !ub1.contains("lx_tup_"),
        "B 单元不应注入元组 to_string 辅助"
    );

    let mut b1 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b1.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b1, &dir);
    let out1 = run_ok(&mut b1, "元组 to_string 工程首次 split build");
    assert!(stats(&out1.stderr).1 >= 2);
    assert_eq!(run_exe(&exe), "((1, 2), 3)\n7\n12\n");

    std::fs::write(&a, a_plain).expect("改 a.lx 失败");
    let mut b2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    b2.arg("build")
        .arg("--split")
        .arg(&main)
        .arg("-o")
        .arg(&exe);
    with_build_env(&mut b2, &dir);
    let out2 = run_ok(&mut b2, "删掉元组打印后 split build");
    assert_eq!(
        stats(&out2.stderr).1,
        2,
        "删除 A 的元组打印应仅重编 A 与链接，公共头不变"
    );
    assert_eq!(run_exe(&exe), "9\n12\n");

    let cdir2 = dir.join("split-c2");
    let mut e2 = Command::new(env!("CARGO_BIN_EXE_lx"));
    e2.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir2)
        .arg(&main);
    with_build_env(&mut e2, &dir);
    run_ok(&mut e2, "删掉元组打印后 emit-c");
    let hdr2 = std::fs::read_to_string(cdir2.join("lx_prog.h")).expect("读修改后 lx_prog.h 失败");
    assert_eq!(hdr1, hdr2, "元组打印有无不应改变公共头文本");
    let ua2 = std::fs::read_to_string(cdir2.join("u_a.c")).expect("读修改后 u_a.c 失败");
    let ub2 = std::fs::read_to_string(cdir2.join("u_b.c")).expect("读修改后 u_b.c 失败");
    assert!(
        !ua2.contains("lx_tup_") && !ub2.contains("lx_tup_"),
        "删除后 A/B 单元不应再出现元组 to_string 辅助"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_iterator_next_symbols_stay_in_owning_unit() {
    let dir = temp_root("split-iter-nx");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let main = p.join("main.lx");
    std::fs::write(
        &main,
        "use @a::fa\nuse @b::sum\n\nfn main() {\n    println(fa())\n    println(sum())\n}\n",
    )
    .expect("写 main.lx 失败");
    let iter_body = |name: &str, pre: &str| -> String {
        format!(
            "pub fn {name}(): i32 {{\n    let mut v: Vec<i32> = Vec::new()\n    v.push({pre})\n    v.push({pre} + 1)\n    let mut s: i32 = 0\n    for x in v.iter() {{\n        s += x\n    }}\n    s\n}}\n"
        )
    };
    std::fs::write(p.join("a.lx"), iter_body("fa", "1")).expect("写 a.lx 失败");
    std::fs::write(p.join("b.lx"), iter_body("sum", "4")).expect("写 b.lx 失败");

    let cdir = dir.join("split-c");
    let mut b = Command::new(env!("CARGO_BIN_EXE_lx"));
    b.arg("build")
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .arg(&main);
    with_build_env(&mut b, &dir);
    run_ok(&mut b, "split iter emit-c");

    let read = |name: &str| std::fs::read_to_string(cdir.join(name)).expect("读切分 C 文件失败");
    let a_c = read("u_a.c");
    let b_c = read("u_b.c");
    let header = read("lx_prog.h");
    let nx_name = |c: &str, what: &str| -> String {
        let line = c
            .lines()
            .find(|l| l.contains("static bool lx_is_") && l.contains("_nx(void *p"))
            .unwrap_or_else(|| panic!("{what} 缺少单元内 static _nx 定义:\n{c}"));
        line.split("static bool ")
            .nth(1)
            .and_then(|x| x.split('(').next())
            .unwrap_or_else(|| panic!("解析 _nx 符号失败：{line}"))
            .to_string()
    };
    let nx_a = nx_name(&a_c, "u_a.c");
    let nx_b = nx_name(&b_c, "u_b.c");
    assert!(nx_a.ends_with("_nx"), "A 迭代器 next 符号异常：{nx_a}");
    assert!(nx_b.ends_with("_nx"), "B 迭代器 next 符号异常：{nx_b}");
    assert_ne!(
        nx_a, nx_b,
        "两个单元各自实例化 Vec<i32> 迭代器应为各自单元内的独立 static 符号"
    );
    assert!(
        !header.contains("_nx(") && !header.contains("lx_is_"),
        "公共头不应出现迭代器状态/next：\n{header}"
    );
    for entry in std::fs::read_dir(&cdir).expect("列切分目录失败") {
        let path = entry.expect("读目录项失败").path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with("u_inst") {
            let text = std::fs::read_to_string(&path).expect("读 inst C 文件失败");
            assert!(
                !text.contains("_nx(") && !text.contains("lx_is_"),
                "共享 inst 单元不应承载泛型迭代器 {name}"
            );
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}
