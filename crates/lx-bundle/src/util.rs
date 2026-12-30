//! 打包公共工具：路径/文件名、资源复制、外部工具定位与运行、图标格式处理。

use crate::{BundleError, ERR_ASSET, ERR_EXEC, ERR_TOOL};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// 产物文件名里的展示名：保留字母/数字/点/下划线/连字符，空白替换成 `_`。
pub fn artifact_filename(name: &str, version: &str, os: &str, arch: &str, ext: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = if safe.is_empty() {
        "app".to_string()
    } else {
        safe
    };
    format!("{safe}-{version}-{os}-{arch}.{ext}")
}

pub fn xml_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn copy_file(src: &Path, dst: &Path) -> Result<(), BundleError> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            BundleError::new(
                ERR_EXEC,
                format!("无法创建目录 `{}`：{e}", parent.display()),
            )
        })?;
    }
    fs::copy(src, dst).map_err(|e| {
        BundleError::new(
            ERR_EXEC,
            format!(
                "复制文件 `{}` → `{}` 失败：{e}",
                src.display(),
                dst.display()
            ),
        )
    })?;
    Ok(())
}

/// 复制一个包资源条目（文件或目录）到 `dest_root/<basename>`。
pub fn copy_resource(src: &Path, dest_root: &Path) -> Result<(), BundleError> {
    fs::create_dir_all(dest_root).map_err(|e| {
        BundleError::new(
            ERR_EXEC,
            format!("无法创建资源目录 `{}`：{e}", dest_root.display()),
        )
    })?;
    let name = src.file_name().ok_or_else(|| {
        BundleError::new(ERR_ASSET, format!("资源路径没有文件名：{}", src.display()))
    })?;
    let dst = dest_root.join(name);
    if src.is_dir() {
        copy_dir_all(src, &dst)
    } else {
        copy_file(src, &dst)
    }
}

pub fn copy_dir_all(src: &Path, dst: &Path) -> Result<(), BundleError> {
    fs::create_dir_all(dst).map_err(|e| {
        BundleError::new(ERR_EXEC, format!("无法创建目录 `{}`：{e}", dst.display()))
    })?;
    for entry in fs::read_dir(src)
        .map_err(|e| BundleError::new(ERR_EXEC, format!("无法读取目录 `{}`：{e}", src.display())))?
    {
        let entry = entry.map_err(|e| {
            BundleError::new(ERR_EXEC, format!("读取目录 `{}` 失败：{e}", src.display()))
        })?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_all(&path, &target)?;
        } else {
            copy_file(&path, &target)?;
        }
    }
    Ok(())
}

pub fn set_executable(path: &Path) -> Result<(), BundleError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path)
            .map_err(|e| {
                BundleError::new(ERR_EXEC, format!("读取 `{}` 权限失败：{e}", path.display()))
            })?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).map_err(|e| {
            BundleError::new(
                ERR_EXEC,
                format!("设置 `{}` 可执行权限失败：{e}", path.display()),
            )
        })?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// 定位外部工具：先看 `<env_key>`（可写路径或命令名），再看 PATH；找不到给出安装提示。
pub fn resolve_tool(env_key: &str, default: &str, hint: &str) -> Result<PathBuf, BundleError> {
    let requested = std::env::var(env_key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string());
    if let Some(p) = find_executable(&requested) {
        return Ok(p);
    }
    Err(BundleError::new(
        ERR_TOOL,
        format!("找不到打包工具 `{default}`（{env_key} 可指定路径）；{hint}"),
    ))
}

fn find_executable(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    if p.components().count() > 1 || p.is_absolute() {
        return is_executable(&p.to_path_buf()).then(|| p.to_path_buf());
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(name);
        if is_executable(&cand) {
            return Some(cand);
        }
        #[cfg(windows)]
        {
            for ext in ["exe", "cmd", "bat"] {
                let cand = dir.join(format!("{name}.{ext}"));
                if is_executable(&cand) {
                    return Some(cand);
                }
            }
        }
    }
    None
}

fn is_executable(path: &PathBuf) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// 同步运行外部工具并捕获输出；非零退出转成 LX0414（附带工具输出摘要）。
pub struct ToolSpec<'a> {
    pub program: &'a Path,
    pub args: Vec<std::ffi::OsString>,
    pub envs: Vec<(String, String)>,
}

