//! Winc 复刻回归：M1 模型示例、无头界面快照 PNG、文件打开/状态输出；
//! M2 交互控制器示例、按键脚本驱动的多标签编辑会话。
//!
//! 入口是仓库内的 `packages/winc/main.lx` 与 `packages/winc/examples/model_check/main.lx`，
//! 走用户日常路径 `lx run`。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-winc-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_lx(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .current_dir(repo_root())
        .args(args)
        .output()
        .expect("启动 lx 失败");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn png_dims(path: &Path) -> (u32, u32) {
    let bytes = fs::read(path).unwrap();
    assert!(bytes.len() > 24, "PNG 太短");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG 签名不对");
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w, h)
}

#[test]
fn winc_model_check_example_matches_expectation() {
    let (ok, stdout, stderr) = run_lx(&["run", "packages/winc/examples/model_check/main.lx"]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "model_check=ok\n", "stderr:\n{stderr}");
}

#[test]
fn winc_interaction_check_example_matches_expectation() {
    let (ok, stdout, stderr) = run_lx(&["run", "packages/winc/examples/interaction_check/main.lx"]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "interaction_check=ok\n", "stderr:\n{stderr}");
}

#[test]
fn winc_headless_snapshot_outputs_png() {
    let dir = temp_dir("snapshot");
    let png = dir.join("winc.png");
    let png_arg = png.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/winc/main.lx",
        "--",
        "--width",
        "320",
        "--height",
        "200",
        "--out",
        &png_arg,
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = format!(
        "snapshot={}\n\
         winc=0.1.0\n\
         tabs=1\n\
         file=main.lx\n\
         language=Liuxing\n\
         lines=6\n\
         cursor=0:0\n\
         dirty=false\n\
         matches=1\n",
        png.display()
    );
    assert!(
        stdout.starts_with(&want),
        "输出头部不符\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("png_bytes="), "stdout:\n{stdout}");
    assert!(
        stderr.contains("winc: 开始渲染 320x200 快照"),
        "缺少渲染开始提示\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains("winc: 渲染完成，开始编码 PNG"),
        "缺少编码开始提示\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains("winc: PNG 编码 100% — PNG 编码完成"),
        "缺少编码完成进度\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("winc: PNG 编码完成，写入 {}", png.display())),
        "缺少写入提示\nstderr:\n{stderr}"
    );
    assert_eq!(png_dims(&png), (320, 200));
    let len = fs::metadata(&png).unwrap().len();
    assert!(len > 500, "PNG 太小：{len}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn winc_summary_without_out_skips_png_encoding() {
    let (ok, stdout, stderr) = run_lx(&["run", "packages/winc/main.lx"]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("winc=0.1.0\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("png_bytes=0\n"), "stdout:\n{stdout}");
    assert!(!stdout.contains("snapshot="), "stdout:\n{stdout}");
    assert!(
        !stderr.contains("winc: PNG 编码"),
        "无 --out 不应输出编码进度\nstderr:\n{stderr}"
    );
}

#[test]
fn winc_opens_utf8_file_and_reports_status() {
    let dir = temp_dir("open");
    let src = dir.join("sample.lx");
    fs::write(&src, "fn main() {\n    // 流星\n}\n").unwrap();
    let png = dir.join("open.png");
    let src_arg = src.to_string_lossy().into_owned();
    let png_arg = png.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/winc/main.lx",
        "--",
        &src_arg,
        "--query",
        "流星",
        "--width",
        "320",
        "--height",
        "200",
        "--out",
        &png_arg,
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("file=sample.lx\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("language=Liuxing\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("lines=4\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("matches=1\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("tree=1\n"), "stdout:\n{stdout}");
    assert!(
        stdout.contains(&format!("status=Opened {src_arg}\n")),
        "stdout:\n{stdout}"
    );
    assert_eq!(png_dims(&png), (320, 200));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn winc_keys_script_edits_and_switches_tabs() {
    let dir = temp_dir("keys");
    let a = dir.join("a.lx");
    let b = dir.join("b.lx");
    fs::write(&a, "fn a() {}\n").unwrap();
    fs::write(&b, "fn b() {}\n").unwrap();
    let png = dir.join("keys.png");
    let a_arg = a.to_string_lossy().into_owned();
    let b_arg = b.to_string_lossy().into_owned();
    let png_arg = png.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/winc/main.lx",
        "--",
        &a_arg,
        "--open",
        &b_arg,
        "--keys",
        "Right,Right,End,TabPrev,Right,End",
        "--width",
        "320",
        "--height",
        "200",
        "--out",
        &png_arg,
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("tabs=2\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("file=a.lx\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("tree=2\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("cursor=0:9\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("status=Tab a.lx\n"), "stdout:\n{stdout}");
    assert_eq!(png_dims(&png), (320, 200));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn winc_reports_missing_file() {
    let missing =
        std::env::temp_dir().join(format!("lx-winc-does-not-exist-{}.lx", std::process::id()));
    let arg = missing.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&["run", "packages/winc/main.lx", "--", &arg]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        stdout.contains("winc: 无法打开 "),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

#[test]
fn winc_tree_lists_directory_and_tracks_root() {
    let dir = temp_dir("tree");
    let sub = dir.join("sub");
    fs::create_dir_all(&sub).unwrap();
    let a = dir.join("a.lx");
    let b = dir.join("b.txt");
    fs::write(&a, "fn a() {}\n").unwrap();
    fs::write(&b, "hello\n").unwrap();
    let dir_arg = dir.to_string_lossy().into_owned();
    let a_arg = a.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/winc/main.lx",
        "--",
        &a_arg,
        "--root",
        &dir_arg,
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("file=a.lx\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("tree=3\n"), "stdout:\n{stdout}");
    assert!(
        stdout.contains(&format!("status=Opened {a_arg}\n")),
        "stdout:\n{stdout}"
    );

    // 位置参数直接给目录：根目录切成该目录、打开内置演示文本。
    let (ok2, stdout2, stderr2) = run_lx(&["run", "packages/winc/main.lx", "--", &dir_arg]);
    assert!(ok2, "stdout:\n{stdout2}\nstderr:\n{stderr2}");
    assert!(stdout2.contains("file=main.lx\n"), "stdout:\n{stdout2}");
    assert!(stdout2.contains("tree=3\n"), "stdout:\n{stdout2}");
    assert!(
        stdout2.contains("status=Opened packages/winc/main.lx\n"),
        "stdout:\n{stdout2}"
    );
    let _ = fs::remove_dir_all(&dir);
}
