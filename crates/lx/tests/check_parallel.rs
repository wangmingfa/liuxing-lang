//! `lx check` 多文件并行：输出顺序、退出码与串行逐字节一致，`-j` 与 `LX_JOBS` 优先级。

use std::path::PathBuf;
use std::process::{Command, Output};

fn lx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lx"))
}

fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-checkpar-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, body) in files {
        let path = dir.join(file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, body).unwrap();
    }
    dir
}

const WARN: &str = "struct Res { id: i32 }\n\
impl Res {\n\
    fn drop() { println(self.id) }\n\
}\n\
fn main() {\n\
    let r = Res { id: 1 }\n\
    let g = () => r.id\n\
    println(g())\n\
}\n";
const BAD: &str = "fn main() {\n    let x: i32 = \"a\"\n}\n";
const BROKEN: &str = "fn main( {}\n";

fn run(args: &[&str], jobs_env: Option<&str>) -> Output {
    let mut c = lx();
    c.args(args);
    if let Some(j) = jobs_env {
        c.env("LX_JOBS", j);
    }
    c.output().expect("启动 lx 失败")
}

fn same(a: &Output, b: &Output) {
    assert_eq!(a.status.code(), b.status.code());
    assert_eq!(a.stdout, b.stdout, "stdout 不一致");
    assert_eq!(a.stderr, b.stderr, "stderr 不一致");
}

