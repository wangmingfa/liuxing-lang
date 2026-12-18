//! 稳定帧零分配观测（《流星语言 f32 与无托管数据块设计 v1》阶段 D / P8=B）。
//!
//! 覆盖：`LX_ALLOC_STATS=1` 开启运行期分配计数与内建 `alloc_count()`；
//! 未开启/`=0` 返回 `-1`；稳定帧（RawBuf 复用容量）前后计数差为 0；
//! Vec 推入、RawBuf 构造、字符串拼接与运行库 malloc 都会计数；
//! 生成 C 带有该开关的运行库旁路。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn lx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lx"))
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .unwrap()
}

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lx-zero-alloc-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run_src(name: &str, src: &str, stats: Option<&str>) -> Output {
    let dir = tmp_dir(name);
    let file = dir.join("main.lx");
    std::fs::write(&file, src).unwrap();
    let mut cmd = lx();
    cmd.arg("run").arg(&file);
    if let Some(v) = stats {
        cmd.env("LX_ALLOC_STATS", v);
    } else {
        cmd.env_remove("LX_ALLOC_STATS");
    }
    let out = cmd.output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn ok_stdout(out: &Output, name: &str) -> String {
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "{name}: 期望成功\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    stdout
}

const STABLE_FRAME: &str = r#"
fn main() {
    let mut pixels = RawBuf<f32>::with_capacity(1024)
    pixels.resize(1024, 0.0f32)
    pixels.clear()
    pixels.resize(1024, 0.25f32)

    let before = alloc_count()
    let mut frame = 0
    while frame < 8 {
        pixels.clear()
        pixels.resize(1024, 0.5f32)
        let mut i = 0
        while i < 1024 {
            pixels[i] = pixels[i] + 0.25f32
            i = i + 1
        }
        frame = frame + 1
    }
    let after = alloc_count()
    println(before >= 0)
    println(after >= 0)
    println(after - before)
    println(pixels[0] == 0.75f32)
}
"#;

#[test]
fn stable_frame_is_zero_alloc_when_enabled() {
    let out = run_src("stable", STABLE_FRAME, Some("1"));
    let stdout = ok_stdout(&out, "stable");
    assert_eq!(stdout, "true\ntrue\n0\ntrue\n");
}

#[test]
fn alloc_count_disabled_returns_minus_one() {
    let src = "fn main() {\n    println(alloc_count())\n}\n";
    for env in [None, Some("0"), Some("")] {
        let out = run_src("disabled", src, env);
        let stdout = ok_stdout(&out, "disabled");
        assert_eq!(stdout, "-1\n", "env={env:?}");
    }
    let out = run_src("enabled", src, Some("1"));
    let stdout = ok_stdout(&out, "enabled");
    let n: i64 = stdout.trim().parse().expect("计数应为整数");
    assert!(n > 0, "开启后应有启动期分配计数，实际 {n}");
}

#[test]
fn alloc_count_tracks_rawbuf_gc_and_string_allocations() {
    let src = r#"
fn main() {
    let a = alloc_count()
    let r = RawBuf<f32>::with_capacity(8)
    let b = alloc_count()
    let mut v: Vec<i32> = Vec::new()
    v.push(1)
    let c = alloc_count()
    let s = "alloc" + "-stats"
    let d = alloc_count()
    println(b - a)
    println(c - b)
    println(d - c)
    println(r.capacity())
    println(v.len())
    println(s.len())
}
"#;
    let out = run_src("kinds", src, Some("1"));
    let stdout = ok_stdout(&out, "kinds");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 6, "stdout:\n{stdout}");
    assert_eq!(lines[0], "1", "RawBuf 构造应计 1 次分配");
    assert!(lines[1].parse::<i64>().unwrap() >= 1, "Vec 推入应计分配");
    assert_eq!(lines[2], "1", "字符串拼接应计 1 次分配");
    assert_eq!(&lines[3..], &["8", "1", "11"]);
}

#[test]
fn core_alloc_stats_fixture_matches_both_modes() {
    let entry = repo_root().join("tests/core/alloc_stats.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    for env in [None, Some("1")] {
        let mut cmd = lx();
        cmd.arg("run").arg(&entry);
        match env {
            Some(v) => {
                cmd.env("LX_ALLOC_STATS", v);
            }
            None => {
                cmd.env_remove("LX_ALLOC_STATS");
            }
        }
        let out = cmd.output().unwrap();
        let stdout = ok_stdout(&out, "core fixture");
        assert_eq!(stdout, "0\ntrue\ntrue\n", "env={env:?}");
    }
}

#[test]
fn example_alloc_stats_runs_enabled() {
    let entry = repo_root().join("examples/memory/alloc_stats.lx");
    assert!(entry.exists(), "找不到示例：{}", entry.display());
    let out = lx()
        .arg("run")
        .arg(&entry)
        .env("LX_ALLOC_STATS", "1")
        .output()
        .unwrap();
    let stdout = ok_stdout(&out, "example");
    assert_eq!(
        stdout,
        "enabled=true\nstable_frame_delta=0\nrawbuf_alloc_delta=1\nstring_alloc_delta=1\nextra_cap=16\nlabel_len=10\npixel=true\n"
    );
}

#[test]
fn generated_c_contains_alloc_stats_switch() {
    let dir = tmp_dir("emit");
    let file = dir.join("main.lx");
    std::fs::write(&file, "fn main() {\n    println(alloc_count())\n}\n").unwrap();
    let cfile = dir.join("out.c");
    let out = lx()
        .arg("build")
        .arg(&file)
        .arg("--emit-c")
        .arg("--c")
        .arg(&cfile)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "build 失败：\n{stderr}");
    let c = std::fs::read_to_string(&cfile).unwrap();
    assert!(
        c.contains("getenv(\\\"LX_ALLOC_STATS\\\")") || c.contains("getenv(\"LX_ALLOC_STATS\")"),
        "缺少 LX_ALLOC_STATS 开关"
    );
    assert!(
        c.contains("#define malloc(sz) lx_alloc_malloc(sz)"),
        "缺少 malloc 旁路"
    );
    assert!(
        c.contains("static long long lx_alloc_count(void)"),
        "缺少计数读取函数"
    );
    assert!(c.contains("lx_alloc_count()"), "alloc_count 未映射到运行时");
    assert!(
        !c.contains("lx_alloc_malloc(total)"),
        "lx_gc_alloc 底层取内存不该经宏重复计数"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
