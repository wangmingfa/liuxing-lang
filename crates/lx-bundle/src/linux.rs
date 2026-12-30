//! Linux 打包：标准 AppDir（AppRun / usr/bin / usr/share / hicolor desktop 图标）
//! + `appimagetool` 生成 `.AppImage`。

use crate::util::{
    ToolSpec, copy_file, copy_resource, png_dimensions, resolve_tool, set_executable,
};
use crate::{BundleError, BundleRequest, ERR_ASSET, ERR_EXEC};
use std::fs;
use std::path::Path;

const HINT_APPIMAGETOOL: &str = "下载 AppImageKit/appimagetool 放到 PATH（或设置 LX_APPIMAGETOOL 指向可执行文件）；Linux 上也可安装 FUSE 或使用 appimagetool 的 --appimage-extract-and-run 版本";

pub fn preflight(req: &BundleRequest) -> Result<(), BundleError> {
    if let Some(icon) = req.linux_icon() {
        match ext_of(icon).as_str() {
            "png" | "svg" => {}
            other => {
                return Err(BundleError::new(
                    ERR_ASSET,
                    format!("Linux 图标只支持 .png 或 .svg，收到 `.{}`：{icon}", other),
                ));
            }
        }
    }
    resolve_tool("LX_APPIMAGETOOL", "appimagetool", HINT_APPIMAGETOOL)?;
    Ok(())
}

