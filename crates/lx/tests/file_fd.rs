use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn lx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lx"))
}

/// 文件句柄最小集离线回归：`tests/core/file_fd.lx`。
#[test]
fn file_handle_offline_paths() {
    let tmp_file = std::env::temp_dir().join("lx_core_file_fd_test.txt");
    let _ = std::fs::remove_file(&tmp_file);
    let out = lx()
        .arg("run")
        .arg(repo_root().join("tests/core/file_fd.lx"))
        .output()
        .expect("启动 lx");
    let _ = std::fs::remove_file(&tmp_file);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "\
write_closed=false
after_close=true
idempotent=true
closed_read File: 已关闭
closed_write File: 已关闭
part_len=2
rest_len=3
eof_len=0
zero_len=0
closed_read File: 已关闭
empty_path File: 路径不能为空
missing_err=true
";
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    assert_eq!(stdout, want);
}
