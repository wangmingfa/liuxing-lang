//! `#[ignore]` 测试属性与 `--ignored`（对齐 cargo 语义）。
//!
//! 覆盖：
//! - 默认跳过 `#[ignore]`，汇总报 `N ignored`
//! - `--ignored` 只跑被忽略的，其余不算 ignored
//! - `--list` 标注「忽略」，`--list --ignored` 只列被忽略的
//! - `--filter` 只命中被忽略的测试时，提示的是「被跳过」而不是「没有匹配」
//! - `#[ignore]` 标在非 `#[test]` 函数上报 `LX0296`
//! - 串并行输出逐字一致

use std::path::PathBuf;
use std::process::{Command, Output};

fn fixture(name: &str, src: &str) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("lx-ignore-{}-{name}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    let path = dir.join("t.lx");
    std::fs::write(&path, src).expect("写临时源文件失败");
    path
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

const MIXED: &str = "\
#[test]
fn ok() {
    assert(1 + 1 == 2)
}

#[test]
#[ignore]
fn slow() {
    assert(true)
}

#[test]
#[should_panic]
#[ignore]
fn panics_ignored() {
    panic(\"x\")
}

#[test]
fn fast() {
    assert(2 * 3 == 6)
}

fn main() {}
";

#[test]
fn default_skips_ignored_and_reports_count() {
    let p = fixture("mixed", MIXED);
    let s = p.to_string_lossy().to_string();
    let o = run(&["test", "-j", "1", &s]);
    let out = stdout(&o);
    assert!(out.contains("test ok ... ok"), "{out}");
    assert!(out.contains("test fast ... ok"), "{out}");
    assert!(!out.contains("test slow ..."), "被忽略的测试不该跑：{out}");
    assert!(
        out.contains("test result: ok. 2 passed; 0 failed; 2 ignored"),
        "{out}"
    );
    assert_eq!(o.status.code(), Some(0));
}

#[test]
fn ignored_flag_runs_only_ignored() {
    let p = fixture("mixed", MIXED);
    let s = p.to_string_lossy().to_string();
    let o = run(&["test", "-j", "1", "--ignored", &s]);
    let out = stdout(&o);
    assert!(out.contains("test slow ... ok"), "{out}");
    assert!(
        out.contains("test panics_ignored ... ok"),
        "should_panic 在 --ignored 下仍然反向判：{out}"
    );
    assert!(!out.contains("test ok ..."), "非 ignored 的不该跑：{out}");
    // `--ignored` 下这些测试反而被跑了，不该再报 ignored
    assert!(out.contains("test result: ok. 2 passed; 0 failed"), "{out}");
    assert!(!out.contains(" ignored"), "不该有 ignored 计数：{out}");
    assert_eq!(o.status.code(), Some(0));
}

#[test]
fn list_marks_ignored_and_filters_to_them() {
    let p = fixture("mixed", MIXED);
    let s = p.to_string_lossy().to_string();
    let all = stdout(&run(&["test", "--list", &s]));
    assert!(all.contains("ok: test\n"), "{all}");
    assert!(all.contains("slow: test（忽略）\n"), "{all}");
    assert!(
        all.contains("panics_ignored: test（期望 panic，忽略）\n"),
        "{all}"
    );
    assert!(all.contains("fast: test\n"), "{all}");

    let only = stdout(&run(&["test", "--list", "--ignored", &s]));
    assert!(only.contains("slow: test（忽略）\n"), "{only}");
    assert!(only.contains("panics_ignored:"), "{only}");
    assert!(
        !only.contains("ok: test\n"),
        "--list --ignored 只列被忽略的：{only}"
    );
    assert!(!only.contains("fast: test\n"), "{only}");
}

#[test]
fn filter_hitting_only_ignored_says_skipped_not_no_match() {
    let p = fixture("mixed", MIXED);
    let s = p.to_string_lossy().to_string();
    let out = stdout(&run(&["test", "-j", "1", "--filter", "slow", &s]));
    assert!(
        out.contains("被 `#[ignore]` 跳过（加 `--ignored` 运行）"),
        "{out}"
    );
    assert!(!out.contains("没有匹配"), "别误导成 filter 写错：{out}");
    assert!(out.contains("1 ignored"), "{out}");
}

#[test]
fn ignored_on_non_test_function_is_rejected() {
    let p = fixture("not_test", "#[ignore]\nfn not_a_test() {}\nfn main() {}\n");
    let s = p.to_string_lossy().to_string();
    let o = run(&["check", &s]);
    let err = stderr(&o);
    assert!(err.contains("LX0296"), "{err}");
    assert!(
        err.contains("只能用在 `#[test]` 或 `#[bench]` 函数上"),
        "{err}"
    );
    assert_ne!(o.status.code(), Some(0));
}

#[test]
fn ignored_and_parallel_output_identical() {
    let p = fixture("mixed", MIXED);
    let s = p.to_string_lossy().to_string();
    let one = stdout(&run(&["test", "-j", "1", "--ignored", &s]));
    let four = stdout(&run(&["test", "-j", "4", "--ignored", &s]));
    assert_eq!(one, four, "串并行输出应逐字一致");
}
