//! Windows 打包：生成 NSIS 脚本并调用 `makensis` 产出安装器 `.exe`。
//!
//! 默认按当前用户安装到 `%LOCALAPPDATA%\Programs\<Name>`，注册卸载项，
//! 创建开始菜单快捷方式；`[bundle.windows] desktop_shortcut = true` 时加桌面快捷方式。
//! 安装器图标由 `.ico` 或 `.png`（纯 Rust 封装为单图 ICO）提供。

use crate::util::{ToolSpec, copy_file, copy_resource, png_bytes_to_ico, resolve_tool};
use crate::{BundleError, BundleRequest, ERR_ASSET, ERR_EXEC};
use std::fs;
use std::path::Path;

const HINT_MAKENSIS: &str = "安装 NSIS（macOS: brew install makensis；Debian/Ubuntu: apt install nsis；Windows: 安装 NSIS 并加入 PATH），或用 LX_MAKENSIS 指定 makensis 可执行文件";

pub fn preflight(req: &BundleRequest) -> Result<(), BundleError> {
    if let Some(icon) = req.windows_icon() {
        let ext = ext_of(icon);
        match ext.as_str() {
            "ico" => {}
            "png" => {
                let bytes = fs::read(icon).map_err(|e| {
                    BundleError::new(ERR_ASSET, format!("读取 Windows 图标 `{icon}` 失败：{e}"))
                })?;
                png_bytes_to_ico(&bytes)?;
            }
            other => {
                return Err(BundleError::new(
                    ERR_ASSET,
                    format!("Windows 图标只支持 .ico 或 .png，收到 `.{}`：{icon}", other),
                ));
            }
        }
    }
    resolve_tool("LX_MAKENSIS", "makensis", HINT_MAKENSIS)?;
    Ok(())
}

