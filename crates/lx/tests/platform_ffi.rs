// lxpf macOS 实现回归：验证窗口/事件/呈现/字体/剪贴板/无障碍真实调用。
// 当前只有 macOS 实现（其他平台是 stub），测试仅在 macOS 上跑。
#![cfg(target_os = "macos")]

use std::process::Command;

#[test]
fn platform_ffi_macos_impl() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("lx-lxpf-macos-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxpf/examples/platform_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "demo 失败\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let lines: Vec<&str> = stdout.lines().collect();
    let field = |label: &str, key: &str| -> String {
        let prefix = format!("s={label} ");
        let key_eq = format!("{key}=");
        let line = lines
            .iter()
            .find(|l| l.starts_with(&prefix) && l.contains(&key_eq))
            .unwrap_or_else(|| panic!("缺行 s={label} ... {key}\n{stdout}"));
        let tok = line
            .split_whitespace()
            .find(|t| t.starts_with(&key_eq))
            .unwrap_or_else(|| panic!("缺字段 {key} @ {line}"));
        tok.split_once('=').unwrap().1.to_string()
    };

    // 窗口：320×480，创建位置 (120,140)，动态移动 (200,180)，居中后位置变化，destroy=0
    assert_eq!(field("window", "w"), "false");
    assert_eq!(field("window", "width"), "320");
    assert_eq!(field("window", "height"), "480");
    assert_eq!(field("window", "pos"), "120,140");
    assert_eq!(field("window", "set_pos"), "0");
    assert_eq!(field("window", "pos_after"), "200,180");
    assert_eq!(field("window", "center"), "0");
    assert_eq!(field("window", "centered"), "true");
    assert_eq!(field("window", "destroy"), "0");

    // 事件：NONE
    assert_eq!(field("input", "event"), "0");
    assert_eq!(field("input", "is_none"), "true");

    // 呈现：clear=0
    assert_eq!(field("present", "clear"), "0");

    // 字体：加载成功，width>0 height>0 glyphs=5
    assert_eq!(field("font", "font"), "false");
    let w: i32 = field("font", "width").parse().unwrap();
    let h: i32 = field("font", "height").parse().unwrap();
    assert!(w > 0, "font width 应 > 0: {w}");
    assert!(h > 0, "font height 应 > 0: {h}");
    assert_eq!(field("font", "glyphs"), "5");

    // 字形信息：H(72) 在 cluster 0、o(111) 在 cluster 4，推进 > 0；销毁返回 0
    let g0: Vec<i32> = field("font", "g0")
        .split(',')
        .map(|t| t.parse().unwrap())
        .collect();
    assert_eq!(g0.len(), 3, "g0 应为 codepoint,advance,cluster: {g0:?}");
    assert_eq!(g0[0], 72);
    assert!(g0[1] > 0, "g0 advance 应 > 0: {g0:?}");
    assert_eq!(g0[2], 0);
    let g4: Vec<i32> = field("font", "g4")
        .split(',')
        .map(|t| t.parse().unwrap())
        .collect();
    assert_eq!(g4.len(), 3, "g4 应为 codepoint,advance,cluster: {g4:?}");
    assert_eq!(g4[0], 111);
    assert!(g4[1] > 0, "g4 advance 应 > 0: {g4:?}");
    assert_eq!(g4[2], 4);

    // 光栅化："Hi" 32px 进 64×48 alpha 位图，应有墨且峰值覆盖 255；短缓冲返回 -1
    assert_eq!(field("font", "raster"), "0");
    let ink: i32 = field("font", "ink").parse().unwrap();
    assert!(ink > 0 && ink < 64 * 48, "ink 应在 (0, 3072) 内: {ink}");
    assert_eq!(field("font", "peak"), "255");
    assert_eq!(field("font", "raster_bad"), "-1");
    assert_eq!(field("font", "destroy"), "0");

    // 剪贴板：写入后读回一致
    assert_eq!(field("clipboard", "write"), "0");
    assert_eq!(field("clipboard", "read"), "\"lxpf-clip\"");
    assert_eq!(field("clipboard", "match"), "true");

    // 无障碍：register=0，有效焦点 0，越界 -1
    assert_eq!(field("a11y", "register"), "0");
    assert_eq!(field("a11y", "focus"), "0");
    assert_eq!(field("a11y", "invalid"), "-1");

    // 文件监视元数据：存在文件 mtime>0、size=3；不存在返回 -1
    assert_eq!(field("watch", "mtime"), "true");
    assert_eq!(field("watch", "size"), "3");
    assert_eq!(field("watch", "missing"), "-1");

    // 子进程双向管道：cat 回显 ping，字节数与内容正确，坏命令返回 null
    assert_eq!(field("process", "spawned"), "true");
    assert_eq!(field("process", "write"), "5");
    assert_eq!(field("process", "read"), "5");
    assert_eq!(field("process", "alive"), "1");
    let proc_line = lines
        .iter()
        .find(|l| l.starts_with("s=process read="))
        .unwrap();
    assert!(proc_line.contains("ok=true"), "{proc_line}");
    assert_eq!(field("process", "close"), "0");
    let bad_line = lines
        .iter()
        .find(|l| l.starts_with("s=process bad="))
        .unwrap();
    assert!(bad_line.contains("err=true"), "{bad_line}");

    // argv 直启：echo 原样输出 $HOME（证明未经过 shell 展开），bad argv 返回 null
    assert_eq!(field("argv", "spawned"), "true");
    assert_eq!(field("argv", "read"), "14");
    assert_eq!(field("argv", "ok"), "true");
    assert_eq!(field("argv", "close"), "0");
    let argv_bad = lines.iter().find(|l| l.starts_with("s=argv bad=")).unwrap();
    assert!(argv_bad.contains("err=true"), "{argv_bad}");

    // PTY：tty 生效、resize 后 stty 看到新尺寸、写入被 shell 读到、退出后回收
    assert_eq!(field("pty", "spawned"), "true");
    assert_eq!(field("pty", "resize"), "0");
    assert_eq!(field("pty", "write"), "10");
    assert_eq!(field("pty", "isatty"), "true");
    assert_eq!(field("pty", "size_ok"), "true");
    assert_eq!(field("pty", "echoed"), "true");
    assert_eq!(field("pty", "alive_after"), "0");
    assert_eq!(field("pty", "close"), "0");
    let pty_bad = lines.iter().find(|l| l.starts_with("s=pty bad=")).unwrap();
    assert!(pty_bad.contains("err=true"), "{pty_bad}");
    assert_eq!(field("pty", "cwd_spawned"), "true");
    assert_eq!(field("pty", "env_ok"), "true");
    assert_eq!(field("pty", "cwd_ok"), "true");
    assert_eq!(field("pty", "cwd_close"), "0");
    assert_eq!(field("pty", "term_spawned"), "true");
    assert_eq!(field("pty", "terminate"), "0");
    assert_eq!(field("pty", "term_alive"), "0");
    assert_eq!(field("pty", "term_close"), "0");

    let _ = std::fs::remove_dir_all(&dir);
}