impl<'a> ToolSpec<'a> {
    pub fn new(program: &'a Path) -> Self {
        ToolSpec {
            program,
            args: Vec::new(),
            envs: Vec::new(),
        }
    }
    pub fn arg(mut self, a: impl AsRef<OsStr>) -> Self {
        self.args.push(a.as_ref().to_os_string());
        self
    }
    pub fn args<I, S>(mut self, it: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        for a in it {
            self.args.push(a.as_ref().to_os_string());
        }
        self
    }
    pub fn env(mut self, k: &str, v: impl Into<String>) -> Self {
        self.envs.push((k.to_string(), v.into()));
        self
    }
    pub fn run(self, what: &str) -> Result<Output, BundleError> {
        let mut cmd = Command::new(self.program);
        cmd.args(&self.args);
        for (k, v) in &self.envs {
            cmd.env(k, v);
        }
        let out = cmd.output().map_err(|e| {
            BundleError::new(
                ERR_EXEC,
                format!("{what}：无法执行 `{}`：{e}", self.program.display()),
            )
        })?;
        if !out.status.success() {
            let mut detail = String::new();
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            if !stderr.trim().is_empty() {
                detail.push_str(stderr.trim());
            }
            if !stdout.trim().is_empty() {
                if !detail.is_empty() {
                    detail.push_str("; ");
                }
                detail.push_str(stdout.trim());
            }
            if detail.chars().count() > 600 {
                detail = detail.chars().take(600).collect::<String>() + "…";
            }
            let suffix = if detail.is_empty() {
                format!("退出码 {:?}", out.status.code())
            } else {
                format!("退出码 {:?}：{detail}", out.status.code())
            };
            return Err(BundleError::new(
                ERR_EXEC,
                format!("{what}：`{}` 执行失败（{suffix}）", self.program.display()),
            ));
        }
        Ok(out)
    }
}

/// 读取 PNG 宽高（IHDR）；仅用于 ICO 封装/桌面图标尺寸。
pub fn png_dimensions(bytes: &[u8]) -> Result<(u32, u32), BundleError> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err(BundleError::new(
            ERR_ASSET,
            "不是有效的 PNG 文件（签名不对）",
        ));
    }
    if &bytes[12..16] != b"IHDR" {
        return Err(BundleError::new(ERR_ASSET, "PNG 文件缺少 IHDR 块"));
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if w == 0 || h == 0 {
        return Err(BundleError::new(ERR_ASSET, "PNG 尺寸为 0"));
    }
    Ok((w, h))
}

/// 把一张 PNG 封装成单图 ICO（PNG 压缩数据直接作为 ICO 图像负载，Vista+ 支持）。
pub fn png_bytes_to_ico(png: &[u8]) -> Result<Vec<u8>, BundleError> {
    let (w, h) = png_dimensions(png)?;
    if w > 256 || h > 256 {
        return Err(BundleError::new(
            ERR_ASSET,
            format!(
                "PNG 转 ICO 要求边长不超过 256（当前 {w}x{h}）；请提供 256x256 的 png 或现成 .ico"
            ),
        ));
    }
    let wb = if w == 256 { 0u8 } else { w as u8 };
    let hb = if h == 256 { 0u8 } else { h as u8 };
    let mut out = Vec::with_capacity(22 + png.len());
    // ICONDIR
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    // ICONDIRENTRY
    out.push(wb);
    out.push(hb);
    out.push(0); // color count
    out.push(0); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bit count
    out.extend_from_slice(&(png.len() as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());
    out.extend_from_slice(png);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "lx-bundle-test-{}-{}-{tag}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn filename_sanitizes_spaces() {
        assert_eq!(
            artifact_filename("My App", "1.2.3", "macos", "arm64", "dmg"),
            "My_App-1.2.3-macos-arm64.dmg"
        );
        assert_eq!(xml_escape("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&apos;");
    }

    #[test]
    fn png_to_ico_layout() {
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&256u32.to_be_bytes());
        png.extend_from_slice(&128u32.to_be_bytes());
        png.extend_from_slice(&[0u8; 5]);
        let ico = png_bytes_to_ico(&png).unwrap();
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 1, 0]);
        assert_eq!(ico[6], 0); // 256 -> 0
        assert_eq!(ico[7], 128);
        assert_eq!(
            u32::from_le_bytes(ico[14..18].try_into().unwrap()),
            png.len() as u32
        );
        assert_eq!(u32::from_le_bytes(ico[18..22].try_into().unwrap()), 22);
        assert_eq!(&ico[22..], &png[..]);
    }

    #[test]
    fn copy_resource_copies_tree() {
        let root = temp_dir("copy");
        let src = root.join("assets");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), b"a").unwrap();
        fs::write(src.join("sub/b.txt"), b"b").unwrap();
        let dst = root.join("out");
        copy_resource(&src, &dst).unwrap();
        assert_eq!(fs::read(dst.join("assets/a.txt")).unwrap(), b"a");
        assert_eq!(fs::read(dst.join("assets/sub/b.txt")).unwrap(), b"b");
    }

    #[test]
    fn tool_spec_runs_failed_command_with_detail() {
        let root = temp_dir("tool");
        let prog = root.join("fail.sh");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::write(&prog, "#!/bin/sh\necho boom >&2\nexit 3\n").unwrap();
            let mut p = fs::metadata(&prog).unwrap().permissions();
            p.set_mode(0o755);
            fs::set_permissions(&prog, p).unwrap();
        }
        #[cfg(not(unix))]
        {
            return;
        }
        let err = ToolSpec::new(&prog).run("测试失败工具").unwrap_err();
        assert_eq!(err.code, ERR_EXEC);
        assert!(err.msg.contains("boom"), "{}", err.msg);
    }
}