fn ext_of(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// 生成 `.desktop` 桌面入口文本（独立成函数便于单测）。
pub fn render_desktop(req: &BundleRequest) -> String {
    let name = req.display_name();
    let mut cats: Vec<String> = req
        .config
        .linux
        .categories
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if cats.is_empty() {
        cats.push("Development".to_string());
    }
    let categories = format!("{};", cats.join(";"));
    let mut s = String::new();
    s.push_str("[Desktop Entry]\n");
    s.push_str("Type=Application\n");
    s.push_str(&format!("Name={name}\n"));
    s.push_str(&format!("Exec={}\n", req.bin_name));
    s.push_str(&format!("Icon={}\n", req.bin_name));
    s.push_str(&format!("Categories={categories}\n"));
    if !req.config.description.trim().is_empty() {
        s.push_str(&format!("Comment={}\n", req.config.description.trim()));
    }
    s.push_str("Terminal=false\n");
    s
}

fn appimage_arch(arch: &str) -> &str {
    match arch {
        "x86_64" | "aarch64" | "arm" | "i686" | "riscv64" => arch,
        _ => arch,
    }
}

pub fn build(req: &BundleRequest, staging: &Path, artifact: &Path) -> Result<(), BundleError> {
    let dir_name = format!("{}.AppDir", req.display_name().replace(' ', "_"));
    let appdir = staging.join(&dir_name);
    let usr_bin = appdir.join("usr/bin");
    let usr_share_app = appdir.join("usr/share").join(&req.bin_name);
    let applications = appdir.join("usr/share/applications");
    eprintln!("bundle: 构建 AppDir {}", appdir.display());
    for dir in [&usr_bin, &usr_share_app, &applications] {
        fs::create_dir_all(dir).map_err(|e| {
            BundleError::new(ERR_EXEC, format!("无法创建 `{}`：{e}", dir.display()))
        })?;
    }

    let exe_dst = usr_bin.join(&req.bin_name);
    copy_file(&req.exe_path, &exe_dst)?;
    set_executable(&exe_dst)?;
    for res in &req.config.resources {
        copy_resource(Path::new(res), &usr_share_app)?;
    }

    let desktop = render_desktop(req);
    let desktop_name = format!("{}.desktop", req.bin_name);
    fs::write(applications.join(&desktop_name), &desktop)
        .map_err(|e| BundleError::new(ERR_EXEC, format!("写入 .desktop 失败：{e}")))?;
    fs::write(appdir.join(&desktop_name), &desktop)
        .map_err(|e| BundleError::new(ERR_EXEC, format!("写入 AppDir 根 .desktop 失败：{e}")))?;

    if let Some(icon) = req.linux_icon() {
        let src = Path::new(icon);
        let ext = ext_of(icon);
        match ext.as_str() {
            "svg" => {
                let dst_dir = appdir.join("usr/share/icons/hicolor/scalable/apps");
                fs::create_dir_all(&dst_dir)
                    .map_err(|e| BundleError::new(ERR_EXEC, format!("无法创建图标目录：{e}")))?;
                copy_file(src, &dst_dir.join(format!("{}.svg", req.bin_name)))?;
                copy_file(src, &appdir.join(format!("{}.svg", req.bin_name)))?;
            }
            "png" => {
                let bytes = fs::read(src).map_err(|e| {
                    BundleError::new(ERR_ASSET, format!("读取 Linux 图标 `{icon}` 失败：{e}"))
                })?;
                let (w, h) = png_dimensions(&bytes)?;
                let dst_dir = appdir
                    .join("usr/share/icons/hicolor")
                    .join(format!("{w}x{h}"))
                    .join("apps");
                fs::create_dir_all(&dst_dir)
                    .map_err(|e| BundleError::new(ERR_EXEC, format!("无法创建图标目录：{e}")))?;
                copy_file(src, &dst_dir.join(format!("{}.png", req.bin_name)))?;
                copy_file(src, &appdir.join(format!("{}.png", req.bin_name)))?;
            }
            _ => unreachable!("preflight 已校验扩展名"),
        }
    }

    let apprun_path = appdir.join("AppRun");
    let apprun = format!(
        "#!/bin/sh\nHERE=\"$(dirname \"$(readlink -f \"$0\")\")\"\nexport APPDIR=\"$HERE\"\nexec \"$HERE/usr/bin/{}\" \"$@\"\n",
        req.bin_name
    );
    fs::write(&apprun_path, apprun)
        .map_err(|e| BundleError::new(ERR_EXEC, format!("写入 AppRun 失败：{e}")))?;
    set_executable(&apprun_path)?;

    let appimagetool = resolve_tool("LX_APPIMAGETOOL", "appimagetool", HINT_APPIMAGETOOL)?;
    ToolSpec::new(&appimagetool)
        .arg(&appdir)
        .arg(artifact)
        .env("ARCH", appimage_arch(&req.target_arch))
        .run("生成 AppImage")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BundleConfig, LinuxConfig, host_arch, host_os};

    fn sample() -> BundleRequest {
        BundleRequest {
            package_dir: "/tmp/pkg".into(),
            package_name: "linc".into(),
            version: "0.1.0".into(),
            bin_name: "linc".into(),
            exe_path: "/tmp/pkg/linc".into(),
            target_os: host_os().into(),
            target_arch: host_arch().into(),
            config: BundleConfig {
                name: "Linc".into(),
                identifier: "dev.liuxing.linc".into(),
                description: "Liuxing Language IDE".into(),
                linux: LinuxConfig {
                    categories: vec!["Development".into(), "IDE".into()],
                    ..Default::default()
                },
                ..Default::default()
            },
        }
    }

    #[test]
    fn desktop_entry_fields() {
        let d = render_desktop(&sample());
        assert!(d.contains("[Desktop Entry]"));
        assert!(d.contains("Type=Application"));
        assert!(d.contains("Name=Linc"));
        assert!(d.contains("Exec=linc"));
        assert!(d.contains("Icon=linc"));
        assert!(d.contains("Categories=Development;IDE;"));
        assert!(d.contains("Comment=Liuxing Language IDE"));
        assert!(d.contains("Terminal=false"));
    }

    #[test]
    fn preflight_rejects_bad_icon_extension() {
        let mut r = sample();
        let dir = std::env::temp_dir().join(format!("lx-bundle-linux-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let icon = dir.join("icon.ico");
        fs::write(&icon, b"x").unwrap();
        r.config.icon = Some(icon.to_string_lossy().into_owned());
        let err = preflight(&r).unwrap_err();
        assert_eq!(err.code, ERR_ASSET);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn build_appdir_layout_with_fake_appimagetool() {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("lx-bundle-linux-build-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let pkg = root.join("pkg");
        let assets = pkg.join("assets");
        fs::create_dir_all(&assets).unwrap();
        fs::write(assets.join("data.txt"), b"hi").unwrap();
        // 最小 PNG 头（IHDR 16x16）
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&16u32.to_be_bytes());
        png.extend_from_slice(&16u32.to_be_bytes());
        png.extend_from_slice(&[0u8; 5]);
        let icon = pkg.join("icon.png");
        fs::write(&icon, &png).unwrap();
        let exe = pkg.join("linc");
        fs::write(&exe, b"#!/bin/sh\necho hi\n").unwrap();
        let tool = root.join("fake-appimagetool.sh");
        fs::write(&tool, "#!/bin/sh\nout=\"$2\"\nprintf appimage > \"$out\"\n").unwrap();
        let mut perms = fs::metadata(&tool).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&tool, perms).unwrap();
        // 测试内临时设置环境变量（仅本测试读取 LX_APPIMAGETOOL）
        unsafe {
            std::env::set_var("LX_APPIMAGETOOL", &tool);
        }
        let req = BundleRequest {
            package_dir: pkg.clone(),
            package_name: "linc".into(),
            version: "0.1.0".into(),
            bin_name: "linc".into(),
            exe_path: exe,
            target_os: "linux".into(),
            target_arch: std::env::consts::ARCH.to_string(),
            config: BundleConfig {
                name: "Linc".into(),
                identifier: "dev.liuxing.linc".into(),
                icon: Some(icon.to_string_lossy().into_owned()),
                resources: vec![assets.to_string_lossy().into_owned()],
                ..Default::default()
            },
        };
        let artifact = req.artifact_path();
        // 直接调用 build，绕过宿主平台检查（本单测在任意宿主验证布局逻辑）
        let staging = root.join("staging");
        fs::create_dir_all(&staging).unwrap();
        fs::create_dir_all(artifact.parent().unwrap()).unwrap();
        build(&req, &staging, &artifact).unwrap();
        let appdir = staging.join("Linc.AppDir");
        assert!(appdir.join("AppRun").is_file());
        assert!(appdir.join("usr/bin/linc").is_file());
        assert!(appdir.join("usr/share/linc/assets/data.txt").is_file());
        assert!(appdir.join("usr/share/applications/linc.desktop").is_file());
        assert!(
            appdir
                .join("usr/share/icons/hicolor/16x16/apps/linc.png")
                .is_file()
        );
        assert!(appdir.join("linc.desktop").is_file());
        assert!(artifact.is_file());
        unsafe {
            std::env::remove_var("LX_APPIMAGETOOL");
        }
        let _ = fs::remove_dir_all(&root);
    }
}
