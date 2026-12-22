//! `lx check` 反例诊断快照的端到端回归：直接驱动 CLI，不另写判定逻辑。
//!
//! 判定本身在 `lx check` 里（见 `src/check_snap.rs`）：源文件旁带专属标记的 `.snap`
//! 让 check 期望报错并逐字节比对诊断。这里只验证 CLI 的行为：
//! - 匹配 → 退出码 0、汇总 `Snapshots N matched`
//! - 诊断漂移 → 退出码 1、报「反例诊断不符」并打印期望/实际 diff
//! - 反例意外通过 → 退出码 1、报「期望报错」
//! - `--update` 刷新快照；首次可先 touch 空快照再刷新
//! - `lx test` 的输出快照（首行不是专属标记）不会被误认成反例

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

fn run(cwd: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(bin())
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("启动 lx 失败");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 进程专属临时目录，避免并行测试互相踩。
fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-checksnap-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 统计一个目录下反例快照数量（源文件旁的 .lx.snap）。
fn snapshot_count(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().to_string_lossy().ends_with(".lx.snap"))
        .count()
}

#[test]
fn repo_fixtures_match() {
    let root = repo_root();
    let dir = "examples/check_snapshots";
    let (code, out, err) = run(&root, &["check", dir]);
    assert_eq!(code, 0, "stdout:\n{out}\nstderr:\n{err}");
    // 快照数量随反例增减自动变化，不硬编码具体数字。
    let fixture_count = snapshot_count(&root.join(dir));
    assert!(fixture_count > 0, "没有找到任何反例快照");
    assert!(
        out.contains(&format!("Snapshots  {fixture_count} matched")),
        "stdout:\n{out}\n期望 Snapshots  {fixture_count} matched"
    );
}

const BAD_SRC: &str = "fn main() {\n    let x: i32 = \"a\"\n}\n";

/// 在临时目录造一个反例源码，用 `lx check --update` 生成正确快照，返回源码路径。
fn make_negative(dir: &Path, src_body: &str) -> String {
    let src = dir.join("case.lx");
    std::fs::write(&src, src_body).unwrap();
    std::fs::write(dir.join("case.lx.snap"), "").unwrap();
    let src_s = src.to_string_lossy().into_owned();
    let (code, out, err) = run(dir, &["check", "--update", &src_s]);
    assert_eq!(code, 0, "生成快照失败:\n{out}\n{err}");
    src_s
}

#[test]
fn diagnostic_drift_fails_with_diff() {
    let dir = tmp_dir("drift");
    let src = make_negative(&dir, BAD_SRC);
    // 把快照里的诊断码改坏：LX0211 → LX9999，实际诊断不变 → 不符
    let snap = dir.join("case.lx.snap");
    let text = std::fs::read_to_string(&snap).unwrap();
    assert_eq!(text.matches("LX0211").count(), 1);
    std::fs::write(&snap, text.replace("LX0211", "LX9999")).unwrap();

    let (code, out, err) = run(&dir, &["check", &src]);
    assert_eq!(code, 1, "stdout:\n{out}\nstderr:\n{err}");
    assert!(err.contains("反例诊断不符"), "{err}");
    assert!(err.contains("--- 快照（期望） ---"), "{err}");
    assert!(err.contains("--- 实际（check） ---"), "{err}");
    assert!(err.contains("LX9999"), "{err}");
}

#[test]
fn negative_that_now_passes_fails() {
    let dir = tmp_dir("fixed");
    let src = make_negative(&dir, BAD_SRC);
    // 快照期望报错，但源码改成合法 → 反例意外通过
    std::fs::write(Path::new(&src), "fn main() {\n    let x: i32 = 3\n}\n").unwrap();
    let (code, out, err) = run(&dir, &["check", &src]);
    assert_eq!(code, 1, "stdout:\n{out}\nstderr:\n{err}");
    assert!(err.contains("退出码不符：期望 1，实际 0"), "{err}");
    assert!(err.contains("没有产生任何诊断"), "{err}");
}

