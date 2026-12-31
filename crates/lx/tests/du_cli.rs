//! `lx du` 的分类汇总、文件树与全局缓存摘要。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!(
            "lx-du-test-{}-{}-{tag}-{seq}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn str(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_len(path: &Path, len: usize, byte: u8) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, vec![byte; len]).unwrap();
}

fn run_lx(args: &[&str], envs: &[(&str, &str)], remove_envs: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.args(args);
    for key in remove_envs {
        cmd.env_remove(key);
    }
    for (key, value) in envs {
        cmd.env(key, value);
    }
    cmd.output().expect("启动 lx 失败")
}

fn stdout_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

fn stderr_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n")
}

fn build_sample_tree() -> TempDir {
    let root = TempDir::new("tree");
    let p = root.path();
    write_len(&p.join("src/main.lx"), 20, b'a');
    write_len(&p.join("lx.toml"), 5, b'b');
    write_len(&p.join(".lx-cache/cache.bin"), 100, b'c');
    write_len(&p.join("dist/app.bin"), 200, b'd');
    write_len(&p.join("target/debug/obj.rlib"), 300, b'e');
    write_len(&p.join("docs/a.md"), 50, b'f');
    root
}

#[test]
fn du_prints_categories_and_tree() {
    let root = build_sample_tree();
    let out = run_lx(&["du", root.str(), "--no-cache"], &[], &[]);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    assert!(stdout.contains("总计 675 B"), "{stdout}");
    assert!(stdout.contains("  源码  25 B"), "{stdout}");
    assert!(stdout.contains("  LX 缓存/产物  300 B"), "{stdout}");
    assert!(stdout.contains("  Rust 缓存/产物  300 B"), "{stdout}");
    assert!(stdout.contains("  其他  50 B"), "{stdout}");

    assert!(stdout.contains("文件树"), "{stdout}");
    assert!(
        stdout.contains("target/  300 B [Rust 缓存/产物]"),
        "{stdout}"
    );
    assert!(
        stdout.contains("obj.rlib  300 B [Rust 缓存/产物]"),
        "{stdout}"
    );
    assert!(stdout.contains("dist/  200 B [LX 缓存/产物]"), "{stdout}");
    assert!(
        stdout.contains("cache.bin  100 B [LX 缓存/产物]"),
        "{stdout}"
    );
    assert!(stdout.contains("main.lx  20 B [源码]"), "{stdout}");
    assert!(stdout.contains("lx.toml  5 B [源码]"), "{stdout}");
    assert!(stdout.contains("a.md  50 B [其他]"), "{stdout}");
}

#[test]
fn du_depth_and_no_tree_limit_output() {
    let root = build_sample_tree();

    let shallow = run_lx(&["du", root.str(), "--depth", "1", "--no-cache"], &[], &[]);
    let sh = stdout_of(&shallow);
    assert!(shallow.status.success(), "{sh}");
    assert!(sh.contains("文件树"), "{sh}");
    assert!(sh.contains("target/  300 B"), "{sh}");
    assert!(!sh.contains("obj.rlib"), "{sh}");

    let zero = run_lx(&["du", root.str(), "--depth=0", "--no-cache"], &[], &[]);
    let z = stdout_of(&zero);
    assert!(zero.status.success(), "{z}");
    assert!(z.contains("文件树"), "{z}");
    assert!(!z.contains("main.lx"), "{z}");

    let no_tree = run_lx(&["du", root.str(), "--no-tree", "--no-cache"], &[], &[]);
    let nt = stdout_of(&no_tree);
    assert!(no_tree.status.success(), "{nt}");
    assert!(nt.contains("源码  25 B"), "{nt}");
    assert!(!nt.contains("文件树"), "{nt}");
    assert!(!nt.contains("main.lx"), "{nt}");
}

