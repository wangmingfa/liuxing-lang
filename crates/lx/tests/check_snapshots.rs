//! `lx check` 编译期反例的诊断快照（golden file）。
//!
//! `examples/check_fail/*.lx` 里的每个反例都必须让 check 非零退出；其规范化后的
//! stderr 诊断与退出码锁在同名 `.snap` 里逐字节比对。错误码、文案、行号、代码高亮
//! 任何一处漂移都会让门禁变红。
//!
//! 刷新快照（诊断有意变更时）：
//!   LX_UPDATE_CHECKS=1 cargo test -p lx --test check_snapshots
//!
//! 规范化：源文件路径统一替换成 `<FILE>`，消除相对/绝对路径差异；尾部空白去掉。
//! stdout 汇总是诊断的派生信息，不纳入快照；Duration / 进度条只在 TTY 出现，
//! 测试用 Command::output() 管道捕获，天然没有。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lx")
}

/// 仓库根：CARGO_MANIFEST_DIR 是 `<repo>/crates/lx`。
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("定位仓库根失败")
}

fn fixtures_dir() -> PathBuf {
    repo_root().join("examples/check_fail")
}

fn snap_path(src: &Path) -> PathBuf {
    let mut name: OsString = src.as_os_str().to_owned();
    name.push(".snap");
    PathBuf::from(name)
}

/// 把诊断里的源文件路径换成占位符，消除调用方式差异。
fn normalize(diag: &str, src: &Path) -> String {
    let rel = src.strip_prefix(repo_root()).unwrap_or(src);
    let rel_s = rel.to_str().expect("非 UTF-8 路径");
    let abs_s = src.to_str().expect("非 UTF-8 路径");
    diag.replace(abs_s, "<FILE>")
        .replace(rel_s, "<FILE>")
        .trim_end()
        .to_string()
}

fn render_snap(file_name: &str, exit_code: Option<i32>, diag: &str) -> String {
    let code = exit_code
        .map(|c| c.to_string())
        .unwrap_or_else(|| "?".into());
    format!(
        "# lx check 诊断快照：由 `LX_UPDATE_CHECKS=1 cargo test -p lx --test check_snapshots` 生成，别手工改。\n\
# 诊断中的源文件路径已规范化为 <FILE>；stdout 汇总与耗时不纳入。\n\
# 退出码：{code}\n\
\n\
<<< {file_name} >>>\n\
{diag}\n"
    )
}

fn collect_fixtures() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(fixtures_dir())
        .expect("读 examples/check_fail 失败")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "lx"))
        .collect();
    files.sort();
    files
}

#[test]
fn check_diagnostic_snapshots() {
    let update = std::env::var_os("LX_UPDATE_CHECKS").is_some();
    let files = collect_fixtures();
    assert!(!files.is_empty(), "examples/check_fail 下没有反例文件");

    let mut failures = Vec::new();
    let mut updated = 0;
    let root = repo_root();

    for src in &files {
        let rel = src.strip_prefix(&root).unwrap_or(src);
        let out = Command::new(bin())
            .current_dir(&root)
            .arg("check")
            .arg(rel)
            .output()
            .expect("启动 lx 失败");

        assert!(
            out.status.code() != Some(0),
            "反例 {} 竟然 check 通过，失去反例意义",
            src.display()
        );

        let stderr = String::from_utf8_lossy(&out.stderr);
        let diag = normalize(&stderr, src);
        let snap = snap_path(src);
        let name = src.file_name().unwrap().to_string_lossy();
        let expected = render_snap(&name, out.status.code(), &diag);

        if update {
            std::fs::write(&snap, &expected).unwrap();
            updated += 1;
            continue;
        }

        let actual = std::fs::read_to_string(&snap).unwrap_or_else(|_| {
            panic!(
                "缺少快照 {}，用 LX_UPDATE_CHECKS=1 cargo test -p lx --test check_snapshots 生成",
                snap.display()
            )
        });
        if actual != expected {
            failures.push(format!(
                "---- {} 快照不符 ----\n期望（快照）：\n{}\n实际（check）：\n{}",
                snap.display(),
                actual,
                expected
            ));
        }
    }

    if update {
        println!("已更新 {updated} 个 check 诊断快照");
        return;
    }

    assert!(
        failures.is_empty(),
        "{} 个反例诊断快照不符：\n{}",
        failures.len(),
        failures.join("\n")
    );
}