/// 纯 warning 反例：check 退出码 0，但 diagnostic 快照仍应匹配通过。
const WARN_SRC: &str = "struct Res { id: i32 }\n\
impl Res {\n\
    fn drop() { println(self.id) }\n\
}\n\
fn main() {\n\
    let r = Res { id: 1 }\n\
    let g = () => r.id\n\
    println(g())\n\
}\n";

#[test]
fn warning_negative_matches_with_exit_zero() {
    let dir = tmp_dir("warn");
    let src = make_negative(&dir, WARN_SRC);
    // --update 应写入退出码 0 的快照
    let snap_text = std::fs::read_to_string(dir.join("case.lx.snap")).unwrap();
    assert!(snap_text.contains("# 退出码：0"), "{snap_text}");
    assert!(snap_text.contains("W0111"), "{snap_text}");
    // 正常 check：warning 反例退出码 0 且诊断匹配 → 通过
    let (code, out, err) = run(&dir, &["check", &src]);
    assert_eq!(code, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("Snapshots  1 matched"), "{out}");
}

#[test]
fn warning_that_disappears_fails() {
    let dir = tmp_dir("warn-gone");
    let src = make_negative(&dir, WARN_SRC);
    // 源码改成不触发 warning → 没有诊断 → 反例失效
    std::fs::write(Path::new(&src), "fn main() { println(1) }\n").unwrap();
    let (code, out, err) = run(&dir, &["check", &src]);
    assert_eq!(code, 1, "stdout:\n{out}\nstderr:\n{err}");
    assert!(err.contains("反例诊断不符"), "{err}");
    assert!(err.contains("没有产生任何诊断"), "{err}");
}

#[test]
fn update_refreshes_and_initializes() {
    let dir = tmp_dir("update");
    let src = dir.join("bad.lx");
    let snap = dir.join("bad.lx.snap");
    std::fs::write(&src, "fn main() {\n    let x: i32 = \"a\"\n}\n").unwrap();
    let src_s = src.to_string_lossy().into_owned();

    // 首次：touch 空快照 → --update 写入带标记内容
    std::fs::write(&snap, "").unwrap();
    let (code, out, err) = run(&dir, &["check", "--update", &src_s]);
    assert_eq!(code, 0, "stdout:\n{out}\nstderr:\n{err}");
    let snap_text = std::fs::read_to_string(&snap).unwrap();
    assert!(
        snap_text.starts_with("# @lx-check-diagnostic-snapshot v1"),
        "{snap_text}"
    );
    assert!(snap_text.contains("LX0211"), "{snap_text}");

    // 刷新后再正常 check → 匹配
    let (code, out, err) = run(&dir, &["check", &src_s]);
    assert_eq!(code, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("Snapshots  1 matched"), "{out}");
}

#[test]
fn plain_lx_without_marker_is_normal_check() {
    // 没有专属标记的 .snap（哪怕存在）不会被当反例：普通 check 照常报错即退出 1。
    let dir = tmp_dir("plain");
    let src = dir.join("plain.lx");
    std::fs::write(&src, "fn main() {\n    let x: i32 = \"a\"\n}\n").unwrap();
    let (code, out, err) = run(&dir, &["check", "plain.lx"]);
    assert_eq!(code, 1, "stdout:\n{out}\nstderr:\n{err}");
    assert!(err.contains("LX0211"), "{err}");
    assert!(!out.contains("Snapshots"), "{out}");
}

#[test]
fn test_snapshot_header_not_treated_as_negative() {
    // `lx test` 的输出快照首行不是专属标记，check 不能把它当反例。
    let dir = tmp_dir("testsnap");
    let src = dir.join("tool.lx");
    std::fs::write(&src, "fn main() { println(1) }\n").unwrap();
    std::fs::write(
        dir.join("tool.lx.snap"),
        "# lx test 快照文件：由 `lx test --update` 生成，别手工改。\n\n<<< t >>>\n1\n",
    )
    .unwrap();
    let (code, out, err) = run(&dir, &["check", "tool.lx"]);
    assert_eq!(code, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(!out.contains("Snapshots"), "{out}");
}
