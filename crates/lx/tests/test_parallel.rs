//! `lx test -j N` 的并行度：并行只该影响快慢，不该影响看到的东西。
//!
//! 覆盖：
//! - 多文件目录 `-j 1` 与 `-j 4` 的 stdout 逐字节相同（打印按文件顺序重放）
//! - 单文件多测试：结果行仍按声明顺序（并行执行不改变打印顺序）
//! - 并行下失败计数与退出码
//! - `-j 0` / `-j x` 报错，退出码 2
//! - 不同目录里的同名 `a.lx` 并行不互相覆盖临时产物
//! - 多个坏文件的编译诊断仍按文件顺序进 stderr

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// 造一个临时目录，写入 `(文件名, 内容)`；同名目录先清空。
fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-par-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    for (f, src) in files {
        std::fs::write(dir.join(f), src).expect("写临时源文件失败");
    }
    dir
}

fn lx(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn run_dir(dir: &Path, jobs: Option<&str>) -> Output {
    let mut args: Vec<&str> = vec!["test"];
    if let Some(j) = jobs {
        args.push("-j");
        args.push(j);
    }
    let d = dir.to_str().unwrap();
    args.push(d);
    lx(&args)
}

/// 六个测试分布在三个文件里：足够让 `-j 4` 真的并发（而不是退化成串行）。
const THREE_FILES: &[(&str, &str)] = &[
    (
        "a.lx",
        "#[test]\nfn a1() {\n    assert(1 == 1)\n}\n#[test]\nfn a2() {\n    assert(2 == 2)\n}\n",
    ),
    (
        "b.lx",
        "#[test]\nfn b1() {\n    assert(true)\n}\n#[test]\nfn b2() {\n    assert(4 > 3)\n}\n",
    ),
    (
        "c.lx",
        "#[test]\nfn c1() {\n    assert(!false)\n}\n#[test]\nfn c2() {\n    assert(6 + 1 == 7)\n}\n",
    ),
];

#[test]
fn parallel_stdout_matches_serial() {
    let dir = fixture("same-output", THREE_FILES);
    let serial = run_dir(&dir, Some("1"));
    let parallel = run_dir(&dir, Some("4"));
    let s = String::from_utf8_lossy(&serial.stdout).to_string();
    let p = String::from_utf8_lossy(&parallel.stdout).to_string();
    assert!(serial.status.success(), "串行应通过：\n{s}");
    assert!(parallel.status.success(), "并行应通过：\n{p}");
    assert_eq!(s, p, "并行与串行的 stdout 应逐字节相同");
    assert!(p.contains("test result: ok. 6 passed; 0 failed"), "{p}");
}

#[test]
fn parallel_keeps_declaration_order() {
    let dir = fixture(
        "order",
        &[(
            "t.lx",
            "#[test]\nfn t_one() {\n    assert(true)\n}\n#[test]\nfn t_two() {\n    assert(true)\n}\n#[test]\nfn t_three() {\n    assert(true)\n}\n#[test]\nfn t_four() {\n    assert(true)\n}\n",
        )],
    );
    let out = run_dir(&dir, Some("4"));
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let idx = |needle: &str| {
        stdout
            .find(needle)
            .unwrap_or_else(|| panic!("没找到 `{needle}`：\n{stdout}"))
    };
    assert!(
        idx("test t_one ... ok") < idx("test t_two ... ok"),
        "{stdout}"
    );
    assert!(
        idx("test t_two ... ok") < idx("test t_three ... ok"),
        "{stdout}"
    );
    assert!(
        idx("test t_three ... ok") < idx("test t_four ... ok"),
        "{stdout}"
    );
}

#[test]
fn parallel_failure_count_and_exit_code() {
    let dir = fixture(
        "failure",
        &[
            (
                "a.lx",
                "#[test]\nfn ok_a() {\n    assert(true)\n}\n#[test]\nfn bad_a() {\n    assert_eq(1, 2)\n}\n",
            ),
            (
                "b.lx",
                "#[test]\nfn ok_b() {\n    assert(true)\n}\n#[test]\n#[should_panic]\nfn panics_b() {\n    panic(\"boom\")\n}\n",
            ),
        ],
    );
    let out = run_dir(&dir, Some("4"));
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(!out.status.success(), "有失败应非零退出：\n{stdout}");
    assert!(stdout.contains("test bad_a ... FAILED"), "{stdout}");
    assert!(
        stdout.contains("assert_eq failed: left = 1, right = 2"),
        "{stdout}"
    );
    assert!(stdout.contains("test panics_b ... ok"), "{stdout}");
    assert!(
        stdout.contains("test result: FAILED. 3 passed; 1 failed"),
        "{stdout}"
    );
}

#[test]
fn jobs_zero_and_garbage_rejected() {
    let dir = fixture("bad-jobs", THREE_FILES);
    for bad in ["0", "x"] {
        let out = run_dir(&dir, Some(bad));
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        assert_eq!(out.status.code(), Some(2), "`-j {bad}` 应退出 2：{stderr}");
        assert!(stderr.contains("需要一个正整数"), "{stderr}");
    }
}

#[test]
fn same_stem_in_two_dirs_do_not_collide() {
    // 并行时同一进程会同时编译两个 `a.lx`：临时产物名若只带文件名，会互相覆盖。
    let d1 = fixture(
        "dup1",
        &[("a.lx", "#[test]\nfn one() {\n    assert(1 == 1)\n}\n")],
    );
    let d2 = fixture(
        "dup2",
        &[("a.lx", "#[test]\nfn two() {\n    assert(2 == 2)\n}\n")],
    );
    let (p1, p2) = (d1.to_str().unwrap(), d2.to_str().unwrap());
    let out = lx(&["test", "-j", "2", p1, p2]);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        out.status.success(),
        "同名文件应各自编过：\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("test one ... ok"), "{stdout}");
    assert!(stdout.contains("test two ... ok"), "{stdout}");
}

#[test]
fn diagnostics_keep_file_order() {
    // 并行准备阶段：两个坏文件的诊断都得留着，且按文件顺序重放。
    let dir = fixture(
        "diag",
        &[
            (
                "a_bad.lx",
                "#[test]\nfn a_broken() {\n    let x = 1 + \"s\"\n}\n",
            ),
            ("b_good.lx", "#[test]\nfn b_ok() {\n    assert(true)\n}\n"),
            (
                "c_bad.lx",
                "#[test]\nfn c_broken() {\n    let y = true + 1\n}\n",
            ),
        ],
    );
    for jobs in ["1", "4"] {
        let out = run_dir(&dir, Some(jobs));
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(!out.status.success(), "-j {jobs} 有坏文件应非零退出");
        let a = stderr
            .find("a_bad.lx")
            .unwrap_or_else(|| panic!("-j {jobs} 缺 a_bad 诊断：\n{stderr}"));
        let c = stderr
            .find("c_bad.lx")
            .unwrap_or_else(|| panic!("-j {jobs} 缺 c_bad 诊断：\n{stderr}"));
        assert!(a < c, "-j {jobs} 诊断应按文件顺序：\n{stderr}");
    }
}
