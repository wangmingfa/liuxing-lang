//! 增量编译第十九批回归：前端按顶层模块 sema 体检查缓存。
//!
//! - 首次构建 miss，第二次未改源码全部 hit；
//! - 改单模块函数体只让该模块 miss，其余顶层模块（含内嵌 core）命中，产物与关闭缓存一致；
//! - 改根文件函数体不使任何顶层模块失效；
//! - 改函数签名/默认值（接口指纹变化）让全部模块失效并重新检查；
//! - 模块里的借用诊断命中缓存后仍原样指回原文件位置。
//! - 根文件直接项的缓存 span 以项起点为基准：项上方插/删行后仍命中且位置正确。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-fe-cache-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    dir
}

fn with_fe_env(cmd: &mut Command, root: &Path) {
    cmd.env("LX_FRONTEND_CACHE_DIR", root.join("fe-cache"))
        .env("LX_FRONTEND_CACHE_STATS", "1")
        .env("LX_NO_CODEGEN_CACHE", "1")
        .env("LX_NO_BUILD_CACHE", "1")
        .env("LX_BUILD_CACHE_DIR", root.join("build-cache"))
        .env("LX_RT_CACHE_DIR", root.join("rt-cache"));
}

fn parse_stats(stderr: &[u8]) -> Option<(usize, usize)> {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .find(|l| l.starts_with("frontend-parse-cache: "))?;
    let body = line.trim_start_matches("frontend-parse-cache: ");
    let (hits, misses) = body.split_once(", ").expect("parse 统计行格式不对");
    let hits = hits.strip_suffix(" hit")?.parse().ok()?;
    let misses = misses.strip_suffix(" miss")?.parse().ok()?;
    Some((hits, misses))
}

fn fe_stats(stderr: &[u8]) -> (usize, usize) {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .find(|l| l.starts_with("frontend-cache: "))
        .unwrap_or_else(|| panic!("stderr 里没有 frontend-cache 统计行：\n{text}"));
    let body = line.trim_start_matches("frontend-cache: ");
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

fn emit_c(cmd: &mut Command, what: &str) -> Output {
    let out = cmd.output().expect("启动 lx 失败");
    assert!(
        out.status.success(),
        "{what} 失败：\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn build_cmd(src: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_lx"));
    c.arg("build").arg(src).arg("--emit-c");
    c
}

fn read_c(src: &Path) -> String {
    let c = src.with_extension("c");
    std::fs::read_to_string(&c).unwrap_or_else(|e| panic!("读 {} 失败：{e}", c.display()))
}

fn write_project(dir: &Path) -> PathBuf {
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    std::fs::write(
        p.join("main.lx"),
        "use @a::go\n\nfn main() {\n    println(go())\n}\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(
        p.join("a.lx"),
        "use @b::add\n\npub fn go(): i32 {\n    add(x = 4)\n}\n",
    )
    .expect("写 a.lx 失败");
    std::fs::write(
        p.join("b.lx"),
        "pub fn add(x~: i32, y~: i32 = 5): i32 {\n    x + y\n}\n",
    )
    .expect("写 b.lx 失败");
    p.join("main.lx")
}

