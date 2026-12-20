// lxpf 平台 FFI 骨架回归：验证 extern 声明 + C shim 链接通路。
// 骨架阶段：所有函数返回 null/0/-1（未实现），测试只验证 FFI 通路可编译可链接可调用。

use std::process::Command;

#[test]
fn platform_ffi_skeleton_link_and_call() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("lx-lxpf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let demo = root.join("packages/lxpf/examples/platform_demo/main.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&demo)
        .current_dir(&dir)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "platform FFI demo 失败\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let lines: Vec<&str> = stdout.lines().collect();
    let field = |label: &str, key: &str| -> String {
        let prefix = format!("s={label} ");
        let key_eq = format!("{key}=");
        let line = lines
            .iter()
            .find(|l| l.starts_with(&prefix) && l.contains(&key_eq));
        let line = match line {
            Some(v) => *v,
            None => panic!("缺行 s={label} ... {key}\n{stdout}"),
        };
        let tok = line.split_whitespace().find(|t| t.starts_with(&key_eq));
        match tok {
            Some(v) => v.split_once('=').unwrap().1.to_string(),
            None => panic!("缺字段 {key} @ {line}"),
        }
    };

    // 窗口：create 返回非 null（Ptr<()>），width/height 返回 0，destroy 返回 -1
    assert_eq!(field("window", "w"), "true");
    assert_eq!(field("window", "width"), "0");
    assert_eq!(field("window", "height"), "0");
    assert_eq!(field("window", "destroy"), "-1");

    // 事件：poll 返回 EVENT_NONE(0)
    assert_eq!(field("input", "event"), "0");
    assert_eq!(field("input", "is_none"), "true");
    assert_eq!(field("input", "key"), "0");

    // 呈现：clear/present 返回 -1
    assert_eq!(field("present", "clear"), "-1");
    assert_eq!(field("present", "present"), "-1");

    // 字体：load 返回非 null，width/height 返回 0，glyphs 返回 0，destroy 返回 -1
    assert_eq!(field("font", "font"), "true");
    assert_eq!(field("font", "width"), "0");
    assert_eq!(field("font", "glyphs"), "0");
    assert_eq!(field("font", "destroy"), "-1");

    // 剪贴板：read 返回空串（输出含引号），write 返回 -1
    assert_eq!(field("clipboard", "read"), "\"\"");
    assert_eq!(field("clipboard", "write"), "-1");

    // 文件对话框：返回空串（输出含引号）
    assert_eq!(field("dialog", "open"), "\"\"");
    assert_eq!(field("dialog", "save"), "\"\"");

    // 无障碍：register/focus 返回 -1
    assert_eq!(field("a11y", "register"), "-1");
    assert_eq!(field("a11y", "focus"), "-1");

    let _ = std::fs::remove_dir_all(&dir);
}