#[test]
fn serial_and_parallel_output_are_byte_identical() {
    let dir = fixture(
        "identical",
        &[
            ("a_ok.lx", "fn main() { println(1) }\n"),
            ("b_warn.lx", WARN),
            ("c_bad.lx", BAD),
            ("d_broken.lx", BROKEN),
            ("e_ok.lx", "fn main() { println(2) }\n"),
        ],
    );
    let files: Vec<String> = ["a_ok.lx", "b_warn.lx", "c_bad.lx", "d_broken.lx", "e_ok.lx"]
        .iter()
        .map(|f| dir.join(f).to_string_lossy().to_string())
        .collect();
    let mut base = vec!["check"];
    base.extend(files.iter().map(|s| s.as_str()));

    let serial = {
        let mut args = vec!["check", "-j", "1"];
        args.extend(files.iter().map(|s| s.as_str()));
        run(&args, None)
    };
    let parallel = {
        let mut args = vec!["check", "-j", "4"];
        args.extend(files.iter().map(|s| s.as_str()));
        run(&args, None)
    };
    let default = run(&base, None);

    assert_eq!(serial.status.code(), Some(1));
    same(&serial, &parallel);
    same(&serial, &default);

    // 默认只留告警/错误与末尾汇总，不打印逐文件成功日志。
    let out = String::from_utf8_lossy(&serial.stdout);
    assert!(!out.contains("检查通过"), "默认不应有成功日志：\n{out}");
    assert!(!out.contains("a_ok.lx"), "默认不应列成功文件：\n{out}");
    assert_eq!(
        out.as_ref(),
        "Check Files  2 failed | 3 passed (5)\n   Warnings  1\n     Errors  2\n",
        "汇总应前置空行且标签/数值列对齐：\n{out}"
    );

    // --verbose 恢复逐文件明细，且 stdout 按命令行文件顺序回放
    let mut v1: Vec<String> = vec!["check".into(), "--verbose".into(), "-j".into(), "1".into()];
    v1.extend(files.iter().cloned());
    let v4: Vec<String> = {
        let mut v = v1.clone();
        v[3] = "4".into();
        v
    };
    let v1_args: Vec<&str> = v1.iter().map(String::as_str).collect();
    let v4_args: Vec<&str> = v4.iter().map(String::as_str).collect();
    let vserial = run(&v1_args, None);
    let vparallel = run(&v4_args, None);
    same(&vserial, &vparallel);
    let vout = String::from_utf8_lossy(&vserial.stdout);
    let a = vout.find("a_ok.lx").unwrap();
    let b = vout.find("b_warn.lx").unwrap();
    let e = vout.find("e_ok.lx").unwrap();
    assert!(a < b && b < e, "verbose stdout 顺序不对：\n{vout}");
    assert!(vout.contains("a_ok.lx: 词法、语法与语义检查通过"), "{vout}");
    assert!(
        vout.contains("Check Files  2 failed | 3 passed (5)"),
        "{vout}"
    );
    // 并行与串行 stderr 里诊断都包含各文件的错误/告警
    let err = String::from_utf8_lossy(&parallel.stderr);
    assert!(err.contains("W0111"), "{err}");
    assert!(err.contains("c_bad.lx"), "{err}");
    assert!(err.contains("d_broken.lx"), "{err}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lx_jobs_env_overrides_default_and_dash_j_wins() {
    let dir = fixture(
        "env",
        &[
            ("a.lx", "fn main() {}\n"),
            ("b.lx", "fn main() {}\n"),
            ("c.lx", BAD),
        ],
    );
    let files: Vec<String> = ["a.lx", "b.lx", "c.lx"]
        .iter()
        .map(|f| dir.join(f).to_string_lossy().to_string())
        .collect();
    let mut args = vec!["check"];
    args.extend(files.iter().map(|s| s.as_str()));

    let env_serial = run(&args, Some("1"));
    let mut args_j4 = vec!["check", "-j", "4"];
    args_j4.extend(files.iter().map(|s| s.as_str()));
    let dash_j = run(&args_j4, Some("1")); // -j 优先于 LX_JOBS=1
    same(&env_serial, &dash_j);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mixed_lx_and_markdown_keep_command_line_order() {
    let dir = fixture(
        "mixed",
        &[
            ("a.lx", "fn main() {}\n"),
            (
                "b.md",
                "```lx\nfn main() {\n    println(1)   // 输出 1\n}\n```\n",
            ),
            ("c.lx", "fn main() {}\n"),
        ],
    );
    let a = dir.join("a.lx");
    let b = dir.join("b.md");
    let c = dir.join("c.lx");
    let out = run(
        &[
            "check",
            "-j",
            "4",
            "--verbose",
            "--verify-output",
            a.to_str().unwrap(),
            b.to_str().unwrap(),
            c.to_str().unwrap(),
        ],
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let pa = stdout.find("a.lx:").unwrap();
    let pb = stdout.find("b.md:").unwrap();
    let pc = stdout.find("c.lx:").unwrap();
    assert!(pa < pb && pb < pc, "输出顺序不对：\n{stdout}");
    assert!(stdout.contains(" Block  Files  3 passed (3)") == false);
    assert!(stdout.contains("Check Files  3 passed (3)"), "{stdout}");
    assert!(stdout.contains("     Blocks  1 passed (1)"), "{stdout}");

    // 默认模式只打汇总（不打印 a.lx/b.md/c.lx 明细）
    let quiet = run(
        &[
            "check",
            "-j",
            "4",
            "--verify-output",
            a.to_str().unwrap(),
            b.to_str().unwrap(),
            c.to_str().unwrap(),
        ],
        None,
    );
    let qout = String::from_utf8_lossy(&quiet.stdout);
    assert!(quiet.status.success(), "{qout}");
    assert!(!qout.contains("检查通过"), "{qout}");
    assert_eq!(
        qout.as_ref(),
        "Check Files  3 passed (3)\n     Blocks  1 passed (1)\n",
        "{qout}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invalid_jobs_value_is_rejected() {
    let dir = fixture("badjob", &[("a.lx", "fn main() {}\n")]);
    let path = dir.join("a.lx");
    let p = path.to_str().unwrap();
    let bad_cases = vec![vec!["check", "-j", "0", p], vec!["check", "--jobs=abc", p]];
    for bad in &bad_cases {
        let out = run(bad, None);
        assert_eq!(out.status.code(), Some(2), "{bad:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("正整数"), "stderr: {err}");
    }
    // 紧凑写法 `-j2` 与 `--jobs=2` 都接受
    let good_cases = vec![vec!["check", "-j2", p], vec!["check", "--jobs=2", p]];
    for good in &good_cases {
        let out = run(good, None);
        assert!(
            out.status.success(),
            "{good:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn directory_argument_recursively_collects_checkable_files_sorted() {
    let dir = fixture(
        "dirrec",
        &[
            ("b.lx", "fn main() { println(2) }\n"),
            ("a.lx", "fn main() { println(1) }\n"),
            (
                "sub/deep/doc.md",
                "```lx\nfn main() {\n    println(3)   // 输出 3\n}\n```\n",
            ),
            (
                "sub/x.markdown",
                "```lx\nfn main() {\n    println(4)   // 输出 4\n}\n```\n",
            ),
            ("sub/z.lx", "fn main() { println(5) }\n"),
            ("sub/deep/notes.txt", "不是 lx/md，应跳过\n"),
            (".hidden/bad.lx", BAD),
            (".dot.lx", BAD),
            ("sub/.hidden.md", "```lx\nfn main( {\n```\n"),
        ],
    );
    let d = dir.to_str().unwrap();

    let quiet1 = run(&["check", "-j", "1", "--verify-output", d], None);
    let quiet4 = run(&["check", "-j", "4", "--verify-output", d], None);
    same(&quiet1, &quiet4);
    assert!(
        quiet1.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&quiet1.stderr)
    );
    let qout = String::from_utf8_lossy(&quiet1.stdout);
    assert_eq!(
        qout.as_ref(),
        "Check Files  5 passed (5)\n     Blocks  2 passed (2)\n",
        "目录递归应收集 .lx/.md/.markdown 并跳过隐藏项：\n{qout}"
    );

    let verb = run(
        &["check", "-j", "4", "--verbose", "--verify-output", d],
        None,
    );
    assert!(
        verb.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&verb.stderr)
    );
    let vout = String::from_utf8_lossy(&verb.stdout);
    // Windows 输出路径含 `\`，统一成 `/` 再按相对路径片段查找（仅测试断言用）。
    let vnorm = vout.replace('\\', "/");
    let a = vnorm.find("a.lx").expect(&vout);
    let b = vnorm.find("b.lx").expect(&vout);
    let doc = vnorm.find("deep/doc.md").expect(&vout);
    let x = vnorm.find("x.markdown").expect(&vout);
    let z = vnorm.find("sub/z.lx").expect(&vout);
    assert!(
        a < b && b < doc && doc < x && x < z,
        "目录展开后应按路径排序：\n{vout}"
    );
    assert!(!vout.contains(".hidden"), "不应展开隐藏目录/文件：\n{vout}");
    assert!(vout.contains("Check Files  5 passed (5)"), "{vout}");
    assert!(vout.contains("     Blocks  2 passed (2)"), "{vout}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn directory_and_file_arguments_preserve_cli_order() {
    let dir = fixture(
        "dirmix",
        &[
            ("first.lx", "fn main() {}\n"),
            ("pkg/a.lx", "fn main() {}\n"),
            ("pkg/b.lx", "fn main() {}\n"),
            ("last.lx", "fn main() {}\n"),
        ],
    );
    let first = dir.join("first.lx");
    let last = dir.join("last.lx");
    let pkg = dir.join("pkg");
    let out = run(
        &[
            "check",
            "-j",
            "4",
            "--verbose",
            first.to_str().unwrap(),
            pkg.to_str().unwrap(),
            last.to_str().unwrap(),
        ],
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let snorm = stdout.replace('\\', "/");
    let pf = snorm.find("first.lx").expect(&stdout);
    let pa = snorm.find("pkg/a.lx").expect(&stdout);
    let pb = snorm.find("pkg/b.lx").expect(&stdout);
    let pl = snorm.find("last.lx").expect(&stdout);
    assert!(
        pf < pa && pa < pb && pb < pl,
        "混合参数顺序不对：\n{stdout}"
    );
    assert!(stdout.contains("Check Files  4 passed (4)"), "{stdout}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn directory_without_checkable_files_is_an_error() {
    let dir = fixture(
        "dirempty",
        &[
            ("readme.txt", "no lx here\n"),
            (".hidden.lx", "fn main() {}\n"),
        ],
    );
    let out = run(&["check", dir.to_str().unwrap()], None);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("没有找到可检查的文件"), "stderr: {err}");

    let noargs = run(&["check"], None);
    assert_eq!(noargs.status.code(), Some(2));
    let err = String::from_utf8_lossy(&noargs.stderr);
    assert!(err.contains("需要一个源文件或目录"), "stderr: {err}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stream_single_job_is_byte_identical_to_non_stream() {
    // -j 1 时完成顺序就是命令行顺序，流式与攒后回放应逐字节一致；
    // 这同时验证「即时 emit 过的不再二次输出」——否则诊断会翻倍。
    let dir = fixture(
        "stream1",
        &[
            ("a_ok.lx", "fn main() { println(1) }\n"),
            ("b_warn.lx", WARN),
            ("c_bad.lx", BAD),
            ("d_broken.lx", BROKEN),
            ("e_ok.lx", "fn main() { println(2) }\n"),
        ],
    );
    let files: Vec<String> = ["a_ok.lx", "b_warn.lx", "c_bad.lx", "d_broken.lx", "e_ok.lx"]
        .iter()
        .map(|f| dir.join(f).to_string_lossy().to_string())
        .collect();

    let mut plain = vec!["check", "--no-cache", "-j", "1"];
    plain.extend(files.iter().map(|s| s.as_str()));
    let mut streaming = vec!["check", "--no-cache", "--stream", "-j", "1"];
    streaming.extend(files.iter().map(|s| s.as_str()));

    let a = run(&plain, None);
    let b = run(&streaming, None);
    assert_eq!(a.status.code(), Some(1));
    same(&a, &b);

    // 诊断各出现一次（重复 emit 会让计数翻倍）
    let err = String::from_utf8_lossy(&b.stderr);
    assert_eq!(err.matches("W0111").count(), 1, "warning 重复：\n{err}");
    assert_eq!(err.matches("LX0211").count(), 1, "error 重复：\n{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stream_parallel_emits_diagnostics_once_with_summary_last() {
    let dir = fixture(
        "streamp",
        &[
            ("a_ok.lx", "fn main() { println(1) }\n"),
            ("b_warn.lx", WARN),
            ("c_bad.lx", BAD),
            ("d_ok.lx", "fn main() { println(2) }\n"),
        ],
    );
    let files: Vec<String> = ["a_ok.lx", "b_warn.lx", "c_bad.lx", "d_ok.lx"]
        .iter()
        .map(|f| dir.join(f).to_string_lossy().to_string())
        .collect();
    let mut args = vec!["check", "--no-cache", "--stream", "-j", "4"];
    args.extend(files.iter().map(|s| s.as_str()));
    let out = run(&args, None);
    assert_eq!(out.status.code(), Some(1));

    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err.matches("W0111").count(), 1, "warning 重复：\n{err}");
    assert_eq!(err.matches("LX0211").count(), 1, "error 重复：\n{err}");
    // 汇总只在 stdout 末尾出现一次
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.matches("Check Files").count(),
        1,
        "汇总重复：\n{stdout}"
    );
    assert!(
        stdout.contains("Check Files  1 failed | 3 passed (4)"),
        "{stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stream_mixed_lx_and_markdown_does_not_duplicate() {
    let dir = fixture(
        "streammix",
        &[
            ("a.lx", "fn main() {}\n"),
            (
                "b.md",
                "```lx\nfn main() {\n    println(1)   // 输出 1\n}\n```\n",
            ),
            ("c.lx", BAD),
        ],
    );
    let a = dir.join("a.lx");
    let b = dir.join("b.md");
    let c = dir.join("c.lx");
    let out = run(
        &[
            "check",
            "--no-cache",
            "--stream",
            "-j",
            "4",
            "--verify-output",
            a.to_str().unwrap(),
            b.to_str().unwrap(),
            c.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err.matches("LX0211").count(), 1, "error 重复：\n{err}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.matches("Check Files").count(), 1, "{stdout}");
    assert!(
        stdout.contains("Check Files  1 failed | 2 passed (3)"),
        "{stdout}"
    );
    assert!(stdout.contains("Blocks  1 passed (1)"), "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}
