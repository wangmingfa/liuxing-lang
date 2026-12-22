use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// core::file 目录/文件类型/整文件文本读写回归：`tests/core/file_dir.lx`。
#[test]
fn file_dir_and_text_helpers() {
    let base = std::env::temp_dir().join(format!("lx-core-file-dir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("sub")).unwrap();
    std::fs::write(base.join("z_bad.bin"), [0xffu8, 0xfe]).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(repo_root().join("tests/core/file_dir.lx"))
        .arg("--")
        .arg(&base)
        .output()
        .expect("启动 lx");

    let _ = std::fs::remove_dir_all(&base);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "\
base_dir=true base_file=false
write_b=ok
write_a=ok
read=你好
bad=rejected
missing=rejected
a.txt:false:true
b.lx:false:true
sub:true:false
z_bad.bin:false:true
list_missing=rejected
";
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    assert_eq!(stdout, want);
}
