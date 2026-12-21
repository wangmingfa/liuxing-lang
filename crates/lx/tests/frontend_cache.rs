//! 增量编译第十九批回归：前端按顶层模块 sema 体检查缓存。
//!
//! - 首次构建 miss，第二次未改源码全部 hit；
//! - 改单模块函数体只让该模块 miss，其余顶层模块（含内嵌 core）命中，产物与关闭缓存一致；
//! - 改根文件函数体不使任何顶层模块失效；
//! - 改函数签名/默认值（接口指纹变化）让全部模块失效并重新检查；
//! - 模块里的借用诊断命中缓存后仍原样指回原文件位置。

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
    assert!(m1 >= 3, "core + a + b 应至少有 3 个模块 miss：{h1}/{m1}");

    // 未改源码再构建：全部命中，生成的 C 与关闭前端缓存逐字一致。
    let mut c2 = build_cmd(&src);
    with_fe_env(&mut c2, &dir);
    let out2 = emit_c(&mut c2, "热 build");
    let (h2, m2) = fe_stats(&out2.stderr);
    assert_eq!(m2, 0, "未改源码不应有 miss：{h2}/{m2}");
    assert!(h2 >= 3, "应至少命中 3 个顶层模块：{h2}/{m2}");
    let cached_c = read_c(&src);

    let mut full = build_cmd(&src);
    with_fe_env(&mut full, &dir);
    full.env("LX_NO_FRONTEND_CACHE", "1");
    let out_full = emit_c(&mut full, "关闭前端缓存 build");
    assert_eq!(fe_stats(&out_full.stderr), (0, 0), "关闭缓存统计应为 0/0");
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
    assert_eq!(h3, 2, "a 与 core 应命中：{h3}/{m3}");
    let edited_c = read_c(&src);
    let mut full2 = build_cmd(&src);
    with_fe_env(&mut full2, &dir);
    full2.env("LX_NO_FRONTEND_CACHE", "1");
    emit_c(&mut full2, "改 b 后关闭缓存 build");
    assert_eq!(read_c(&src), edited_c, "改 b 后缓存产物应与全量一致");
    assert!(edited_c.contains("+ 1"), "生成的 C 应体现新的函数体");

    // 只改根文件函数体：根项不进缓存，三个模块继续全部命中。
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
    assert_eq!(m4, 0, "改根文件函数体不应使模块缓存失效：{h4}/{m4}");
    assert_eq!(h4, 3, "core / a / b 都应命中：{h4}/{m4}");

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

    // 改默认参数值（接口指纹的一部分）：所有模块都应失效并重查。
    std::fs::write(
        &b,
        "pub fn add(x~: i32, y~: i32 = 10): i32 {\n    x + y\n}\n",
    )
    .expect("改 b.lx 签名失败");
    let mut c2 = build_cmd(&src);
    with_fe_env(&mut c2, &dir);
    let out2 = emit_c(&mut c2, "改接口后 build");
    let (h2, m2) = fe_stats(&out2.stderr);
    assert_eq!(h2, 0, "接口变化后不应有命中：{h2}/{m2}");
    assert!(m2 >= 3, "接口变化应重查全部顶层模块：{h2}/{m2}");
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
    assert!(h3 >= 3);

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
            .filter(|l| !l.starts_with("frontend-cache: "))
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
