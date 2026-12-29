//! Linc 复刻回归：M1 模型示例、无头界面快照 PNG、文件打开/状态输出；
//! M2 交互控制器示例、按键脚本驱动的多标签编辑会话。
//!
//! 入口是仓库内的 `packages/linc/main.lx` 与 `packages/linc/examples/model_check/main.lx`，
//! 走用户日常路径 `lx run`。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Condvar, Mutex, OnceLock};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-linc-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// 限制同时运行的 `lx` 子进程数为 CPU 核数的 1/3（最小 1）。
///
/// 每个 `lx` 自己还会并行调用 `cc`/clang；Rust 测试默认按核数同时跑所有用例，
/// 不在这里加闸的话会变成「核数个 lx × 每个 lx 多个 clang」，轻易把进程表和
/// 负载打爆（本机曾出现过 1000+ clang、load average 577）。
struct ProcessJobs {
    limit: usize,
    active: Mutex<usize>,
    cv: Condvar,
}

impl ProcessJobs {
    fn new(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            active: Mutex::new(0),
            cv: Condvar::new(),
        }
    }

    fn acquire(&self) -> ProcessPermit<'_> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        while *active >= self.limit {
            active = self.cv.wait(active).unwrap_or_else(|e| e.into_inner());
        }
        *active += 1;
        ProcessPermit { jobs: self }
    }
}

struct ProcessPermit<'a> {
    jobs: &'a ProcessJobs,
}

impl Drop for ProcessPermit<'_> {
    fn drop(&mut self) {
        let mut active = self.jobs.active.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        self.jobs.cv.notify_one();
    }
}

fn process_jobs() -> &'static ProcessJobs {
    static JOBS: OnceLock<ProcessJobs> = OnceLock::new();
    JOBS.get_or_init(|| {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        ProcessJobs::new((cores / 3).max(1))
    })
}

fn run_lx_command(cmd: &mut Command) -> Output {
    let _permit = process_jobs().acquire();
    cmd.output().expect("启动 lx 失败")
}

fn run_lx(args: &[&str]) -> (bool, String, String) {
    run_lx_env(args, &[])
}

