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
