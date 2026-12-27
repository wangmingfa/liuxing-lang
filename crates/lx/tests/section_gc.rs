//! 链接期 section 死段裁剪（section GC）回归：
//!
//! - `--split` 下运行库/模块是独立 `.o`，默认 `-ffunction-sections -fdata-sections` +
//!   `-Wl,-dead_strip` / `-Wl,--gc-sections` 让最终可执行文件只链接真正用到的函数与数据；
//! - 程序输出不变；
//! - `LX_NO_SECTION_GC=1` 关闭后恢复旧参数，产物变回未裁剪体积；
//! - 开关经 cflags/ldflags 进入对象与链接缓存键：开启/关闭两套缓存各自命中、互不覆盖。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-secgc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    dir
}

fn build_cmd(dir: &Path, src: &Path, exe: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_lx"));
    c.arg("build")
        .arg("--split")
        .arg(src)
        .arg("-o")
        .arg(exe)
        .env("LX_CACHE_ROOT", dir.join("cache"))
        .env("LX_BUILD_CACHE_STATS", "1")
        .env_remove("LX_NO_SECTION_GC")
        .env_remove("LX_NO_BUILD_CACHE")
        .env_remove("LX_BUILD_CACHE_DIR")
        .env_remove("LX_RT_CACHE_DIR")
        .env_remove("LX_CODEGEN_CACHE_DIR")
        .env_remove("LX_FRONTEND_CACHE_DIR")
        .env_remove("LX_NO_CODEGEN_CACHE")
        .env_remove("LX_NO_FRONTEND_CACHE");
    c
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

fn exe_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_string()
    }
}

#[test]
fn split_section_gc_shrinks_exe_and_switch_is_part_of_build_cache_key() {
    let dir = temp_root("split");
    let src = dir.join("main.lx");
    std::fs::write(
        &src,
        "fn main() {\n    let x = 1 + 2\n    println(\"section-gc\")\n    println(x)\n}\n",
    )
    .expect("写 main.lx 失败");
    let exe_on = dir.join(exe_name("on"));
    let exe_off = dir.join(exe_name("off"));
    const OUT: &str = "section-gc\n3\n";

    // 开启（默认）：首次构建有未命中，产物运行正确。
    let mut c = build_cmd(&dir, &src, &exe_on);
    let out = run_ok(&mut c, "section GC 首次 build");
    let (_, m) = stats(&out.stderr);
    assert!(m >= 1, "首次 build 应有未命中，实际 miss={m}");
    assert_eq!(run_exe(&exe_on), OUT);
    let size_on = std::fs::metadata(&exe_on).expect("stat exe_on 失败").len();

    // 再构建同参数：对象与链接全命中（直接从构建缓存复制）。
    std::fs::remove_file(&exe_on).expect("删 exe_on 失败");
    let mut c = build_cmd(&dir, &src, &exe_on);
    let out = run_ok(&mut c, "section GC 热 build");
    let (h, m) = stats(&out.stderr);
    assert!(h >= 1 && m == 0, "同参数应全部命中，实际 hit={h} miss={m}");
    assert_eq!(run_exe(&exe_on), OUT);

    // 关闭开关（同一缓存根）：对象与链接键都应变化 → 全部未命中，产物恢复大体积。
    std::fs::remove_file(&exe_off).ok();
    let mut c = build_cmd(&dir, &src, &exe_off);
    c.env("LX_NO_SECTION_GC", "1");
    let out = run_ok(&mut c, "关闭 section GC build");
    let (h, m) = stats(&out.stderr);
    assert!(
        m >= 1 && h == 0,
        "切换开关后应不命中旧缓存，实际 hit={h} miss={m}"
    );
    assert_eq!(run_exe(&exe_off), OUT);
    let size_off = std::fs::metadata(&exe_off)
        .expect("stat exe_off 失败")
        .len();
    // MinGW/PE 下 --gc-sections 目前不保证最终 .exe 体积缩小（测试产物反而略大），
    // 体积断言只在 ELF/Mach-O 上卡；Windows 仍校验开关进缓存键与产物输出一致。
    if !cfg!(windows) {
        assert!(
            size_on * 10 < size_off * 8,
            "section GC 应至少缩小 20% 切分产物：on={size_on} off={size_off}"
        );
    }

    // 关闭后再构建：关闭参数缓存命中。
    std::fs::remove_file(&exe_off).expect("删 exe_off 失败");
    let mut c = build_cmd(&dir, &src, &exe_off);
    c.env("LX_NO_SECTION_GC", "1");
    let out = run_ok(&mut c, "关闭 section GC 热 build");
    let (h, m) = stats(&out.stderr);
    assert!(
        h >= 1 && m == 0,
        "关闭参数应全部命中，实际 hit={h} miss={m}"
    );
    assert_eq!(run_exe(&exe_off), OUT);

    // 回到开启：开启参数缓存仍命中（两套参数互不覆盖）。
    std::fs::remove_file(&exe_on).ok();
    let mut c = build_cmd(&dir, &src, &exe_on);
    let out = run_ok(&mut c, "切回 section GC build");
    let (h, m) = stats(&out.stderr);
    assert!(h >= 1 && m == 0, "切回开启应命中，实际 hit={h} miss={m}");
    assert_eq!(run_exe(&exe_on), OUT);
}