fn run_lx_env(args: &[&str], envs: &[(&str, &str)]) -> (bool, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.current_dir(repo_root()).args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = run_lx_command(&mut cmd);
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
fn linc_model_check_example_matches_expectation() {
    let (ok, stdout, stderr) = run_lx(&["run", "packages/linc/examples/model_check/main.lx"]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "model_check=ok\n", "stderr:\n{stderr}");
}

#[test]
fn linc_interaction_check_example_matches_expectation() {
    let (ok, stdout, stderr) = run_lx(&["run", "packages/linc/examples/interaction_check/main.lx"]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "interaction_check=ok\n", "stderr:\n{stderr}");
}

#[test]
fn linc_headless_snapshot_outputs_png() {
    let dir = temp_dir("snapshot");
    let png = dir.join("linc.png");
    let png_arg = png.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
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
         linc=0.1.0\n\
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
        stderr.contains("linc: 开始渲染 320x200 快照"),
        "缺少渲染开始提示\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains("linc: 渲染完成，开始编码 PNG"),
        "缺少编码开始提示\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains("linc: PNG 编码 100% — PNG 编码完成"),
        "缺少编码完成进度\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("linc: PNG 编码完成，写入 {}", png.display())),
        "缺少写入提示\nstderr:\n{stderr}"
    );
    assert_eq!(png_dims(&png), (320, 200));
    let len = fs::metadata(&png).unwrap().len();
    assert!(len > 500, "PNG 太小：{len}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn linc_summary_without_out_skips_png_encoding() {
    let (ok, stdout, stderr) = run_lx(&["run", "packages/linc/main.lx", "--", "--headless"]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("linc=0.1.0\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("png_bytes=0\n"), "stdout:\n{stdout}");
    assert!(!stdout.contains("snapshot="), "stdout:\n{stdout}");
    assert!(
        !stderr.contains("linc: PNG 编码"),
        "无 --out 不应输出编码进度\nstderr:\n{stderr}"
    );
}

fn run_lx_with_env(args: &[&str], envs: &[(&str, Option<&str>)]) -> (bool, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.current_dir(repo_root()).args(args);
    for (k, v) in envs {
        match v {
            Some(v) => {
                cmd.env(k, v);
            }
            None => {
                cmd.env_remove(k);
            }
        }
    }
    let out = run_lx_command(&mut cmd);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn linc_logs_default_on_and_respects_env_switches() {
    let args = ["run", "packages/linc/main.lx", "--", "--headless"];
    let clean = [
        ("LXUI_LOG", None),
        ("LX_RELEASE", None),
        ("LX_PROFILE", None),
    ];

    let (ok, _, stderr) = run_lx_with_env(&args, &clean);
    assert!(ok, "stderr:\n{stderr}");
    assert!(
        stderr.contains("[lxui] linc 启动"),
        "默认应输出日志\nstderr:\n{stderr}"
    );
    assert!(stderr.contains("[lxui] 进入无头模式"), "stderr:\n{stderr}");

    let (ok, _, stderr) = run_lx_with_env(
        &args,
        &[
            ("LX_RELEASE", None),
            ("LX_PROFILE", None),
            ("LXUI_LOG", Some("0")),
        ],
    );
    assert!(ok, "stderr:\n{stderr}");
    assert!(
        !stderr.contains("[lxui]"),
        "LXUI_LOG=0 应关闭日志\nstderr:\n{stderr}"
    );

    let (ok, _, stderr) = run_lx_with_env(
        &args,
        &[
            ("LXUI_LOG", None),
            ("LX_PROFILE", None),
            ("LX_RELEASE", Some("1")),
        ],
    );
    assert!(ok, "stderr:\n{stderr}");
    assert!(
        !stderr.contains("[lxui]"),
        "release 默认应关闭日志\nstderr:\n{stderr}"
    );

    let (ok, _, stderr) = run_lx_with_env(
        &args,
        &[
            ("LX_PROFILE", None),
            ("LX_RELEASE", Some("1")),
            ("LXUI_LOG", Some("1")),
        ],
    );
    assert!(ok, "stderr:\n{stderr}");
    assert!(
        stderr.contains("[lxui] linc 启动"),
        "release 下显式开启应输出日志\nstderr:\n{stderr}"
    );
}

#[test]
fn linc_opens_utf8_file_and_reports_status() {
    let dir = temp_dir("open");
    let src = dir.join("sample.lx");
    fs::write(&src, "fn main() {\n    // 流星\n}\n").unwrap();
    let png = dir.join("open.png");
    let src_arg = src.to_string_lossy().into_owned();
    let png_arg = png.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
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
fn linc_keys_script_edits_and_switches_tabs() {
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
        "packages/linc/main.lx",
        "--",
        "--headless",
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
fn linc_new_file_key_creates_untitled_scratch_tab() {
    let dir = temp_dir("newfile");
    let a = dir.join("a.lx");
    fs::write(&a, "fn a() {}\n").unwrap();
    let a_arg = a.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &a_arg,
        "--keys",
        "NewFile,Char:hi",
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("tabs=2\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("file=untitled\n"), "stdout:\n{stdout}");
    assert!(
        stdout.contains("language=Plain Text\n"),
        "stdout:\n{stdout}"
    );
    assert!(stdout.contains("dirty=true\n"), "stdout:\n{stdout}");
    assert!(
        stdout.contains("status=New file: untitled\n"),
        "stdout:\n{stdout}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn linc_reports_missing_file() {
    let missing =
        std::env::temp_dir().join(format!("lx-linc-does-not-exist-{}.lx", std::process::id()));
    let arg = missing.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&["run", "packages/linc/main.lx", "--", "--headless", &arg]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        stdout.contains("linc: 无法打开 "),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

#[test]
fn linc_tree_lists_directory_and_tracks_root() {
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
        "packages/linc/main.lx",
        "--",
        "--headless",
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
    let (ok2, stdout2, stderr2) =
        run_lx(&["run", "packages/linc/main.lx", "--", "--headless", &dir_arg]);
    assert!(ok2, "stdout:\n{stdout2}\nstderr:\n{stderr2}");
    assert!(stdout2.contains("file=main.lx\n"), "stdout:\n{stdout2}");
    assert!(stdout2.contains("tree=3\n"), "stdout:\n{stdout2}");
    assert!(
        stdout2.contains("status=Opened packages/linc/main.lx\n"),
        "stdout:\n{stdout2}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn linc_home_config_and_cli_overrides() {
    let dir = temp_dir("config");
    let home = dir.join("home");
    let linc_dir = home.join(".linc");
    fs::create_dir_all(&linc_dir).unwrap();
    fs::write(
        linc_dir.join("config.json"),
        "{\"theme\":\"light\",\"show_sidebar\":false}",
    )
    .unwrap();
    let home_arg = home.to_string_lossy().into_owned();
    let data = dir.join("data");
    let data_arg = data.to_string_lossy().into_owned();
    let src = dir.join("cfg.lx");
    fs::write(&src, "fn main() {}\n").unwrap();
    let src_arg = src.to_string_lossy().into_owned();

    // 用户主目录 `$HOME/.linc/config.json`：亮色主题 + 隐藏侧栏。
    let (ok, stdout, stderr) = run_lx_env(
        &["run", "packages/linc/main.lx", "--", "--headless", &src_arg],
        &[("HOME", &home_arg), ("LINC_DATA_DIR", &data_arg)],
    );
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("theme=light\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("sidebar=off\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("status=Opened "), "stdout:\n{stdout}");

    // CLI `--theme` 覆盖用户配置中的主题，侧栏设置保留。
    let (ok2, stdout2, stderr2) = run_lx_env(
        &[
            "run",
            "packages/linc/main.lx",
            "--",
            "--headless",
            &src_arg,
            "--theme",
            "High Contrast",
        ],
        &[("HOME", &home_arg), ("LINC_DATA_DIR", &data_arg)],
    );
    assert!(ok2, "stdout:\n{stdout2}\nstderr:\n{stderr2}");
    assert!(stdout2.contains("theme=contrast\n"), "stdout:\n{stdout2}");
    assert!(stdout2.contains("sidebar=off\n"), "stdout:\n{stdout2}");

    // 显式 `--config` 优先于用户配置，`--theme` 再覆盖主题。
    let explicit = dir.join("explicit.json");
    fs::write(&explicit, "{\"theme\":\"contrast\",\"show_sidebar\":true}").unwrap();
    let explicit_arg = explicit.to_string_lossy().into_owned();
    let (ok3, stdout3, stderr3) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &src_arg,
        "--config",
        &explicit_arg,
        "--theme",
        "dark",
    ]);
    assert!(ok3, "stdout:\n{stdout3}\nstderr:\n{stderr3}");
    assert!(stdout3.contains("theme=dark\n"), "stdout:\n{stdout3}");
    assert!(stdout3.contains("sidebar=on\n"), "stdout:\n{stdout3}");

    // 非法配置：回退默认值，状态栏给出 Config error。
    let bad = dir.join("bad.json");
    fs::write(&bad, "{not-json").unwrap();
    let bad_arg = bad.to_string_lossy().into_owned();
    let (ok4, stdout4, stderr4) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &src_arg,
        "--config",
        &bad_arg,
    ]);
    assert!(ok4, "stdout:\n{stdout4}\nstderr:\n{stderr4}");
    assert!(stdout4.contains("theme=dark\n"), "stdout:\n{stdout4}");
    assert!(stdout4.contains("sidebar=on\n"), "stdout:\n{stdout4}");
    assert!(
        stdout4.contains("status=Config error: "),
        "stdout:\n{stdout4}"
    );

    // `--keys` 脚本可切换/循环主题。
    let (ok5, stdout5, stderr5) = run_lx_env(
        &[
            "run",
            "packages/linc/main.lx",
            "--",
            "--headless",
            &src_arg,
            "--keys",
            "ThemeLight,CycleTheme",
        ],
        &[("HOME", &home_arg), ("LINC_DATA_DIR", &data_arg)],
    );
    assert!(ok5, "stdout:\n{stdout5}\nstderr:\n{stderr5}");
    assert!(stdout5.contains("theme=contrast\n"), "stdout:\n{stdout5}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn linc_keymap_config_and_validation() {
    let dir = temp_dir("keymap");
    let src = dir.join("keys.lx");
    fs::write(&src, "fn main() {}\n").unwrap();
    let src_arg = src.to_string_lossy().into_owned();

    // 合法 keymap：改绑 save、解绑 close、给 theme_light 加键；其余字段照常生效。
    let good = dir.join("keymap.json");
    fs::write(
        &good,
        "{\"theme\":\"light\",\"keymap\":{\"save\":\"mod+alt+s\",\"close\":\"none\",\"theme_light\":\"mod+1\"}}",
    )
    .unwrap();
    let good_arg = good.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &src_arg,
        "--config",
        &good_arg,
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("theme=light\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("sidebar=on\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("status=Opened "), "stdout:\n{stdout}");

    // 重复键位：回退默认配置，状态栏给出 Config error。
    let dup = dir.join("dup.json");
    fs::write(&dup, "{\"keymap\":{\"save\":\"mod+p\"}}").unwrap();
    let dup_arg = dup.to_string_lossy().into_owned();
    let (ok2, stdout2, stderr2) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &src_arg,
        "--config",
        &dup_arg,
    ]);
    assert!(ok2, "stdout:\n{stdout2}\nstderr:\n{stderr2}");
    assert!(stdout2.contains("theme=dark\n"), "stdout:\n{stdout2}");
    assert!(
        stdout2.contains("status=Config error: duplicate shortcut: mod+p"),
        "stdout:\n{stdout2}"
    );

    // 未知 action / 非对象 keymap 同样报配置错误。
    let unknown = dir.join("unknown.json");
    fs::write(&unknown, "{\"keymap\":{\"bogus\":\"mod+x\"}}").unwrap();
    let unknown_arg = unknown.to_string_lossy().into_owned();
    let (ok3, stdout3, stderr3) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &src_arg,
        "--config",
        &unknown_arg,
    ]);
    assert!(ok3, "stdout:\n{stdout3}\nstderr:\n{stderr3}");
    assert!(
        stdout3.contains("status=Config error: unknown keymap action: bogus"),
        "stdout:\n{stdout3}"
    );

    let bad_shape = dir.join("shape.json");
    fs::write(&bad_shape, "{\"keymap\":[]}").unwrap();
    let bad_shape_arg = bad_shape.to_string_lossy().into_owned();
    let (ok4, stdout4, stderr4) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &src_arg,
        "--config",
        &bad_shape_arg,
    ]);
    assert!(ok4, "stdout:\n{stdout4}\nstderr:\n{stderr4}");
    assert!(
        stdout4.contains("status=Config error: keymap must be an object"),
        "stdout:\n{stdout4}"
    );

    // 键位方案：vscode 方案下 mod+y 已不再是 redo，可覆盖给 lsp_hover；
    // 同时验证设置页列出的 git_refresh/lx_run 也可作为 keymap action。
    let scheme = dir.join("scheme.json");
    fs::write(
        &scheme,
        "{\"keymap_scheme\":\"vscode\",\"keymap\":{\"lsp_hover\":\"mod+y\",\"git_refresh\":\"mod+alt+r\",\"lx_run\":\"mod+alt+n\"}}",
    )
    .unwrap();
    let scheme_arg = scheme.to_string_lossy().into_owned();
    let (ok5, stdout5, stderr5) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &src_arg,
        "--config",
        &scheme_arg,
    ]);
    assert!(ok5, "stdout:\n{stdout5}\nstderr:\n{stderr5}");
    assert!(stdout5.contains("status=Opened "), "stdout:\n{stdout5}");
    assert!(!stdout5.contains("Config error"), "stdout:\n{stdout5}");

    // 未知键位方案：报错并回退默认配置。
    let bad_scheme = dir.join("bad_scheme.json");
    fs::write(&bad_scheme, "{\"keymap_scheme\":\"bogus\"}").unwrap();
    let bad_scheme_arg = bad_scheme.to_string_lossy().into_owned();
    let (ok6, stdout6, stderr6) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &src_arg,
        "--config",
        &bad_scheme_arg,
    ]);
    assert!(ok6, "stdout:\n{stdout6}\nstderr:\n{stderr6}");
    assert!(
        stdout6.contains("status=Config error: unknown keymap scheme: bogus"),
        "stdout:\n{stdout6}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn linc_lsp_cli_connects_editor_and_shows_diagnostics() {
    let dir = temp_dir("lsp");
    let main = dir.join("main.lx");
    let target = dir.join("target.lx");
    fs::write(&main, "abc\ndef\n").unwrap();
    fs::write(&target, "line0\n  target\n").unwrap();
    let main_arg = main.to_string_lossy().into_owned();
    let target_arg = target.to_string_lossy().into_owned();
    let lsp_cmd = format!(
        "python3 packages/linc/examples/interaction_check/fake_lsp_server.py {}",
        target_arg
    );
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &main_arg,
        "--lsp",
        &lsp_cmd,
        "--keys",
        "LspCompletion,LspWait,LspAccept",
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("lsp=on\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("diagnostics=1\n"), "stdout:\n{stdout}");
    assert!(
        stdout.contains("status=Completion: println\n"),
        "stdout:\n{stdout}"
    );
    assert!(stdout.contains("lsp_error=\n"), "stdout:\n{stdout}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn linc_preview_toggle_cli_reports_kind() {
    let dir = temp_dir("preview");
    let md = dir.join("notes.md");
    fs::write(&md, "# Preview\n\n- item\n").unwrap();
    let md_arg = md.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &md_arg,
        "--keys",
        "PreviewToggle",
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("preview=on\n"), "stdout:\n{stdout}");
    assert!(
        stdout.contains("preview_kind=Markdown\n"),
        "stdout:\n{stdout}"
    );
    assert!(
        stdout.contains("status=Preview: Markdown\n"),
        "stdout:\n{stdout}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn linc_m7_vim_cli_edits_via_mode_keys() {
    let dir = temp_dir("m7-vim");
    let file = dir.join("vim.txt");
    fs::write(&file, "one\ntwo\nthree\n").unwrap();
    let arg = file.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &arg,
        "--vim",
        "--keys",
        "Vim:ggdG,Vim:iabc",
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("vim=on\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("vim_mode=INSERT\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("dirty=true\n"), "stdout:\n{stdout}");
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn linc_m7_terminal_cli_runs_pty_shell() {
    let dir = temp_dir("m7-term");
    let file = dir.join("t.txt");
    fs::write(&file, "abc\n").unwrap();
    let arg = file.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        &arg,
        "--terminal",
        "--shell",
        "/bin/sh",
        "--keys",
        "Term:echo hi,TermEnter,TermWait:1500",
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("terminal=on\n"), "stdout:\n{stdout}");
    assert!(
        stdout.contains("terminal_alive=true\n"),
        "stdout:\n{stdout}"
    );
    // 不同发行版的交互式 /bin/sh 可能先输出提示符（如 `$ `），这里只要求
    // 摘要行里能看到已输入的 `echo hi`，避免把 shell 提示符差异当成失败。
    assert!(
        stdout
            .lines()
            .any(|l| l.starts_with("terminal_summary=") && l.contains("echo hi")),
        "stdout:\n{stdout}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn linc_m7_terminal_tabs_switch_close_and_render() {
    let dir = temp_dir("m7-term-tabs");
    let png = dir.join("tabs.png");
    let png_arg = png.to_string_lossy().into_owned();
    let base_keys =
        "Term:echo one,TermEnter,TermWait:400,TerminalNew,Term:echo two,TermEnter,TermWait:400";

    // 新建第二个标签：两个 PTY 独立，活动标签切到新标签并渲染多标签 PNG。
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        "--terminal",
        "--shell",
        "/bin/sh",
        "--out",
        &png_arg,
        "--keys",
        base_keys,
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("terminal=on\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("terminal_tabs=2\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("terminal_active=1\n"), "stdout:\n{stdout}");
    assert!(
        stdout
            .lines()
            .any(|l| l.starts_with("terminal_summary=") && l.contains("echo two")),
        "stdout:\n{stdout}"
    );
    assert!(png.exists(), "未生成多标签终端快照");
    let (pw, ph) = png_dims(&png);
    assert!(pw > 0 && ph > 0);

    // 切回第一个标签：输出仍在各自的 PTY/模型里，互不串线。
    let switch_keys = format!("{base_keys},TerminalTab:0");
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        "--terminal",
        "--shell",
        "/bin/sh",
        "--keys",
        &switch_keys,
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("terminal_active=0\n"), "stdout:\n{stdout}");
    assert!(
        stdout
            .lines()
            .any(|l| l.starts_with("terminal_summary=") && l.contains("echo one")),
        "stdout:\n{stdout}"
    );

    // 关闭非活动标签 0：活动标签（原索引 1）前移到 0，输出与进程保持。
    let close_keys = format!("{base_keys},TerminalCloseTab:0");
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        "--terminal",
        "--shell",
        "/bin/sh",
        "--keys",
        &close_keys,
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("terminal_tabs=1\n"), "stdout:\n{stdout}");
    assert!(stdout.contains("terminal_active=0\n"), "stdout:\n{stdout}");
    assert!(
        stdout
            .lines()
            .any(|l| l.starts_with("terminal_summary=") && l.contains("echo two")),
        "stdout:\n{stdout}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn linc_m7_terminal_default_shell_uses_shell_env_and_login() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("m7-term-shellenv");
    let fake = dir.join("fake_shell.sh");
    fs::write(&fake, "#!/bin/sh\necho \"shell-env-ok:$1\"\n").unwrap();
    let mut perms = fs::metadata(&fake).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&fake, perms).unwrap();
    let fake_arg = fake.to_string_lossy().into_owned();

    // 未显式指定 --shell：按 $SHELL 选择用户 shell 并带 -l 登录参数（加载 .zshrc 的 starship）。
    let (ok, stdout, stderr) = run_lx_env(
        &[
            "run",
            "packages/linc/main.lx",
            "--",
            "--headless",
            "--terminal",
            "--keys",
            "TermWait:600",
        ],
        &[("SHELL", &fake_arg)],
    );
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        stdout
            .lines()
            .any(|l| l.starts_with("terminal_summary=") && l.contains("shell-env-ok:-l")),
        "stdout:\n{stdout}"
    );
    assert!(
        stdout.contains("terminal_title=fake_shell.sh\n"),
        "stdout:\n{stdout}"
    );

    // 显式 --shell 优先于 $SHELL，不启动 fake shell。
    let (ok, stdout, stderr) = run_lx_env(
        &[
            "run",
            "packages/linc/main.lx",
            "--",
            "--headless",
            "--terminal",
            "--shell",
            "/bin/sh",
            "--keys",
            "TermWait:300",
        ],
        &[("SHELL", &fake_arg)],
    );
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        !stdout
            .lines()
            .any(|l| l.starts_with("terminal_summary=") && l.contains("shell-env-ok")),
        "stdout:\n{stdout}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn linc_m7_plugin_cli_discovers_and_runs_command() {
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        "--root",
        "packages/linc/examples/plugin_check",
        "--keys",
        "PluginTick,PluginTick,PluginTick,Plugin:demo.hello",
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    let plugins_line = stdout
        .lines()
        .find(|l| l.starts_with("plugins="))
        .unwrap_or_else(|| panic!("stdout:\n{stdout}"));
    let plugin_count: usize = plugins_line["plugins=".len()..].trim().parse().unwrap();
    assert!(plugin_count >= 1, "stdout:\n{stdout}");
    assert!(
        stdout.contains("plugin_summary=") && stdout.contains("demo:running("),
        "stdout:\n{stdout}"
    );
    assert!(
        !stdout.contains("package-scripts:spawn-failed"),
        "stdout:\n{stdout}"
    );
    assert!(
        stdout.contains("status=[info] hello from plugin"),
        "stdout:\n{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn linc_package_scripts_plugin_protocol() {
    let (ok, stdout, stderr) = run_lx(&["build", "packages/linc/plugins/package-scripts"]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    let mut cmd = Command::new("python3");
    cmd.current_dir(repo_root())
        .arg("packages/linc/examples/package_scripts_check/check.py");
    let out = run_lx_command(&mut cmd);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("package_scripts_check=ok"),
        "stdout:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[cfg(unix)]
#[test]
fn linc_m7_remote_cli_connects_disconnects_and_reconnects() {
    let fake_ssh = "packages/linc/examples/remote_check/fake_ssh";
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/main.lx",
        "--",
        "--headless",
        "--remote",
        "u@host:/remote",
        "--ssh-prog",
        fake_ssh,
        "--keys",
        "RemoteDisconnect,RemoteReconnect",
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        stdout.contains("status=Reconnected u@host\n"),
        "stdout:\n{stdout}"
    );
    assert!(
        stdout.contains("remote=connected:u@host:/remote\n"),
        "stdout:\n{stdout}"
    );
}

#[test]
fn linc_m7_terminal_mouse_and_size_replies() {
    let (ok, stdout, stderr) = run_lx(&["run", "packages/linc/examples/m7_mouse_check"]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for line in [
        "sgr_press=true",
        "sgr_release=true",
        "sgr_ctrl=true",
        "drag_press=true",
        "drag_requires_button=true",
        "move_no_button=true",
        "wheel_up=true",
        "wheel_down=true",
        "mode_off=true",
        "x10_press=true",
        "x10_no_release=true",
        "x10_no_wheel=true",
        "utf8_coords=true",
        "urxvt_press=true",
        "size_reply=true",
        "replies_drained=true",
        "resize_reply=true",
    ] {
        assert!(stdout.contains(line), "missing {line}\nstdout:\n{stdout}");
    }
}

#[test]
fn linc_m7_plugin_sandbox_enforces_os_boundaries() {
    let dir = temp_dir("m7-sb").canonicalize().unwrap();
    let ws = dir.join("ws");
    let plugin_dir = dir.join("plugin");
    fs::create_dir_all(&ws).unwrap();
    fs::create_dir_all(&plugin_dir).unwrap();
    let outside = dir.join("outside.txt");
    let ws_s = ws.to_string_lossy().into_owned();
    let pdir_s = plugin_dir.to_string_lossy().into_owned();
    let out_s = outside.to_string_lossy().into_owned();
    let (ok, stdout, stderr) = run_lx(&[
        "run",
        "packages/linc/examples/m7_plugin_sandbox",
        "--",
        &ws_s,
        &pdir_s,
        &out_s,
    ]);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    for line in [
        "profile_deny_network=true",
        "profile_deny_write_global=true",
        "profile_read_ws=true",
        "profile_write_ws=true",
        "profile_no_read_ws=true",
        "profile_no_write_ws=true",
        "profile_plugin_read_kept=true",
        "argv_wrapped=true",
        "argv_plain=true",
    ] {
        assert!(stdout.contains(line), "missing {line}\nstdout:\n{stdout}");
    }
    if stdout.contains("sandbox_kind=1") {
        for line in [
            "exec_write_inside=true",
            "exec_deny_write_outside=true",
            "exec_deny_read_unprivileged=true",
        ] {
            assert!(stdout.contains(line), "missing {line}\nstdout:\n{stdout}");
        }
        assert!(!outside.exists(), "sandbox 外写文件不应成功");
    } else {
        assert!(stdout.contains("exec_skip=true"), "stdout:\n{stdout}");
    }
    let _ = fs::remove_dir_all(&dir);
}
