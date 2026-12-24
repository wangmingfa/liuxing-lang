//! `lx bench` / `#[bench]` 端到端回归：CLI 选项、JSON 协议、基线/阈值、诊断与
//! `core/bench.lx` 自带回归。
//!
//! 计时数值本身每次都会波动，所以「并行/串行输出一致」比较的是结构
//! （行序、名字列、表头/汇总行），而非逐字节数字。

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lx")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("定位仓库根失败")
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-bench-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(bin())
        // 门禁脚本为省时会给内部 lx 设 `LX_OPT_LEVEL=0`；bench 默认 -O2 是 CLI 契约
        // 的一部分（这里也验证表头），所以清掉外部优化级别覆盖。
        .env_remove("LX_OPT_LEVEL")
        .args(args)
        .output()
        .expect("启动 lx 失败");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

const GOOD_FIXTURE: &str = r#"use core::bench::Bench
use core::bench::Throughput

#[bench]
fn bench_alpha(b: &mut Bench) {
    let _ = b.bench("alpha", () => 1 + 1)
    let _ = b.bench_with_throughput("alpha/bytes", Throughput::Bytes(1024), () => 2 + 2)
}

#[bench]
fn bench_beta(b: &mut Bench) {
    let _ = b.bench("beta", () => 3 + 3)
}

#[bench]
#[ignore]
fn bench_ignored(b: &mut Bench) {
    let _ = b.bench("ignored", () => 4 + 4)
}
"#;

const PANIC_FIXTURE: &str = r#"use core::bench::Bench

#[bench]
fn bench_panics(b: &mut Bench) {
    let _ = b.bench("before-panic", () => 3 + 3)
    assert(false)
}
"#;

const BAD_FIXTURE: &str = r#"use core::bench::Bench
use core::bench::Stats

#[bench]
fn no_args() {
}

#[bench]
fn wrong_ty(b: &Stats) {
}

#[bench]
fn ret(b: &mut Bench): i64 {
    return 1
}

#[bench]
#[test]
fn both() {
}

#[bench]
fn g<T>(b: &mut Bench) {
}

#[bench]
async fn a(b: &mut Bench) {
}
"#;

#[test]
fn list_filter_and_ignored() {
    let dir = tmp_dir("list");
    let good = dir.join("good.lx");
    std::fs::write(&good, GOOD_FIXTURE).unwrap();
    let g = good.to_str().unwrap();

    let (rc, out, err) = run(&["bench", g, "--list"]);
    assert_eq!(rc, 0, "stderr:\n{err}");
    assert_eq!(
        out, "bench_alpha: bench\nbench_beta: bench\nbench_ignored: bench（忽略）\n",
        "stderr:\n{err}"
    );

    let (rc, out, err) = run(&[
        "bench",
        g,
        "--filter",
        "alpha",
        "--samples",
        "2",
        "--warmup-ms",
        "0",
        "--sample-ms",
        "1",
    ]);
    assert_eq!(rc, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("lx bench · -O2 · 1 benches"), "{out}");
    assert!(out.contains("alpha/bytes"), "{out}");
    assert!(out.contains("throughput"), "{out}");
    assert!(!out.contains("beta"), "{out}");

    let (rc, out, err) = run(&[
        "bench",
        g,
        "--ignored",
        "--samples",
        "2",
        "--warmup-ms",
        "0",
        "--sample-ms",
        "1",
    ]);
    assert_eq!(rc, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("ignored"), "{out}");
    assert!(!out.contains("bench_alpha"), "{out}");
}

#[test]
fn json_output_has_all_fields() {
    let dir = tmp_dir("json");
    let good = dir.join("good.lx");
    std::fs::write(&good, GOOD_FIXTURE).unwrap();
    let json = dir.join("out.json");
    let (rc, out, err) = run(&[
        "bench",
        good.to_str().unwrap(),
        "--filter",
        "alpha",
        "--samples",
        "2",
        "--warmup-ms",
        "0",
        "--sample-ms",
        "1",
        "--verbose",
        "--json",
        json.to_str().unwrap(),
    ]);
    assert_eq!(rc, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("median / MAD / IQR"), "{out}");
    let text = std::fs::read_to_string(&json).unwrap();
    assert!(
        text.starts_with("[\n") && text.trim_end().ends_with(']'),
        "{text}"
    );
    assert_eq!(text.matches("{\"name\":").count(), 2, "{text}");
    for key in [
        "\"name\":\"alpha\"",
        "\"name\":\"alpha/bytes\"",
        "\"samples\":2",
        "\"iters\":",
        "\"mean_ns\":",
        "\"stddev_ns\":",
        "\"min_ns\":",
        "\"max_ns\":",
        "\"median_ns\":",
        "\"mad_ns\":",
        "\"q1_ns\":",
        "\"q3_ns\":",
        "\"throughput_value\":",
        "\"throughput_unit\":\"MiB/s\"",
    ] {
        assert!(text.contains(key), "缺少 {key}:\n{text}");
    }
}

#[test]
fn panic_bench_marks_failed_and_keeps_rows() {
    let dir = tmp_dir("panic");
    let p = dir.join("panic.lx");
    std::fs::write(&p, PANIC_FIXTURE).unwrap();
    let (rc, out, err) = run(&[
        "bench",
        p.to_str().unwrap(),
        "--samples",
        "1",
        "--warmup-ms",
        "0",
        "--sample-ms",
        "1",
    ]);
    assert_eq!(rc, 1, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("before-panic"), "已完成的行应保留：\n{out}");
    assert!(out.contains("bench_panics"), "{out}");
    assert!(out.contains("FAILED"), "{out}");
    assert!(err.contains("assert failed"), "stderr:\n{err}");
}

