//! `lx check <md> --verify-output`：块跑不通算失败。
//!
//! 以前「块本身跑不通」被降级成「跳过」，于是运行期 panic 的示例一直绿着
//! （`docs/tutorial/08.collections.md` 的 drain 越界就是这么漏掉的）。
//!
//! 覆盖：
//! - 运行期 panic 的块：退出码 1，诊断里有「运行时退出码」
//! - 标了 `should-panic`：非零退出算过，退出码 0
//! - 标了 `should-panic` 却正常退出：退出码 1

use std::path::PathBuf;
use std::process::Command;

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn write_md(name: &str, body: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("lx-docverify-{}-{name}.md", std::process::id()));
    std::fs::write(&path, body).unwrap();
    path
}

const PANICS: &str =
    "```lx\nfn main() {\n    println(1)   // 输出 1\n    panic(\"boom\")\n}\n```\n";

#[test]
fn panicking_block_fails_the_gate() {
    let path = write_md("panic", PANICS);
    let out = run_lx(&["check", path.to_str().unwrap(), "--verify-output"]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "跑不通必须让门禁红：{stdout}");
    assert!(stdout.contains("失败（代码块没跑通）"), "stdout = {stdout}");
    assert!(stderr.contains("运行时退出码"), "诊断要说明原因：{stderr}");
}

#[test]
fn should_panic_block_passes_when_it_panics() {
    let body = PANICS.replacen("```lx\n", "```lx should-panic\n", 1);
    let path = write_md("should-panic", &body);
    let out = run_lx(&[
        "check",
        path.to_str().unwrap(),
        "--verify-output",
        "--verbose",
    ]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "stdout = {stdout}");
    assert!(stdout.contains("如期非零退出"), "stdout = {stdout}");
}

#[test]
fn should_panic_block_fails_when_it_returns_normally() {
    let body = "```lx should-panic\nfn main() {\n    println(1)   // 输出 1\n}\n```\n";
    let path = write_md("should-panic-clean", body);
    let out = run_lx(&["check", path.to_str().unwrap(), "--verify-output"]);
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr = {stderr}");
    assert!(stderr.contains("正常退出"), "stderr = {stderr}");
}

// ---- 并行化的保序回归 --------------------------------------------------
//
// `lx check --verify-output` 把 `.md` 里的块并行检查（`LX_JOBS`，默认 CPU 核数）。
// 判定逻辑与诊断文案必须与串行（`LX_JOBS=1`）逐字节一致——CI 和人都是按行号读的。
// 这块混了「输出校验通过 / 跳过 / 失败」多种形态，能把回填顺序与计数都锁住。

const MIXED: &str = "\
```lx
fn main() {
    println(1)   // 输出 1
}
```

```lx no-run
fn main() { println(2) }
```

```lx
fn main() {
    println(3)   // 输出 999
}
```

```lx
fn main() {
    println(4)   // 输出 4
}
```
";

fn run_lx_jobs(jobs: &str, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .env("LX_JOBS", jobs)
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

#[test]
fn parallel_check_matches_serial_byte_for_byte() {
    let path = write_md("parallel", MIXED);
    let p = path.to_str().unwrap();
    let args = ["check", p, "--verify-output"];
    let serial = run_lx_jobs("1", &args);
    let parallel = run_lx_jobs("4", &args);

    assert_eq!(
        serial.status.code(),
        parallel.status.code(),
        "退出码必须与串行一致"
    );
    assert_eq!(
        serial.stdout, parallel.stdout,
        "stdout 必须与串行逐字节一致（诊断保序）"
    );
    assert_eq!(
        serial.stderr, parallel.stderr,
        "stderr 必须与串行逐字节一致"
    );
    // 乱序用例默认只显示失败块与汇总：输出不符要保留，通过/跳过交给汇总。
    let default_out = String::from_utf8_lossy(&serial.stdout);
    assert!(default_out.contains("输出与注释不符"), "{default_out}");
    assert!(
        !default_out.contains("跳过（标记 no-run）"),
        "{default_out}"
    );
    assert!(
        default_out.contains("        Blocks  1 mismatch | 3 passed | 1 skipped (5)"),
        "{default_out}"
    );

    // --verbose 时明细与汇总都在，且串行/并行仍逐字节一致。
    let vargs = ["check", p, "--verify-output", "--verbose"];
    let vserial = run_lx_jobs("1", &vargs);
    let vparallel = run_lx_jobs("4", &vargs);
    let _ = std::fs::remove_file(&path);
    assert_eq!(vserial.status.code(), Some(1));
    assert_eq!(vserial.stdout, vparallel.stdout);
    assert_eq!(vserial.stderr, vparallel.stderr);
    let verbose_out = String::from_utf8_lossy(&vserial.stdout);
    assert!(verbose_out.contains("输出与注释不符"), "{verbose_out}");
    assert!(verbose_out.contains("跳过（标记 no-run）"), "{verbose_out}");
    assert!(verbose_out.contains("通过（"), "{verbose_out}");
}
