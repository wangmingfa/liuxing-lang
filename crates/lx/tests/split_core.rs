//! `--split`（C14 多编译单元）+ 预置 core 的端到端回归：
//! 运行库要切出 lx_rt.h/.c，里面有多行函数头与跨行注释；core 的方法要落进某个单元
//! 且只出现一次。这里用多文件、多模块、跨模块调用 core 的工程对拍整段/切分两种构建。

use std::path::Path;
use std::process::Command;

fn write_project(dir: &Path) {
    std::fs::create_dir_all(dir.join("sub")).expect("建 sub 目录失败");
    std::fs::write(
        dir.join("main.lx"),
        "\
use @util::shout;
use @util::pick_first;
use @sub::calc::add;

fn main() {
    println(shout(\"  hi  \"))
    let mut xs: Vec<i64> = Vec::new()
    xs.push(4)
    xs.push(8)
    println(pick_first(xs))
    println(add(2, 3))
    println(\"ab\".repeat(2))
    println('7'.to_digit(10).unwrap_or(99))
}
",
    )
    .expect("写 main.lx 失败");
    std::fs::write(
        dir.join("util.lx"),
        "\
pub fn shout(s: str): str {
    return s.trim().to_upper()
}

pub fn pick_first(xs: Vec<i64>): i64 {
    return xs.first().unwrap_or(-1)
}
",
    )
    .expect("写 util.lx 失败");
    std::fs::write(
        dir.join("sub/calc.lx"),
        "\
pub fn add(a: i64, b: i64): i64 {
    return a + b
}
",
    )
    .expect("写 sub/calc.lx 失败");
}

const WANT: &str = "HI\n4\n5\nabab\n7\n";

#[test]
fn split_build_runs_core_methods_across_modules() {
    let dir = std::env::temp_dir().join(format!("lx-split-core-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    write_project(&dir);
    let main = dir.join("main.lx");

    // 整段编译作基准
    let plain = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&main)
        .output()
        .expect("启动 lx 失败");
    let plain_out = String::from_utf8_lossy(&plain.stdout).replace("\r\n", "\n");
    assert!(
        plain.status.success(),
        "stdout:\n{plain_out}\nstderr:\n{}",
        String::from_utf8_lossy(&plain.stderr)
    );

    // 切分编译：每个模块一个 .o，core 方法只能在一个单元里定义
    let exe = dir.join(if cfg!(windows) { "app.exe" } else { "app" });
    let split = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&main)
        .arg("--split")
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("启动 lx 失败");
    assert!(
        split.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&split.stdout),
        String::from_utf8_lossy(&split.stderr)
    );

    let run = Command::new(&exe).output().expect("运行切分产物失败");
    let run_out = String::from_utf8_lossy(&run.stdout).replace("\r\n", "\n");
    assert!(
        run.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );

    assert_eq!(plain_out, WANT);
    assert_eq!(run_out, plain_out, "切分产物与整段构建输出不一致");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 切出的 `lx_rt.h` 里不能混进函数体（多行函数头曾被当成变量声明）
#[test]
fn split_emit_c_keeps_bodies_out_of_header() {
    let dir = std::env::temp_dir().join(format!("lx-split-emit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    write_project(&dir);
    let cdir = dir.join("c");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(dir.join("main.lx"))
        .arg("--split")
        .arg("--emit-c")
        .arg("--c")
        .arg(&cdir)
        .output()
        .expect("启动 lx 失败");
    assert!(
        out.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let header = std::fs::read_to_string(cdir.join("lx_rt.h")).expect("读 lx_rt.h 失败");
    assert!(
        !header.contains("lx_task_spawn(lx_closure *task, size_t ret_size, void (*body)(void *, lx_rt_task *), lx_task_group *g) {"),
        "头文件里混进了函数体"
    );
    // 注释要完整：跨行注释不能只剩开头
    assert_eq!(
        header.matches("/*").count(),
        header.matches("*/").count(),
        "头文件里有未闭合注释"
    );

    // core 方法只在某一个单元里定义
    let mut defs = 0;
    for e in std::fs::read_dir(&cdir).expect("读目录失败") {
        let p = e.expect("遍历失败").path();
        if p.extension().and_then(|s| s.to_str()) != Some("c") {
            continue;
        }
        let src = std::fs::read_to_string(&p).expect("读单元失败");
        if src.contains("lx_impl_str_trim(lx_str v_self) {") {
            defs += 1;
        }
    }
    assert_eq!(defs, 1, "core 的 str::trim 定义出现在 {defs} 个单元里");

    let _ = std::fs::remove_dir_all(&dir);
}

/// 单个 `.lx` 用例：`--split` 与整段编译的 stdout、退出码都要一致。
///
/// 闭包 / 任务体 / trampoline 的定义曾经落进 `lx_prog.h` 并带 `static`，而头里
/// 已经有一条非 `static` 原型，于是每个单元都报
/// `static declaration of 'x' follows non-static declaration`——生成器自检现在还
/// 拦这种错放，这里盯的是实际编译能过且行为不变。
fn check_split_matches_plain(case: &str, want: &str) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core")
        .join(case);
    assert!(src.exists(), "缺用例 {case}");

    let plain = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&src)
        .output()
        .expect("启动 lx 失败");
    let plain_out = String::from_utf8_lossy(&plain.stdout).replace("\r\n", "\n");
    assert!(
        plain.status.success(),
        "{case} 整段编译就红了：stdout:\n{plain_out}\nstderr:\n{}",
        String::from_utf8_lossy(&plain.stderr)
    );
    assert_eq!(plain_out, want, "{case} 整段编译输出与预期不一致");

    let stem = case.trim_end_matches(".lx");
    let dir = std::env::temp_dir().join(format!("lx-split-case-{}-{stem}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    let exe = dir.join(if cfg!(windows) { "app.exe" } else { "app" });
    let split = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&src)
        .arg("--split")
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("启动 lx 失败");
    assert!(
        split.status.success(),
        "{case} 切分编译失败：stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&split.stdout),
        String::from_utf8_lossy(&split.stderr)
    );

    let run = Command::new(&exe).output().expect("运行切分产物失败");
    let run_out = String::from_utf8_lossy(&run.stdout).replace("\r\n", "\n");
    assert_eq!(
        run.status.code(),
        plain.status.code(),
        "{case} 切分产物退出码与整段不一致"
    );
    assert_eq!(run_out, plain_out, "{case} 切分产物与整段构建输出不一致");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 闭包（`spawn` / 队内闭包）的定义要落进 .c，不进头文件
#[test]
fn split_build_matches_plain_for_closure() {
    check_split_matches_plain("spawn_inline_closure.lx", "inline\ninline-blocking\n");
}

/// `async fn main` 的 task body 与 trampoline 同理
#[test]
fn split_build_matches_plain_for_async_main() {
    check_split_matches_plain("async_main.lx", "5\n30\n");
}

/// `impl Ord for P {}` 生成的 `lx_ord_<P>` 定义也不能落进头文件。
///
/// 它的调用点散在各单元（`<`、`sort()`、`dedup()` 都落到它），所以定义归 `*inst`
/// 单元、原型按引用注入各单元（第十七批起不进公共头）；这四条用例都带 Ord 结构体，
/// 各自跑一整段业务逻辑。
#[test]
fn split_build_matches_plain_for_ord_types() {
    let cases: &[(&str, &str)] = &[
        (
            "ord_cmp.lx",
            concat!(
                "true\n", "true\n", "true\n", "true\n", "less\n", "true\n", "true\n", "true\n",
                "true\n", "true\n", "true\n", "10\n", "20\n", "30\n",
            ),
        ),
        (
            "vec_min_max.lx",
            concat!(
                "1\n", "9\n", "pear\n", "empty\n", "1\n", "20\n", "30\n", "1\n", "1\n", "2\n",
                "0\n", "1\n",
            ),
        ),
        (
            "vec_ord_struct.lx",
            concat!(
                "true\n", "true\n", "false\n", "true\n", "true\n", "false\n", "true\n", "true\n",
                "false\n", "1\n", "2\n", "1\n", "9\n", "2\n", "0\n", "2\n", "1\n", "2\n", "1\n",
                "2\n", "true\n", "a\n", "b\n",
            ),
        ),
        (
            "vec_search.lx",
            concat!(
                "ok 2\n", "ok 0\n", "ok 3\n", "err 0\n", "err 2\n", "err 4\n", "err 0\n", "ok 1\n",
                "err 1\n", "ok 1\n", "err 2\n", "1\n", "3\n", "1\n", "2\n", "2\n", "1\n", "3\n",
                "true\n", "1\n",
            ),
        ),
    ];
    for (case, want) in cases {
        check_split_matches_plain(case, want);
    }
}

/// `lx run` 的切分路径运行结束后必须删掉自己在 TMPDIR 下创建的 `lx-split-*`
/// 临时目录（此前 `run` 分支提前 return，只删了 exe，目录要等 24h 清扫才消失）。
#[test]
fn split_run_cleans_temp_dir() {
    let base = std::env::temp_dir().join(format!("lx-split-clean-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let work = base.join("work");
    let tmp = base.join("tmp");
    std::fs::create_dir_all(&tmp).expect("建临时根目录失败");
    write_project(&work);

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg("--split")
        .arg(work.join("main.lx"))
        .env("TMPDIR", &tmp)
        .env("TMP", &tmp)
        .env("TEMP", &tmp)
        .env("LX_CACHE_ROOT", base.join("cache"))
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(
        out.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(stdout, WANT);

    let leftovers: Vec<String> = std::fs::read_dir(&tmp)
        .expect("读隔离临时目录失败")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("lx-split-"))
        .collect();
    assert!(leftovers.is_empty(), "lx run 遗留了临时目录: {leftovers:?}");
    let _ = std::fs::remove_dir_all(&base);
}