#[test]
fn parallel_and_serial_have_same_structure() {
    let dir = tmp_dir("jobs");
    let good = dir.join("good.lx");
    std::fs::write(&good, GOOD_FIXTURE).unwrap();
    let g = good.to_str().unwrap();
    let common = [
        "bench",
        g,
        "--samples",
        "1",
        "--warmup-ms",
        "0",
        "--sample-ms",
        "1",
    ];
    let mut a = common.to_vec();
    a.extend(["-j", "1"]);
    let mut b = common.to_vec();
    b.extend(["-j", "4"]);
    let (rc1, out1, err1) = run(&a);
    let (rc4, out4, err4) = run(&b);
    assert_eq!(rc1, 0, "stdout:\n{out1}\nstderr:\n{err1}");
    assert_eq!(rc4, 0, "stdout:\n{out4}\nstderr:\n{err4}");
    let sig = |s: &str| -> Vec<String> {
        s.lines()
            .map(|l| {
                let t = l.trim();
                if t.is_empty() {
                    String::new()
                } else if t.starts_with("lx bench ·") || t.starts_with("bench result:") {
                    t.to_string()
                } else {
                    // 名字列（first token）或 FAILED 标记；计时数字不参与比较
                    t.split_whitespace().next().unwrap_or("").to_string()
                }
            })
            .collect()
    };
    assert_eq!(
        sig(&out1),
        sig(&out4),
        "stdout(j1):\n{out1}\nstdout(j4):\n{out4}"
    );
}

#[test]
fn baseline_and_threshold_gate() {
    let dir = tmp_dir("baseline");
    let good = dir.join("good.lx");
    std::fs::write(&good, GOOD_FIXTURE).unwrap();
    let g = good.to_str().unwrap();
    let base = dir.join("base.json");
    let (rc, _out, err) = run(&[
        "bench",
        g,
        "--filter",
        "alpha",
        "--samples",
        "2",
        "--warmup-ms",
        "0",
        "--sample-ms",
        "1",
        "--save-baseline",
        base.to_str().unwrap(),
    ]);
    assert_eq!(rc, 0, "stderr:\n{err}");
    let saved = std::fs::read_to_string(&base).unwrap();
    assert!(saved.contains("\"name\":\"alpha\""), "{saved}");

    // 人工写一个远小于当前耗时的基线，稳定触发阈值失败
    let tiny = dir.join("tiny.json");
    std::fs::write(&tiny, "[\n  {\"name\":\"alpha\",\"median_ns\":1.0},\n  {\"name\":\"alpha/bytes\",\"median_ns\":1.0}\n]\n")
        .unwrap();
    let (rc, out, err) = run(&[
        "bench",
        g,
        "--filter",
        "alpha",
        "--samples",
        "1",
        "--warmup-ms",
        "0",
        "--sample-ms",
        "1",
        "--baseline",
        tiny.to_str().unwrap(),
        "--threshold",
        "5",
    ]);
    assert_eq!(rc, 1, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("change"), "{out}");
    assert!(out.contains("FAILED"), "{out}");
    assert!(err.contains("超过阈值"), "stderr:\n{err}");

    // 阈值放宽后同一基线应通过
    let (rc, out, err) = run(&[
        "bench",
        g,
        "--filter",
        "alpha",
        "--samples",
        "1",
        "--warmup-ms",
        "0",
        "--sample-ms",
        "1",
        "--baseline",
        tiny.to_str().unwrap(),
        "--threshold",
        "1000000000",
    ]);
    assert_eq!(rc, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("bench result: ok."), "{out}");
}

#[test]
fn allocs_column_and_json_field() {
    let dir = tmp_dir("allocs");
    let good = dir.join("good.lx");
    std::fs::write(&good, GOOD_FIXTURE).unwrap();
    let json = dir.join("allocs.json");
    let (rc, out, err) = run(&[
        "bench",
        good.to_str().unwrap(),
        "--filter",
        "beta",
        "--samples",
        "1",
        "--warmup-ms",
        "0",
        "--sample-ms",
        "1",
        "--allocs",
        "--json",
        json.to_str().unwrap(),
    ]);
    assert_eq!(rc, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("allocs"), "{out}");
    let text = std::fs::read_to_string(&json).unwrap();
    assert!(text.contains("\"allocs_per_iter\":"), "{text}");
}

#[test]
fn bench_signature_diagnostics() {
    let dir = tmp_dir("diag");
    let bad = dir.join("bad.lx");
    std::fs::write(&bad, BAD_FIXTURE).unwrap();
    let (rc, out, err) = run(&["check", bad.to_str().unwrap()]);
    assert_eq!(rc, 1, "stdout:\n{out}\nstderr:\n{err}");
    let all = format!("{out}{err}");
    for code in ["LX0395", "LX0396", "LX0397", "LX0398"] {
        assert!(all.contains(code), "缺少 {code}:\n{all}");
    }
    assert!(
        all.contains("fn bench_name(b: &mut core::bench::Bench)"),
        "诊断应给出正确签名示例：\n{all}"
    );
}

#[test]
fn core_bench_tests_pass() {
    let path = repo_root().join("tests/core/bench.lx");
    assert!(path.exists(), "找不到 {}", path.display());
    let out = Command::new(bin())
        .args(["test", path.to_str().unwrap(), "-j", "1"])
        .output()
        .expect("启动 lx test 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("test result: ok."), "{stdout}");
}

#[test]
fn example_without_bench_reports_none() {
    let dir = tmp_dir("none");
    let p = dir.join("plain.lx");
    std::fs::write(&p, "fn helper(): i64 {\n    return 1\n}\n").unwrap();
    let (rc, out, err) = run(&["bench", p.to_str().unwrap()]);
    assert_eq!(rc, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("没有找到任何 `#[bench]` 函数"), "{out}");
}
