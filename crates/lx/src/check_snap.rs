//! `lx check` 编译期反例的诊断快照（golden file）。
//!
//! 源文件旁边放了带专属标记的 `<file>.snap` 时，`lx check` 会自动进入「反例判定」：
//! 期望产生诊断（error 或 warning），且规范化后的诊断与快照逐字节一致。这样错误码、
//! 文案、行号、代码高亮任何一处漂移都会让检查变红；反例本身被「修好」也算失败。
//!
//! 快照里声明的退出码是判定依据之一：error 反例期望 1，纯 warning 反例期望 0
//! （warning 不阻断构建）。旧快照没有退出码声明时按「必须报错」处理。
//!
//! 标记让 `lx test --update` 的输出快照（首行 `# lx test 快照文件`）不被误认。

/// 快照首行的专属标记：只有带这行才进入反例判定。
pub(crate) const SNAP_MARKER: &str = "# @lx-check-diagnostic-snapshot v1";

/// 快照文件路径：源文件旁的 `<path>.snap`。
pub(crate) fn snap_path(path: &str) -> String {
    format!("{path}.snap")
}

/// 旁边是否已有 `.snap` 文件（不要求带标记）。`--update` 用它支持首次生成：
/// 先 `touch xxx.lx.snap`，再 `lx check --update xxx.lx` 写入带标记的完整快照。
pub(crate) fn snapshot_file_exists(path: &str) -> bool {
    std::path::Path::new(&snap_path(path)).exists()
}

/// 已解析的反例快照。
pub(crate) struct DiagnosticSnapshot {
    /// 期望诊断（已规范化、去尾部空白）。
    pub(crate) expected_diag: String,
    /// 快照里声明的退出码（error=1 / 纯 warning=0），参与判定；None 表示旧快照。
    pub(crate) declared_exit: Option<u8>,
}

/// 读快照：只有首行带 [`SNAP_MARKER`] 才认，避免与 `lx test` 的输出快照混淆。
pub(crate) fn load_snapshot(path: &str) -> Option<DiagnosticSnapshot> {
    let content = std::fs::read_to_string(snap_path(path)).ok()?;
    let mut lines = content.lines();
    if lines.next()?.trim() != SNAP_MARKER {
        return None;
    }
    let mut declared_exit = None;
    let mut diag = String::new();
    let mut in_diag = false;
    for line in lines {
        if in_diag {
            diag.push_str(line);
            diag.push('\n');
        } else if let Some(rest) = line.strip_prefix("# 退出码：") {
            declared_exit = rest.trim().parse().ok();
        } else if line.starts_with("<<<") && line.trim_end().ends_with(">>>") {
            in_diag = true;
        }
    }
    Some(DiagnosticSnapshot {
        expected_diag: diag.trim_end().to_string(),
        declared_exit,
    })
}

/// 剥离 ANSI 转义序列（交互终端下诊断会上色，管道下不上色；快照按无颜色存）。
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next(); // '['
                while let Some(&d) = chars.peek() {
                    chars.next();
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// 规范化诊断：剥 ANSI、统一 CRLF、把源文件路径换成 `<FILE>`、去尾部空白。
/// 相对路径与绝对路径两种写法都替换，消除调用方式差异。
pub(crate) fn normalize_diag(diag: &str, path: &str) -> String {
    let clean = strip_ansi(&diag.replace("\r\n", "\n"));
    let mut out = clean;
    if let Ok(abs) = std::fs::canonicalize(path) {
        let abs_s = abs.to_string_lossy();
        out = out.replace(&*abs_s, "<FILE>");
    }
    out = out.replace(path, "<FILE>");
    out.trim_end().to_string()
}

/// 渲染快照文本（`lx check --update` 写回）。
pub(crate) fn render_snapshot(path: &str, exit_code: u8, diag: &str) -> String {
    let name = std::path::Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    format!(
        "{SNAP_MARKER}\n\
# 由 `lx check --update {path}` 刷新，别手工改。\n\
# 源文件路径已规范化为 <FILE>；退出码见下，stdout 汇总与耗时不纳入。\n\
\n\
# 退出码：{exit_code}\n\
<<< {name} >>>\n\
{diag}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_strips_ansi_and_path() {
        let colored =
            "error[LX0211]: x\n --> examples/check_snapshots/x.lx:1:1\n\x1b[31mRED\x1b[0m\n";
        let got = normalize_diag(colored, "examples/check_snapshots/x.lx");
        assert_eq!(got, "error[LX0211]: x\n --> <FILE>:1:1\nRED");
    }

    #[test]
    fn render_then_load_roundtrip() {
        let path = "examples/check_snapshots/x.lx";
        let diag = "error[LX0211]: bad\n --> <FILE>:1:1\n\n1 个错误";
        let snap = render_snapshot(path, 1, diag);
        assert!(snap.starts_with(SNAP_MARKER));
        // 直接解析渲染结果的内存版本（不经磁盘）。
        let mut lines = snap.lines();
        assert_eq!(lines.next(), Some(SNAP_MARKER));
        let expected = snap
            .split_once("<<< x.lx >>>\n")
            .map(|(_, d)| d.trim_end())
            .unwrap();
        assert_eq!(expected, diag);
    }

    #[test]
    fn test_snapshot_header_not_confused() {
        // `lx test` 的输出快照首行不是专属标记，load 会先读盘再拒绝；
        // 这里只验证标记常量本身不与该头相等，防止误判。
        assert_ne!(
            SNAP_MARKER,
            "# lx test 快照文件：由 `lx test --update` 生成，别手工改。"
        );
    }
}