#[test]
fn frontend_cache_hits_and_per_module_invalidation() {
    let dir = temp_root("per-module");
    let src = write_project(&dir);

    // 首次构建：core / a / b 三个顶层模块都 miss。
    let mut c1 = build_cmd(&src);
    with_fe_env(&mut c1, &dir);
    let out1 = emit_c(&mut c1, "首次 build");
    let (h1, m1) = fe_stats(&out1.stderr);
    assert_eq!(h1, 0, "首次不应有命中：{h1}/{m1}");
    assert!(
        m1 >= 4,
        "core + a + b + 根直接项应至少 4 个 miss：{h1}/{m1}"
    );
    let (ph1, pm1) = parse_stats(&out1.stderr).expect("首次应有 parse 统计行");
    assert_eq!(ph1, 0, "首次 parse 不应有命中：{ph1}/{pm1}");
    assert!(
        pm1 >= 3,
        "首次 parse 至少 core/a/b/根 各片段 miss：{ph1}/{pm1}"
    );

    // 未改源码再构建：全部命中，生成的 C 与关闭前端缓存逐字一致。
    let mut c2 = build_cmd(&src);
    with_fe_env(&mut c2, &dir);
    let out2 = emit_c(&mut c2, "热 build");
    let (h2, m2) = fe_stats(&out2.stderr);
    assert_eq!(m2, 0, "未改源码不应有 miss：{h2}/{m2}");
    assert!(h2 >= 4, "应命中模块与根直接项：{h2}/{m2}");
    let (ph2, pm2) = parse_stats(&out2.stderr).expect("热构建应有 parse 统计行");
    assert_eq!(pm2, 0, "未改源码不应有 parse miss：{ph2}/{pm2}");
    assert!(ph2 >= 3, "应有 parse 命中：{ph2}/{pm2}");
    let cached_c = read_c(&src);

    let mut full = build_cmd(&src);
    with_fe_env(&mut full, &dir);
    full.env("LX_NO_FRONTEND_CACHE", "1");
    let out_full = emit_c(&mut full, "关闭前端缓存 build");
    assert_eq!(fe_stats(&out_full.stderr), (0, 0), "关闭缓存统计应为 0/0");
    assert!(
        parse_stats(&out_full.stderr).is_none(),
        "关闭缓存不应有 parse 统计行"
    );
    assert_eq!(read_c(&src), cached_c, "命中缓存产物应与全量一致");

    // 只改 b.lx 函数体（签名不变）：只有 b miss，a 与 core 命中。
    let b = dir.join("proj").join("b.lx");
    std::fs::write(
        &b,
        "pub fn add(x~: i32, y~: i32 = 5): i32 {\n    x + y + 1\n}\n",
    )
    .expect("改 b.lx 失败");
    let mut c3 = build_cmd(&src);
    with_fe_env(&mut c3, &dir);
    let out3 = emit_c(&mut c3, "改 b 后 build");
    let (h3, m3) = fe_stats(&out3.stderr);
    assert_eq!(m3, 1, "只应重查 b 模块：{h3}/{m3}");
    assert_eq!(h3, 5, "a / core / lx / 根项应命中：{h3}/{m3}");
    let (ph3, pm3) = parse_stats(&out3.stderr).expect("改 b 后应有 parse 统计行");
    assert_eq!(pm3, 1, "只应重解析 b 源文件片段：{ph3}/{pm3}");
    assert_eq!(ph3 + pm3, ph1 + pm1, "parse 片段总数应保持不变");
    let edited_c = read_c(&src);
    let mut full2 = build_cmd(&src);
    with_fe_env(&mut full2, &dir);
    full2.env("LX_NO_FRONTEND_CACHE", "1");
    emit_c(&mut full2, "改 b 后关闭缓存 build");
    assert_eq!(read_c(&src), edited_c, "改 b 后缓存产物应与全量一致");
    assert!(edited_c.contains("+ 1"), "生成的 C 应体现新的函数体");

    // 只改根文件函数体：根直接项缓存 miss，三个模块继续全部命中；
    // parse 缓存也只重析根文件片段。
    let main = dir.join("proj").join("main.lx");
    std::fs::write(
        &main,
        "use @a::go\n\nfn main() {\n    println(go() + 7)\n}\n",
    )
    .expect("改 main.lx 失败");
    let mut c4 = build_cmd(&src);
    with_fe_env(&mut c4, &dir);
    let out4 = emit_c(&mut c4, "改根文件后 build");
    let (h4, m4) = fe_stats(&out4.stderr);
    assert_eq!(m4, 1, "改根文件函数体只应让根直接项 miss：{h4}/{m4}");
    assert_eq!(h4, 5, "core / lx / a / b / 未改根项都应命中：{h4}/{m4}");
    let (ph4, pm4) = parse_stats(&out4.stderr).expect("改根文件后应有 parse 统计行");
    assert_eq!(pm4, 1, "只应重解析根文件片段：{ph4}/{pm4}");
    assert_eq!(ph4 + pm4, ph1 + pm1, "parse 片段总数应保持不变");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frontend_cache_interface_change_invalidates_all_modules() {
    let dir = temp_root("interface");
    let src = write_project(&dir);
    let b = dir.join("proj").join("b.lx");

    let mut c1 = build_cmd(&src);
    with_fe_env(&mut c1, &dir);
    emit_c(&mut c1, "首次 build");

    // 改默认参数值（接口指纹的一部分）：依赖 b 接口的模块失效；core 不依赖 b
    // 继续命中；根直接项也缓存命中。
    std::fs::write(
        &b,
        "pub fn add(x~: i32, y~: i32 = 10): i32 {\n    x + y\n}\n",
    )
    .expect("改 b.lx 签名失败");
    let mut c2 = build_cmd(&src);
    with_fe_env(&mut c2, &dir);
    let out2 = emit_c(&mut c2, "改接口后 build");
    let (h2, m2) = fe_stats(&out2.stderr);
    assert_eq!(m2, 2, "b 自身与依赖 b 接口的 a 应重查：{h2}/{m2}");
    assert_eq!(h2, 4, "core / lx 与根直接项不应受影响：{h2}/{m2}");
    let cached_c = read_c(&src);

    let mut full = build_cmd(&src);
    with_fe_env(&mut full, &dir);
    full.env("LX_NO_FRONTEND_CACHE", "1");
    emit_c(&mut full, "关闭缓存 build");
    assert_eq!(read_c(&src), cached_c);

    // 再次构建恢复全命中。
    let mut c3 = build_cmd(&src);
    with_fe_env(&mut c3, &dir);
    let out3 = emit_c(&mut c3, "再次 build");
    let (h3, m3) = fe_stats(&out3.stderr);
    assert_eq!(m3, 0);
    assert!(h3 >= 4);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frontend_cache_replays_borrow_diagnostics_with_original_span() {
    let dir = temp_root("diag");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let src = p.join("main.lx");
    std::fs::write(
        &src,
        "use @bad::oops\n\nfn main() {\n    println(oops())\n}\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(
        p.join("bad.lx"),
        "pub fn oops(): i32 {\n    let mut x = 1\n    let r = &x\n    x = 2\n    *r\n}\n",
    )
    .expect("写 bad.lx 失败");

    let run = || {
        let mut c = build_cmd(&src);
        with_fe_env(&mut c, &dir);
        let out = c.output().expect("启动 lx 失败");
        let text = String::from_utf8_lossy(&out.stderr).to_string();
        (out.status.success(), text)
    };

    let (ok1, err1) = run();
    assert!(!ok1, "首次构建应失败：{err1}");
    assert_eq!(fe_stats(err1.as_bytes()).0, 0);
    assert!(err1.contains("LX0217"), "首次应报借用冲突：\n{err1}");
    assert!(
        err1.contains("bad.lx:3:13"),
        "诊断应指回 bad.lx 原位置：\n{err1}"
    );

    let (ok2, err2) = run();
    assert!(!ok2, "命中缓存后仍应失败：{err2}");
    let (h2, m2) = fe_stats(err2.as_bytes());
    assert_eq!(m2, 0, "命中缓存不应重查模块：{h2}/{m2}");
    assert!(h2 >= 2, "应有模块命中：{h2}/{m2}");
    assert!(err2.contains("LX0217"), "命中缓存应重放诊断：\n{err2}");
    assert!(
        err2.contains("bad.lx:3:13"),
        "命中缓存的诊断 span 应还原到原文件：\n{err2}"
    );
    let body = |s: &str| {
        s.lines()
            .filter(|l| {
                !l.starts_with("frontend-cache: ") && !l.starts_with("frontend-parse-cache: ")
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(
        body(&err1),
        body(&err2),
        "命中缓存的诊断文本应与首次完整检查一致"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frontend_cache_replays_generic_trait_instances() {
    let dir = temp_root("trait-inst");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let src = p.join("main.lx");
    std::fs::write(
        &src,
        "trait Maker<T> {\n    type Out\n    fn make(&self): Self::Out\n}\n\nstruct Boxer<T> { v: T }\n\nimpl<T> Maker<T> for Boxer<T> {\n    type Out = T\n    fn make(&self): T { self.v }\n}\n\nfn main() {\n    let om: dyn Maker<i64, Out = i64> = Boxer { v: 12 as i64 }\n    println(om.make())\n}\n",
    )
    .expect("写 main.lx 失败");

    let mut c1 = build_cmd(&src);
    with_fe_env(&mut c1, &dir);
    emit_c(&mut c1, "首次 build");
    let first_c = read_c(&src);

    // 命中缓存时会跳过 main 体，但缓存的 dyn_refs 仍引用 `Maker<i64>`；
    // 懒注册的泛型 trait 实例必须随缓存重放，否则对象安全检查误报 LX0263。
    let mut c2 = build_cmd(&src);
    with_fe_env(&mut c2, &dir);
    let out2 = emit_c(&mut c2, "命中缓存 build");
    let (_, m2) = fe_stats(&out2.stderr);
    assert_eq!(m2, 0, "第二次构建应全部命中前端缓存");
    assert_eq!(read_c(&src), first_c, "缓存命中产物应与首次一致");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frontend_cache_root_declarations_invalidate_independently() {
    let dir = temp_root("root-granular");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let src = p.join("main.lx");
    std::fs::write(
        &src,
        "use @a::go\n\nfn helper(x~: i32, y~: i32 = 5): i32 {\n    x + y\n}\n\nfn other(): i32 {\n    9\n}\n\nfn main() {\n    println(go() + helper(x = 2) + other())\n}\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(p.join("a.lx"), "pub fn go(): i32 {\n    helper(x = 1)\n}\n")
        .expect("写 a.lx 失败");

    let mut c1 = build_cmd(&src);
    with_fe_env(&mut c1, &dir);
    let out1 = emit_c(&mut c1, "首次 build");
    let (h1, m1) = fe_stats(&out1.stderr);
    assert_eq!(h1, 0, "首次不应命中：{h1}/{m1}");
    assert!(m1 >= 6, "core + a + 根声明项应分别 miss：{h1}/{m1}");
    let total = h1 + m1;
    let first_c = read_c(&src);

    // 只改 `other` 函数体：只有它一个根声明 key miss，`helper` / `main` / a / core 都命中。
    std::fs::write(
        &src,
        "use @a::go\n\nfn helper(x~: i32, y~: i32 = 5): i32 {\n    x + y\n}\n\nfn other(): i32 {\n    10\n}\n\nfn main() {\n    println(go() + helper(x = 2) + other())\n}\n",
    )
    .expect("改 other 失败");
    let mut c2 = build_cmd(&src);
    with_fe_env(&mut c2, &dir);
    let out2 = emit_c(&mut c2, "只改 other 后 build");
    let (h2, m2) = fe_stats(&out2.stderr);
    assert_eq!(m2, 1, "改 other 函数体只应让 other 根声明 miss：{h2}/{m2}");
    assert_eq!(h2 + 1, total, "其他根声明 / a / core 应命中：{h2}/{m2}");
    assert_ne!(read_c(&src), first_c, "产物应体现 other 改动");

    // 改 `helper` 默认值（接口指纹变化）：helper 自身、引用它的根声明 main、
    // 以及引用它的模块 a 重查；无关根声明 other 与 core 继续命中。
    std::fs::write(
        &src,
        "use @a::go\n\nfn helper(x~: i32, y~: i32 = 10): i32 {\n    x + y\n}\n\nfn other(): i32 {\n    10\n}\n\nfn main() {\n    println(go() + helper(x = 2) + other())\n}\n",
    )
    .expect("改 helper 默认值失败");
    let mut c3 = build_cmd(&src);
    with_fe_env(&mut c3, &dir);
    let out3 = emit_c(&mut c3, "改 helper 接口后 build");
    let (h3, m3) = fe_stats(&out3.stderr);
    assert_eq!(
        m3, 3,
        "应只重查 helper / main 根声明与引用它的模块 a：{h3}/{m3}"
    );
    assert_eq!(h3 + 3, total, "other 与 core 应命中：{h3}/{m3}");
    let (ph3, pm3) = parse_stats(&out3.stderr).expect("改根文件后应有 parse 统计行");
    assert_eq!(pm3, 1, "根文件源码变化只重析根片段：{ph3}/{pm3}");

    // 只改模块 a 的实现（接口不变）：只有 a 重查，根文件 main 继续命中。
    std::fs::write(
        p.join("a.lx"),
        "pub fn go(): i32 {\n    helper(x = 1) + 1\n}\n",
    )
    .expect("改 a 实现失败");
    let mut c4 = build_cmd(&src);
    with_fe_env(&mut c4, &dir);
    let out4 = emit_c(&mut c4, "改 a 实现后 build");
    let (h4, m4) = fe_stats(&out4.stderr);
    assert_eq!(m4, 1, "模块实现变更只应重查 a：{h4}/{m4}");
    assert_eq!(h4 + 1, total, "根声明与 core 应继续命中：{h4}/{m4}");

    // 改模块 a 的接口（新增带默认值的形参，调用方源码不变）：a、根级
    // `use @a::go` 与引用 `go` 的根声明 main 重查；helper/other/core 仍命中。
    std::fs::write(
        p.join("a.lx"),
        "pub fn go(z~: i32 = 0): i32 {\n    helper(x = 1) + z\n}\n",
    )
    .expect("改 a 接口失败");
    let mut c5 = build_cmd(&src);
    with_fe_env(&mut c5, &dir);
    let out5 = emit_c(&mut c5, "改 a 接口后 build");
    let (h5, m5) = fe_stats(&out5.stderr);
    assert_eq!(
        m5, 3,
        "a、根 use 与引用其接口的根声明 main 应重查：{h5}/{m5}"
    );
    assert_eq!(h5 + 3, total, "helper/other/core 应继续命中：{h5}/{m5}");
    let (ph5, pm5) = parse_stats(&out5.stderr).expect("改 a 接口后应有 parse 统计行");
    assert_eq!(pm5, 1, "只改 a 源文件应只重析 a 片段：{ph5}/{pm5}");
    let cached_c = read_c(&src);

    let mut full = build_cmd(&src);
    with_fe_env(&mut full, &dir);
    full.env("LX_NO_FRONTEND_CACHE", "1");
    emit_c(&mut full, "关闭缓存 build");
    assert_eq!(read_c(&src), cached_c, "根声明局部失效产物应与全量一致");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frontend_cache_replays_borrow_conflicts_after_point_base_shifts() {
    let dir = temp_root("borrow-shift");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let src = p.join("main.lx");
    let pad = p.join("aa.lx");
    std::fs::write(
        &src,
        "use @aa::pad\nuse @bad::oops\n\nfn main() {\n    println(pad() + oops())\n}\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(&pad, "pub fn pad(): i32 {\n    1\n}\n").expect("写 aa.lx 失败");
    std::fs::write(
        p.join("bad.lx"),
        "pub fn oops(): i32 {\n    let mut x = 1\n    let r = &x\n    x = 2\n    *r\n}\n",
    )
    .expect("写 bad.lx 失败");

    let run = |fe_off: bool| {
        let mut c = build_cmd(&src);
        with_fe_env(&mut c, &dir);
        if fe_off {
            c.env("LX_NO_FRONTEND_CACHE", "1");
        }
        let out = c.output().expect("启动 lx 失败");
        let text = String::from_utf8_lossy(&out.stderr).to_string();
        (out.status.success(), text)
    };
    let body = |s: &str| {
        s.lines()
            .filter(|l| {
                !l.starts_with("frontend-cache: ") && !l.starts_with("frontend-parse-cache: ")
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let (ok1, err1) = run(false);
    assert!(
        !ok1 && err1.contains("bad.lx:3:13"),
        "首次应报借用冲突：\n{err1}"
    );

    // 在前面的模块 aa 里增加会占用 sema 点的借用访问：bad 的 borrow 日志
    // 在全局点空间里的起点随之后移。bad 源文件未改应命中缓存，但冲突重放
    // 必须按新的 point_base 平移并保持原始 span。
    std::fs::write(
        &pad,
        "pub fn pad(): i32 {\n    let mut a = 1\n    let ra = &a\n    println(*ra)\n    let mut b = 2\n    let rb = &mut b\n    *rb = 3\n    println(b)\n    let mut c = 4\n    let rc = &c\n    println(*rc)\n    a + b + c\n}\n",
    )
    .expect("改 aa.lx 失败");
    let (ok2, err2) = run(false);
    assert!(!ok2, "改 aa 后仍应失败：\n{err2}");
    let (h2, _m2) = fe_stats(err2.as_bytes());
    assert!(h2 >= 1, "bad 模块应命中前端缓存：{h2}");
    assert!(
        err2.contains("bad.lx:3:13"),
        "重放 span 应指回原位置：\n{err2}"
    );
    let (ok_full, err_full) = run(true);
    assert!(!ok_full);
    assert_eq!(
        body(&err1),
        body(&err_full),
        "改 aa 前后 bad 的完整诊断文本应一致"
    );
    assert_eq!(
        body(&err2),
        body(&err_full),
        "命中缓存重放的诊断应与关闭缓存全量一致"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frontend_cache_root_use_binding_invalidates_only_consumers() {
    // 第二十三批：根级 `use` 按绑定名分组，不再进 global-root。改一个根 `use`
    // 只应重查该 Use 项本身与真正用到该绑定的模块/根声明；无关模块与根项命中。
    let dir = temp_root("root-use");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let src = p.join("main.lx");
    std::fs::write(
        &src,
        "use @a::pick as p\nuse @b::tag as t\nuse @m::use_p\n\nfn two(): i32 { t() }\n\nfn main() {\n    println(use_p() + two())\n}\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(p.join("a.lx"), "pub fn pick(): i32 { 10 }\n").expect("写 a.lx 失败");
    std::fs::write(
        p.join("b.lx"),
        "pub fn pick(): i32 { 20 }\npub fn tag(): i32 { 1 }\n",
    )
    .expect("写 b.lx 失败");
    std::fs::write(p.join("m.lx"), "pub fn use_p(): i32 { p() }\n").expect("写 m.lx 失败");

    let mut c1 = build_cmd(&src);
    with_fe_env(&mut c1, &dir);
    let out1 = emit_c(&mut c1, "首次 build");
    assert_eq!(fe_stats(&out1.stderr), (0, 10), "首次应全 miss");

    let mut c2 = build_cmd(&src);
    with_fe_env(&mut c2, &dir);
    let out2 = emit_c(&mut c2, "热 build");
    assert_eq!(fe_stats(&out2.stderr), (10, 0), "未改源码应全命中");

    // 把绑定 p 的来源从 a::pick 换成 b::pick（同名同签名，调用方源码不变）：
    // 根 Use p 项与使用 p 的模块 m 重查，a 不再被加载，其他根项/模块/core 全部命中。
    std::fs::write(
        &src,
        "use @b::pick as p\nuse @b::tag as t\nuse @m::use_p\n\nfn two(): i32 { t() }\n\nfn main() {\n    println(use_p() + two())\n}\n",
    )
    .expect("改 main.lx 失败");
    let mut c3 = build_cmd(&src);
    with_fe_env(&mut c3, &dir);
    let out3 = emit_c(&mut c3, "改根 use 目标后 build");
    let (h3, m3) = fe_stats(&out3.stderr);
    assert_eq!(m3, 2, "只应重查根 Use p 与使用 p 的模块 m：{h3}/{m3}");
    assert_eq!(
        h3, 7,
        "root two/main、Use t/use_p、b、core 与 lx 应命中：{h3}/{m3}"
    );
    let cached_c = read_c(&src);

    let mut full = build_cmd(&src);
    with_fe_env(&mut full, &dir);
    full.env("LX_NO_FRONTEND_CACHE", "1");
    emit_c(&mut full, "改根 use 后关闭缓存 build");
    assert_eq!(read_c(&src), cached_c, "根 use 局部失效产物应与全量一致");

    // 新增一条完全没人引用的根 `use`（以及它引用的新模块 c）：只重查新增
    // Use 项与模块 c，其余 8 个缓存项（旧根项/Use/模块与 core）继续命中，
    // 不再牵动无关项。
    std::fs::write(p.join("c.lx"), "pub fn cfn(): i32 { 3 }\n").expect("写 c.lx 失败");
    std::fs::write(
        &src,
        "use @b::pick as p\nuse @b::tag as t\nuse @m::use_p\nuse @c::cfn as extra\n\nfn two(): i32 { t() }\n\nfn main() {\n    println(use_p() + two())\n}\n",
    )
    .expect("新增根 use 失败");
    let mut c4 = build_cmd(&src);
    with_fe_env(&mut c4, &dir);
    let out4 = emit_c(&mut c4, "新增无关根 use 后 build");
    let (h4, m4) = fe_stats(&out4.stderr);
    assert_eq!(m4, 2, "只应重查新增 Use extra 与模块 c：{h4}/{m4}");
    assert_eq!(h4, 9, "旧根项、Use、模块、core 与 lx 应继续命中：{h4}/{m4}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frontend_cache_root_impl_group_invalidates_only_referencing_consumers() {
    // 第二十三批：根级未归属根声明的 Impl 按目标类型名分组并关联定义模块，
    // 不再进 global-root；新增/修改一个 impl 只应重查引用对应类型/模块的项。
    let dir = temp_root("root-impl");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let src = p.join("main.lx");
    let base = "use @p::P\nuse @q::Q\nuse @s::Show\nuse @u::u\n\nimpl Show for P {\n    fn show(&self): i32 { self.v + 1 }\n}\n\nfn useP(): i32 {\n    let p = P { v: 3 }\n    p.show()\n}\n\nfn useQ(): i32 {\n    let q = Q { v: 4 }\n    q.v\n}\n\nfn other(): i32 { u() }\n\nfn main() {\n    println(useP() + useQ() + other())\n}\n";
    std::fs::write(&src, base).expect("写 main.lx 失败");
    std::fs::write(p.join("p.lx"), "pub struct P { pub v: i32 }\n").expect("写 p.lx 失败");
    std::fs::write(p.join("q.lx"), "pub struct Q { pub v: i32 }\n").expect("写 q.lx 失败");
    std::fs::write(
        p.join("s.lx"),
        "pub trait Show {\n    fn show(&self): i32\n}\n",
    )
    .expect("写 s.lx 失败");
    std::fs::write(p.join("u.lx"), "pub fn u(): i32 { 9 }\n").expect("写 u.lx 失败");

    let mut c1 = build_cmd(&src);
    with_fe_env(&mut c1, &dir);
    let out1 = emit_c(&mut c1, "首次 build");
    assert_eq!(fe_stats(&out1.stderr), (0, 15), "首次应全 miss");

    let mut c2 = build_cmd(&src);
    with_fe_env(&mut c2, &dir);
    let out2 = emit_c(&mut c2, "热 build");
    assert_eq!(fe_stats(&out2.stderr), (15, 0), "未改源码应全命中");

    // 新增 `impl Show for Q`：新增 Impl 项、使用 Q 的 useQ/main、定义 Q 的模块 q
    // 重查；impl P、useP、other、各 Use 项、模块 p/s/u 与 core 继续命中。
    let with_q = base.replacen(
        "fn useP(): i32 {",
        "impl Show for Q {\n    fn show(&self): i32 { self.v + 2 }\n}\n\nfn useP(): i32 {",
        1,
    );
    assert_ne!(with_q, base);
    std::fs::write(&src, &with_q).expect("新增 impl Q 失败");
    let mut c3 = build_cmd(&src);
    with_fe_env(&mut c3, &dir);
    let out3 = emit_c(&mut c3, "新增 impl Q 后 build");
    let (h3, m3) = fe_stats(&out3.stderr);
    assert_eq!(m3, 4, "只应重查新 impl Q、useQ、main 与模块 q：{h3}/{m3}");
    assert_eq!(h3, 12, "其余根项与模块应命中：{h3}/{m3}");
    let cached_c = read_c(&src);

    let mut full = build_cmd(&src);
    with_fe_env(&mut full, &dir);
    full.env("LX_NO_FRONTEND_CACHE", "1");
    emit_c(&mut full, "新增 impl Q 后关闭缓存 build");
    assert_eq!(read_c(&src), cached_c, "impl 局部失效产物应与全量一致");

    // 只改 impl P 方法体（接口不变）：仅 impl P 自身根项 miss，其余全部命中。
    let edited = with_q.replacen("self.v + 1", "self.v + 5", 1);
    assert_ne!(edited, with_q);
    std::fs::write(&src, &edited).expect("改 impl P 方法体失败");
    let mut c4 = build_cmd(&src);
    with_fe_env(&mut c4, &dir);
    let out4 = emit_c(&mut c4, "改 impl P 方法体后 build");
    let (h4, m4) = fe_stats(&out4.stderr);
    assert_eq!(m4, 1, "只改 impl 方法体应只重查该 impl 根项：{h4}/{m4}");
    assert_eq!(h4, 15, "其余缓存项应全部命中：{h4}/{m4}");
    let cached_c = read_c(&src);
    let mut full2 = build_cmd(&src);
    with_fe_env(&mut full2, &dir);
    full2.env("LX_NO_FRONTEND_CACHE", "1");
    emit_c(&mut full2, "改 impl 后关闭缓存 build");
    assert_eq!(read_c(&src), cached_c, "改 impl 方法体后产物应与全量一致");

    let _ = std::fs::remove_dir_all(&dir);
}

/// 解析缓存跨入口复用：共享模块里的 DSL 模板按文件缓存，模板的 `content_start`
/// 必须按当前展开坐标还原，否则不同入口的根文件长度差会把 DSL 内表达式 span
/// 套到别的文件/位置（曾让 linc 的 lowered 提升错位、生成非法 C）。
#[test]
fn frontend_parse_cache_dsl_spans_restore_across_roots() {
    let root = temp_root("dsl-cross-root");
    let dir = root.join("pkg");
    std::fs::create_dir_all(&dir).expect("建工程目录失败");
    std::fs::write(
        dir.join("shared.lx"),
        "fn text(content~: str = \"\"): str {\n    content\n}\n\npub fn frag(): str {\n    let x = ui`<text content=\"${missing_ident}\"/>`\n    x\n}\n",
    )
    .expect("写 shared.lx 失败");
    std::fs::write(
        dir.join("a.lx"),
        "use @shared::frag\n\nfn main() {\n    println(frag())\n}\n",
    )
    .expect("写 a.lx 失败");
    // 根文件明显更长，使共享模块在第二个入口里的展开起点整体后移。
    let mut b = String::new();
    for i in 0..200 {
        b.push_str(&format!("// padding line {i}\n"));
    }
    b.push_str("use @shared::frag\n\nfn main() {\n    println(frag())\n}\n");
    std::fs::write(dir.join("b.lx"), b).expect("写 b.lx 失败");

    let run_check = |entry: &str| -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_lx"));
        c.arg("check").arg(dir.join(entry));
        with_fe_env(&mut c, &root);
        c.output().expect("启动 lx check 失败")
    };
    let a = run_check("a.lx");
    assert!(!a.status.success(), "a.lx 应报未定义名字诊断");
    let b = run_check("b.lx");
    assert!(!b.status.success(), "b.lx 应报未定义名字诊断");
    let a_err = String::from_utf8_lossy(&a.stderr);
    let b_err = String::from_utf8_lossy(&b.stderr);
    assert!(
        a_err.contains("shared.lx:6:33"),
        "a.lx 诊断位置不对：\n{a_err}"
    );
    let (ph, _) = parse_stats(&b.stderr).expect("b.lx 应有 parse 统计行");
    assert!(ph > 0, "b.lx 应复用共享模块的解析缓存");
    assert!(
        b_err.contains("shared.lx:6:33"),
        "解析缓存跨入口命中后 DSL 内诊断位置漂移：\n{b_err}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn frontend_cache_root_item_survives_line_shift_above() {
    let dir = temp_root("root-shift");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let src = p.join("main.lx");
    let base = "fn f(a~: i32 = 1, b~: i32 = 2): i32 {\n    a + b\n}\n\nfn helper(): i32 {\n    f(b = 5)\n}\n\nfn main() {\n    println(helper())\n}\n";
    std::fs::write(&src, base).expect("写 main.lx 失败");

    let mut c1 = build_cmd(&src);
    with_fe_env(&mut c1, &dir);
    let out1 = emit_c(&mut c1, "首次 build");
    let (h1, m1) = fe_stats(&out1.stderr);
    assert_eq!(h1, 0, "首次不应有命中：{h1}/{m1}");
    assert!(m1 >= 4, "core 与三个根直接项应 miss：{h1}/{m1}");
    let c_before = read_c(&src);

    // 在根文件最顶部插入 20 行注释：三个根项文本逐字不变，但在文件内整体下移。
    let shifted = format!("{}{base}", "// shifted\n".repeat(20));
    std::fs::write(&src, &shifted).expect("插行失败");
    let mut c2 = build_cmd(&src);
    with_fe_env(&mut c2, &dir);
    let out2 = emit_c(&mut c2, "插行后 build");
    let (h2, m2) = fe_stats(&out2.stderr);
    assert_eq!(m2, 0, "插行后根直接项应全部命中：{h2}/{m2}");
    assert!(h2 >= 4, "core 与三个根项都应命中：{h2}/{m2}");
    let cached_c = read_c(&src);
    assert_eq!(
        cached_c, c_before,
        "插行不改函数文本，命中缓存的产物应与首次一致"
    );

    // 再删到只剩 1 行注释（项整体上移）：同一缓存键仍要按新起点还原 span。
    let upward = format!("// up\n{base}");
    std::fs::write(&src, &upward).expect("删行失败");
    let mut c3 = build_cmd(&src);
    with_fe_env(&mut c3, &dir);
    let out3 = emit_c(&mut c3, "上移后 build");
    let (h3, m3) = fe_stats(&out3.stderr);
    assert_eq!(m3, 0, "上移后根直接项应全部命中：{h3}/{m3}");
    assert!(h3 >= 4, "上移后 core 与三个根项都应命中：{h3}/{m3}");
    assert_eq!(read_c(&src), c_before, "上移后命中缓存产物应与首次一致");

    // 与关闭前端缓存的全量构建逐字对照。
    let mut full = build_cmd(&src);
    with_fe_env(&mut full, &dir);
    full.env("LX_NO_FRONTEND_CACHE", "1");
    emit_c(&mut full, "关闭前端缓存 build");
    assert_eq!(read_c(&src), cached_c, "命中缓存产物应与全量一致");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frontend_cache_root_diagnostic_span_tracks_line_shift() {
    let dir = temp_root("root-diag-shift");
    let p = dir.join("proj");
    std::fs::create_dir_all(&p).expect("建工程目录失败");
    let src = p.join("main.lx");
    let base = "fn bad(): i32 {\n    let mut x = 1\n    let r = &x\n    x = 2\n    *r\n}\n\nfn main(): i32 {\n    println(bad())\n    return 0\n}\n";
    std::fs::write(&src, base).expect("写 main.lx 失败");

    let run = || {
        let mut c = build_cmd(&src);
        with_fe_env(&mut c, &dir);
        let out = c.output().expect("启动 lx 失败");
        let text = String::from_utf8_lossy(&out.stderr).to_string();
        (out.status.success(), text)
    };

    let (ok1, err1) = run();
    assert!(!ok1, "首次构建应因借用冲突失败：{err1}");
    assert_eq!(fe_stats(err1.as_bytes()).0, 0);
    assert!(err1.contains("LX0217"), "首次应报借用冲突：\n{err1}");
    assert!(
        err1.contains("main.lx:3:13"),
        "首次诊断应指回 main.lx 原位置：\n{err1}"
    );

    // 在文件顶部插入 20 行注释：根直接项缓存命中，诊断 span 必须跟着下移 20 行。
    std::fs::write(&src, format!("{}{base}", "// pad\n".repeat(20))).expect("插行失败");
    let (ok2, err2) = run();
    assert!(!ok2, "命中缓存后仍应失败：{err2}");
    let (h2, m2) = fe_stats(err2.as_bytes());
    assert_eq!(m2, 0, "插行后根直接项应命中：{h2}/{m2}");
    assert!(h2 >= 3, "应有根直接项命中：{h2}/{m2}");
    assert!(err2.contains("LX0217"), "命中缓存应重放诊断：\n{err2}");
    assert!(
        err2.contains("main.lx:23:13"),
        "命中缓存的诊断 span 应还原到插行后的新位置：\n{err2}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frontend_cache_pub_use_change_invalidates_consumer() {
    let dir = temp_root("pub-use");
    let proj = dir.join("proj");
    std::fs::create_dir_all(&proj).expect("建工程目录失败");
    let main = proj.join("main.lx");
    std::fs::write(
        &main,
        "use @api::val\n\nfn main() {\n    println(val())\n}\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(&proj.join("api.lx"), "pub use @inner::val\n").expect("写 api.lx 失败");
    std::fs::write(
        &proj.join("inner.lx"),
        "pub fn val(): i32 { 1 }\n\npub fn other(): i32 { 2 }\n\nfn hidden(): i32 { 3 }\n",
    )
    .expect("写 inner.lx 失败");

    let mut c1 = build_cmd(&main);
    with_fe_env(&mut c1, &dir);
    emit_c(&mut c1, "首次 build");
    let first_c = read_c(&main);

    let mut c2 = build_cmd(&main);
    with_fe_env(&mut c2, &dir);
    let out2 = emit_c(&mut c2, "热 build");
    let (_h2, m2) = fe_stats(&out2.stderr);
    assert_eq!(m2, 0, "未改源码不应有 miss：{out2:?}");
    assert_eq!(read_c(&main), first_c, "热构建产物应与首次一致");

    // 改重导出目标（名字不变），消费方必须失效并重新生成代码。
    std::fs::write(&proj.join("api.lx"), "pub use @inner::other as val\n")
        .expect("改写 api.lx 失败");
    let mut c3 = build_cmd(&main);
    with_fe_env(&mut c3, &dir);
    let out3 = emit_c(&mut c3, "改重导出 build");
    let (_h3, m3) = fe_stats(&out3.stderr);
    assert!(m3 > 0, "重导出目标变化应有模块/根项 miss：{out3:?}");
    assert_ne!(
        read_c(&main),
        first_c,
        "重导出目标变化后生成 C 应更新（val 从 1 变 2）"
    );

    // 改成跨模块重导出私有项：缓存命中也不能掩盖 LX0277。
    std::fs::write(&proj.join("api.lx"), "pub use @inner::hidden\n").expect("改写 api.lx 失败");
    let mut c4 = build_cmd(&main);
    with_fe_env(&mut c4, &dir);
    let out4 = c4.output().expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out4.stderr);
    assert_eq!(
        out4.status.code(),
        Some(1),
        "私有目标应构建失败：\n{stderr}"
    );
    assert!(stderr.contains("LX0277"), "应报 LX0277：\n{stderr}");
}
