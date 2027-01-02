//! macOS 打包：`<Name>.app`（Contents/MacOS、Info.plist、Resources）+ ULFO `.dmg`。

use crate::util::{
    ToolSpec, copy_dir_all, copy_file, copy_resource, resolve_tool, set_executable, xml_escape,
};
use crate::{BundleError, BundleRequest, ERR_ASSET};
use std::fs;
use std::path::Path;

const HINT_HDIUTIL: &str =
    "macOS 系统自带 /usr/bin/hdiutil；若 PATH 不完整请用 LX_HDIUTIL 指定路径";
const HINT_CODESIGN: &str =
    "macOS 系统自带 /usr/bin/codesign；或在 `[bundle.macos] sign = \"none\"` 跳过签名";
const HINT_ICON: &str = "PNG 转 ICNS 需要 macOS 自带的 sips 与 iconutil（可用 LX_SIPS / LX_ICONUTIL 指定），或直接提供 .icns 图标";

pub fn preflight(req: &BundleRequest) -> Result<(), BundleError> {
    if let Some(icon) = req.macos_icon() {
        let ext = ext_of(icon);
        match ext.as_str() {
            "icns" => {}
            "png" => {
                resolve_tool("LX_SIPS", "sips", HINT_ICON)?;
                resolve_tool("LX_ICONUTIL", "iconutil", HINT_ICON)?;
            }
            other => {
                return Err(BundleError::new(
                    ERR_ASSET,
                    format!("macOS 图标只支持 .icns 或 .png，收到 `.{}`：{icon}", other),
                ));
            }
        }
    }
    resolve_tool("LX_HDIUTIL", "hdiutil", HINT_HDIUTIL)?;
    if sign_mode(req) != "none" {
        resolve_tool("LX_CODESIGN", "codesign", HINT_CODESIGN)?;
    }
    Ok(())
}

fn sign_mode(req: &BundleRequest) -> String {
    match req.config.macos.sign.as_deref().map(str::trim) {
        None | Some("") => "ad-hoc".to_string(),
        Some(v) => v.to_string(),
    }
}

fn ext_of(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// 生成 Info.plist 文本（独立成函数便于单测）。
pub fn render_info_plist(req: &BundleRequest) -> String {
    let category = req
        .config
        .macos
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("public.app-category.developer-tools");
    let min_ver = req
        .config
        .macos
        .minimum_system_version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("11.0");
    let mut s = String::new();
    s.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    s.push_str("<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n");
    s.push_str("<plist version=\"1.0\">\n<dict>\n");
    let mut kv = |key: &str, val: &str| {
        s.push_str(&format!(
            "  <key>{key}</key>\n  <string>{}</string>\n",
            xml_escape(val)
        ));
    };
    kv("CFBundleDevelopmentRegion", "en");
    kv("CFBundleDisplayName", req.display_name());
    kv("CFBundleExecutable", &req.bin_name);
    kv("CFBundleIdentifier", &req.identifier());
    kv("CFBundleInfoDictionaryVersion", "6.0");
    kv("CFBundleName", req.display_name());
    kv("CFBundlePackageType", "APPL");
    kv("CFBundleShortVersionString", &req.version);
    kv("CFBundleVersion", &req.version);
    kv("LSApplicationCategoryType", category);
    kv("LSMinimumSystemVersion", min_ver);
    if req.macos_icon().is_some() {
        kv("CFBundleIconFile", "AppIcon");
    }
    if !req.config.description.trim().is_empty() {
        kv("CFBundleGetInfoString", &req.config.description);
    }
    if !req.config.publisher.trim().is_empty() {
        kv("NSHumanReadableCopyright", &req.config.publisher);
    }
    s.push_str("  <key>NSHighResolutionCapable</key>\n  <true/>\n");
    s.push_str("</dict>\n</plist>\n");
    s
}

pub fn build(req: &BundleRequest, staging: &Path, artifact: &Path) -> Result<(), BundleError> {
    let app_name = format!("{}.app", req.display_name());
    let app_dir = staging.join(&app_name);
    let contents = app_dir.join("Contents");
    let macos_dir = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&macos_dir).map_err(|e| {
        BundleError::new(
            crate::ERR_EXEC,
            format!("无法创建 `{}`：{e}", macos_dir.display()),
        )
    })?;
    fs::create_dir_all(&resources).map_err(|e| {
        BundleError::new(
            crate::ERR_EXEC,
            format!("无法创建 `{}`：{e}", resources.display()),
        )
    })?;

    let exe_dst = macos_dir.join(&req.bin_name);
    copy_file(&req.exe_path, &exe_dst)?;
    set_executable(&exe_dst)?;

    for res in &req.config.resources {
        copy_resource(Path::new(res), &resources)?;
    }

    if let Some(icon) = req.macos_icon() {
        let src = Path::new(icon);
        let dst = resources.join("AppIcon.icns");
        match ext_of(icon).as_str() {
            "icns" => {
                copy_file(src, &dst)?;
            }
            "png" => {
                convert_png_to_icns(src, staging, &dst)?;
            }
            _ => unreachable!("preflight 已校验扩展名"),
        }
    }

    let plist = render_info_plist(req);
    let plist_path = contents.join("Info.plist");
    fs::write(&plist_path, plist).map_err(|e| {
        BundleError::new(
            crate::ERR_EXEC,
            format!("写入 `{}` 失败：{e}", plist_path.display()),
        )
    })?;

    let mode = sign_mode(req);
    if mode != "none" {
        let codesign = resolve_tool("LX_CODESIGN", "codesign", HINT_CODESIGN)?;
        let identity = if mode == "ad-hoc" { "-" } else { mode.as_str() };
        ToolSpec::new(&codesign)
            .args(["--force", "--deep", "--sign", identity])
            .arg(&app_dir)
            .run("签名 .app")?;
    }

    // DMG 根：.app + /Applications 软链
    let dmg_root = staging.join("dmgroot");
    if dmg_root.exists() {
        let _ = fs::remove_dir_all(&dmg_root);
    }
    fs::create_dir_all(&dmg_root).map_err(|e| {
        BundleError::new(
            crate::ERR_EXEC,
            format!("无法创建 `{}`：{e}", dmg_root.display()),
        )
    })?;
    copy_dir_all(&app_dir, &dmg_root.join(&app_name))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink("/Applications", dmg_root.join("Applications")).map_err(|e| {
            BundleError::new(crate::ERR_EXEC, format!("创建 Applications 软链失败：{e}"))
        })?;
    }

    let hdiutil = resolve_tool("LX_HDIUTIL", "hdiutil", HINT_HDIUTIL)?;
    ToolSpec::new(&hdiutil)
        .args(["create", "-volname"])
        .arg(req.display_name())
        .arg("-srcfolder")
        .arg(&dmg_root)
        // ULFO（LZFSE）比 UDZO（zlib）产物小约 15%，打包耗时相同；linc 0.1.0
        // 实测 9.0MB → 7.7MB。LZFSE 镜像要求 OS X 10.11+（默认最低系统 11.0）。
        .args(["-ov", "-format", "ULFO"])
        .arg(artifact)
        .run("生成 DMG")?;
    Ok(())
}