#[test]
fn du_cache_summary_separates_lx_and_rust() {
    let base = TempDir::new("cache");
    let work = base.path().join("work");
    fs::create_dir_all(&work).unwrap();
    write_len(&work.join("main.lx"), 10, b'a');

    let lx_root = base.path().join("lxroot");
    let cargo_home = base.path().join("cargo");
    let ext_target = base.path().join("exttarget");
    write_len(&lx_root.join("check/v1/a"), 64, b'c');
    write_len(&lx_root.join("build/v1/b"), 128, b'b');
    write_len(&cargo_home.join("registry/x"), 256, b'r');
    write_len(&cargo_home.join("git/y"), 32, b'g');
    write_len(&ext_target.join("z"), 512, b't');

    let lx_root_s = lx_root.to_str().unwrap();
    let cargo_home_s = cargo_home.to_str().unwrap();
    let ext_target_s = ext_target.to_str().unwrap();
    let work_s = work.to_str().unwrap();
    let remove = [
        "LX_CHECK_CACHE_DIR",
        "LX_CODEGEN_CACHE_DIR",
        "LX_BUILD_CACHE_DIR",
        "LX_FRONTEND_CACHE_DIR",
        "LX_RT_CACHE_DIR",
        "LX_GIT_CACHE_DIR",
        "XDG_CACHE_HOME",
    ];
    let out = run_lx(
        &["du", work_s, "--no-tree"],
        &[
            ("LX_CACHE_ROOT", lx_root_s),
            ("CARGO_HOME", cargo_home_s),
            ("CARGO_TARGET_DIR", ext_target_s),
        ],
        &remove,
    );
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    assert!(stdout.contains("LX 缓存 ("), "{stdout}");
    assert!(stdout.contains(")  192 B"), "{stdout}");
    assert!(stdout.contains("  check/v1  64 B"), "{stdout}");
    assert!(stdout.contains("  build/v1  128 B"), "{stdout}");
    assert!(stdout.contains("  codegen/v1  0 B"), "{stdout}");

    assert!(stdout.contains("Rust 缓存 ("), "{stdout}");
    assert!(stdout.contains(")  800 B"), "{stdout}");
    assert!(stdout.contains("  registry  256 B"), "{stdout}");
    assert!(stdout.contains("  git  32 B"), "{stdout}");
    assert!(
        stdout.contains(&format!(
            "  target (CARGO_TARGET_DIR={})  512 B",
            ext_target_s.replace('\\', "/")
        )),
        "{stdout}"
    );
}

#[test]
fn du_rejects_bad_arguments() {
    let root = build_sample_tree();

    let bad_opt = run_lx(&["du", root.str(), "--bogus"], &[], &[]);
    assert_eq!(bad_opt.status.code(), Some(2));
    assert!(
        stderr_of(&bad_opt).contains("未知选项"),
        "{}",
        stderr_of(&bad_opt)
    );

    let bad_depth = run_lx(&["du", root.str(), "--depth", "x"], &[], &[]);
    assert_eq!(bad_depth.status.code(), Some(2));
    assert!(
        stderr_of(&bad_depth).contains("非负整数"),
        "{}",
        stderr_of(&bad_depth)
    );

    let file = root.path().join("src/main.lx");
    let not_dir = run_lx(&["du", file.to_str().unwrap()], &[], &[]);
    assert_eq!(not_dir.status.code(), Some(1));
    assert!(
        stderr_of(&not_dir).contains("不是目录"),
        "{}",
        stderr_of(&not_dir)
    );
}

#[cfg(unix)]
#[test]
fn du_does_not_follow_symlinks() {
    let root = TempDir::new("symlink");
    let outside = TempDir::new("outside");
    write_len(&outside.path().join("big.bin"), 1024 * 1024, b'x');
    let link = root.path().join("link");
    std::os::unix::fs::symlink(outside.path(), &link).unwrap();
    write_len(&root.path().join("main.lx"), 4, b'a');

    let out = run_lx(&["du", root.str(), "--no-cache"], &[], &[]);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(!stdout.contains("1.0 MiB"), "{stdout}");
    assert!(stdout.contains("-> "), "{stdout}");
}