fn ext_of(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn nsis_escape(s: &str) -> String {
    s.replace('$', "$$").replace('"', "$\\\"")
}

fn nsis_path(p: &Path) -> String {
    let raw = p.to_string_lossy().to_string();
    if cfg!(windows) {
        raw.replace('/', "\\")
    } else {
        raw
    }
}

/// 生成 NSIS 安装器脚本文本（独立成函数便于单测）。
pub fn render_nsis_script(
    req: &BundleRequest,
    app_exe: &Path,
    resources_dir: &Path,
    icon: Option<&Path>,
    artifact: &Path,
) -> String {
    let name = nsis_escape(req.display_name());
    let id = nsis_escape(&req.identifier());
    let version = nsis_escape(&req.version);
    let bin_exe = format!("{}.exe", req.bin_name);
    let publisher = req.config.publisher.trim();
    let mut s = String::new();
    s.push_str("Unicode true\n");
    s.push_str("!include \"MUI2.nsh\"\n");
    s.push_str(&format!("Name \"{name}\"\n"));
    s.push_str(&format!(
        "OutFile \"{}\"\n",
        nsis_escape(&nsis_path(artifact))
    ));
    s.push_str(&format!("InstallDir \"$LOCALAPPDATA\\Programs\\{name}\"\n"));
    s.push_str("RequestExecutionLevel user\n");
    if let Some(ic) = icon {
        s.push_str(&format!("Icon \"{}\"\n", nsis_escape(&nsis_path(ic))));
    }
    s.push_str(&format!("!define APP_NAME \"{name}\"\n"));
    s.push_str(&format!("!define APP_EXE \"{}\"\n", nsis_escape(&bin_exe)));
    s.push_str(&format!("!define APP_ID \"{id}\"\n"));
    s.push_str("\nSection \"Install\"\n");
    s.push_str("  SetOutPath \"$INSTDIR\"\n");
    s.push_str(&format!(
        "  File \"{}\"\n",
        nsis_escape(&nsis_path(app_exe))
    ));
    s.push_str("  SetOutPath \"$INSTDIR\\resources\"\n");
    let res_glob = resources_dir.join("*.*");
    s.push_str(&format!(
        "  File /r \"{}\"\n",
        nsis_escape(&nsis_path(&res_glob))
    ));
    s.push_str("  WriteUninstaller \"$INSTDIR\\Uninstall.exe\"\n");
    s.push_str("  CreateDirectory \"$SMPROGRAMS\\${APP_NAME}\"\n");
    s.push_str(
        "  CreateShortcut \"$SMPROGRAMS\\${APP_NAME}\\${APP_NAME}.lnk\" \"$INSTDIR\\${APP_EXE}\"\n",
    );
    if req.config.windows.desktop_shortcut {
        s.push_str("  CreateShortcut \"$DESKTOP\\${APP_NAME}.lnk\" \"$INSTDIR\\${APP_EXE}\"\n");
    }
    let reg = "HKCU \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${APP_ID}\"";
    s.push_str(&format!(
        "  WriteRegStr {reg} \"DisplayName\" \"${{APP_NAME}}\"\n"
    ));
    s.push_str(&format!(
        "  WriteRegStr {reg} \"DisplayVersion\" \"{version}\"\n"
    ));
    if !publisher.is_empty() {
        s.push_str(&format!(
            "  WriteRegStr {reg} \"Publisher\" \"{}\"\n",
            nsis_escape(publisher)
        ));
    }
    s.push_str(&format!(
        "  WriteRegStr {reg} \"InstallLocation\" \"$INSTDIR\"\n"
    ));
    s.push_str(&format!(
        "  WriteRegStr {reg} \"UninstallString\" \"$\\\"$INSTDIR\\Uninstall.exe$\\\"\"\n"
    ));
    s.push_str(&format!("  WriteRegDWORD {reg} \"NoModify\" 1\n"));
    s.push_str(&format!("  WriteRegDWORD {reg} \"NoRepair\" 1\n"));
    s.push_str("SectionEnd\n\n");
    s.push_str("Section \"Uninstall\"\n");
    s.push_str("  Delete \"$INSTDIR\\${APP_EXE}\"\n");
    s.push_str("  RMDir /r \"$INSTDIR\\resources\"\n");
    s.push_str("  Delete \"$INSTDIR\\Uninstall.exe\"\n");
    s.push_str("  RMDir \"$INSTDIR\"\n");
    s.push_str("  Delete \"$SMPROGRAMS\\${APP_NAME}\\${APP_NAME}.lnk\"\n");
    s.push_str("  RMDir \"$SMPROGRAMS\\${APP_NAME}\"\n");
    if req.config.windows.desktop_shortcut {
        s.push_str("  Delete \"$DESKTOP\\${APP_NAME}.lnk\"\n");
    }
    s.push_str(&format!(
        "  DeleteRegKey HKCU \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${{APP_ID}}\"\n"
    ));
    s.push_str("SectionEnd\n");
    s
}

pub fn build(req: &BundleRequest, staging: &Path, artifact: &Path) -> Result<(), BundleError> {
    let app_dir = staging.join("app");
    let resources_dir = app_dir.join("resources");
    fs::create_dir_all(&resources_dir).map_err(|e| {
        BundleError::new(
            ERR_EXEC,
            format!("无法创建 `{}`：{e}", resources_dir.display()),
        )
    })?;

    let exe_name = format!("{}.exe", req.bin_name);
    let app_exe = app_dir.join(&exe_name);
    copy_file(&req.exe_path, &app_exe)?;
    for res in &req.config.resources {
        copy_resource(Path::new(res), &resources_dir)?;
    }

    let icon_opt: Option<std::path::PathBuf> = if let Some(icon) = req.windows_icon() {
        let dst = app_dir.join("icon.ico");
        match ext_of(icon).as_str() {
            "ico" => {
                copy_file(Path::new(icon), &dst)?;
            }
            "png" => {
                let png = fs::read(icon).map_err(|e| {
                    BundleError::new(ERR_ASSET, format!("读取 Windows 图标 `{icon}` 失败：{e}"))
                })?;
                let ico = png_bytes_to_ico(&png)?;
                fs::write(&dst, ico).map_err(|e| {
                    BundleError::new(ERR_EXEC, format!("写入 `{}` 失败：{e}", dst.display()))
                })?;
            }
            _ => unreachable!("preflight 已校验扩展名"),
        }
        Some(dst)
    } else {
        None
    };

    let script = render_nsis_script(req, &app_exe, &resources_dir, icon_opt.as_deref(), artifact);
    let script_path = staging.join("installer.nsi");
    fs::write(&script_path, script).map_err(|e| {
        BundleError::new(
            ERR_EXEC,
            format!("写入 NSIS 脚本 `{}` 失败：{e}", script_path.display()),
        )
    })?;

    let makensis = resolve_tool("LX_MAKENSIS", "makensis", HINT_MAKENSIS)?;
    ToolSpec::new(&makensis)
        .arg(&script_path)
        .run("生成 Windows 安装器")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BundleConfig, WindowsConfig, host_arch, host_os};

    fn sample() -> BundleRequest {
        BundleRequest {
            package_dir: "/tmp/pkg".into(),
            package_name: "linc".into(),
            version: "0.1.0".into(),
            bin_name: "linc".into(),
            exe_path: "/tmp/pkg/linc.exe".into(),
            target_os: host_os().into(),
            target_arch: host_arch().into(),
            config: BundleConfig {
                name: "Linc".into(),
                identifier: "dev.liuxing.linc".into(),
                publisher: "Liuxing".into(),
                windows: WindowsConfig {
                    desktop_shortcut: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        }
    }

    #[test]
    fn nsis_script_has_install_and_uninstall_sections() {
        let r = sample();
        let script = render_nsis_script(
            &r,
            Path::new("/tmp/stage/app/linc.exe"),
            Path::new("/tmp/stage/app/resources"),
            Some(Path::new("/tmp/stage/app/icon.ico")),
            Path::new("/tmp/dist/Linc-0.1.0-windows-x86_64-setup.exe"),
        );
        assert!(script.contains("OutFile \"/tmp/dist/Linc-0.1.0-windows-x86_64-setup.exe\""));
        assert!(script.contains("Icon \"/tmp/stage/app/icon.ico\""));
        assert!(script.contains("InstallDir \"$LOCALAPPDATA\\Programs\\Linc\""));
        assert!(script.contains("File \"/tmp/stage/app/linc.exe\""));
        assert!(script.contains("File /r \"/tmp/stage/app/resources/*.*\""));
        assert!(script.contains("WriteUninstaller \"$INSTDIR\\Uninstall.exe\""));
        assert!(script.contains("CreateShortcut \"$DESKTOP\\${APP_NAME}.lnk\""));
        assert!(script.contains("WriteRegStr HKCU \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${APP_ID}\""));
        assert!(script.contains("Section \"Uninstall\""));
        assert!(script.contains("DeleteRegKey HKCU"));
    }

    #[test]
    fn desktop_shortcut_can_be_disabled() {
        let mut r = sample();
        r.config.windows.desktop_shortcut = false;
        let script = render_nsis_script(
            &r,
            Path::new("/tmp/stage/app/linc.exe"),
            Path::new("/tmp/stage/app/resources"),
            None,
            Path::new("/tmp/out.exe"),
        );
        assert!(!script.contains("$DESKTOP"));
        assert!(!script.contains("Icon "));
        assert!(script.contains("$SMPROGRAMS"));
    }

    #[test]
    fn preflight_rejects_bad_icon_extension() {
        let mut r = sample();
        let dir = std::env::temp_dir().join(format!("lx-bundle-win-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let icon = dir.join("icon.icns");
        fs::write(&icon, b"x").unwrap();
        r.config.icon = Some(icon.to_string_lossy().into_owned());
        let err = preflight(&r).unwrap_err();
        assert_eq!(err.code, ERR_ASSET);
        let _ = fs::remove_dir_all(&dir);
    }
}