fn convert_png_to_icns(png: &Path, staging: &Path, dst_icns: &Path) -> Result<(), BundleError> {
    let sips = resolve_tool("LX_SIPS", "sips", HINT_ICON)?;
    let iconutil = resolve_tool("LX_ICONUTIL", "iconutil", HINT_ICON)?;
    let iconset = staging.join("AppIcon.iconset");
    if iconset.exists() {
        let _ = fs::remove_dir_all(&iconset);
    }
    fs::create_dir_all(&iconset).map_err(|e| {
        BundleError::new(
            crate::ERR_EXEC,
            format!("无法创建 `{}`：{e}", iconset.display()),
        )
    })?;
    let variants: [(&str, u32); 10] = [
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ];
    for (file, size) in variants {
        let out = iconset.join(file);
        ToolSpec::new(&sips)
            .args(["-z", &size.to_string(), &size.to_string()])
            .arg(png)
            .arg("--out")
            .arg(&out)
            .run("生成 iconset")?;
    }
    ToolSpec::new(&iconutil)
        .args(["-c", "icns"])
        .arg(&iconset)
        .arg("-o")
        .arg(dst_icns)
        .run("转换 ICNS")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BundleConfig, ERR_CONFIG, host_arch, host_os};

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
                description: "A <B> & C".into(),
                publisher: "Liuxing".into(),
                ..Default::default()
            },
        }
    }

    #[test]
    fn plist_contains_expected_keys_and_escapes_xml() {
        let p = render_info_plist(&sample());
        assert!(p.contains("<key>CFBundleIdentifier</key>\n  <string>dev.liuxing.linc</string>"));
        assert!(p.contains("<key>CFBundleExecutable</key>\n  <string>linc</string>"));
        assert!(p.contains("<key>CFBundleShortVersionString</key>\n  <string>0.1.0</string>"));
        assert!(p.contains("A &lt;B&gt; &amp; C"));
        assert!(p.contains("<key>LSMinimumSystemVersion</key>\n  <string>11.0</string>"));
        assert!(p.contains("public.app-category.developer-tools"));
    }

    #[test]
    fn preflight_rejects_unsupported_icon_ext() {
        let mut r = sample();
        let dir = std::env::temp_dir().join(format!("lx-bundle-mac-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let icon = dir.join("icon.jpg");
        fs::write(&icon, b"x").unwrap();
        r.config.macos.icon = Some(icon.to_string_lossy().into_owned());
        let err = preflight(&r).unwrap_err();
        assert_eq!(err.code, ERR_ASSET);
        assert!(err.msg.contains(".icns"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_name_error_is_config() {
        let mut r = sample();
        r.config.name = "a/b".into();
        let err = crate::validate_config(&r).unwrap_err();
        assert_eq!(err.code, ERR_CONFIG);
    }
}
