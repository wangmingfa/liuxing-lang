//! Liuxing 桌面应用打包器（`lx build` 的 `[bundle]` 阶段）。
//!
//! 只做**宿主本机打包**：由 `lx build` 编译出可执行文件后调用，按当前宿主 OS
//! 生成 macOS `.dmg`、Windows NSIS 安装器 `.exe` 或 Linux `.AppImage`。
//! 外部工具（hdiutil/codesign、makensis、appimagetool）通过环境变量可覆盖，
//! 方便测试注入假工具与在非标准路径安装工具链。

mod linux;
mod macos;
mod util;
mod windows;

use std::fmt;
use std::path::{Path, PathBuf};

pub use util::{artifact_filename, copy_file, xml_escape};

/// 诊断码：打包配置/清单错误。
pub const ERR_CONFIG: &str = "LX0410";
/// 诊断码：目标平台不是宿主平台（交叉打包需关闭 bundle 或改用本机构建）。
pub const ERR_TARGET: &str = "LX0411";
/// 诊断码：图标/资源文件缺失或类型不支持。
pub const ERR_ASSET: &str = "LX0412";
/// 诊断码：打包所需外部工具不可用。
pub const ERR_TOOL: &str = "LX0413";
/// 诊断码：外部打包工具执行失败或产物未生成。
pub const ERR_EXEC: &str = "LX0414";

#[derive(Debug, Clone)]
pub struct BundleError {
    pub code: &'static str,
    pub msg: String,
}

impl BundleError {
    pub fn new(code: &'static str, msg: impl Into<String>) -> Self {
        BundleError {
            code,
            msg: msg.into(),
        }
    }
}

impl fmt::Display for BundleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "error[{}]: {}", self.code, self.msg)
    }
}

impl std::error::Error for BundleError {}

/// `[bundle]` 顶层配置。路径在清单解析阶段已经按包根目录拼接/归一。
#[derive(Debug, Clone, Default)]
pub struct BundleConfig {
    /// 展示名（也是应用/安装器显示名）；清单默认取 `[package] name`。
    pub name: String,
    /// 反向域名标识；清单默认 `dev.lx.<包名>`。
    pub identifier: String,
    /// 各平台默认图标（macOS 用 `.icns`/`.png`，Windows 用 `.ico`/`.png`，Linux 用 `.png`/`.svg`）。
    pub icon: Option<String>,
    /// 复制到打包资源根的包内文件/目录列表。
    pub resources: Vec<String>,
    pub description: String,
    pub publisher: String,
    /// 产物输出目录；清单默认 `<包根>/dist`。
    pub out_dir: String,
    pub macos: MacosConfig,
    pub windows: WindowsConfig,
    pub linux: LinuxConfig,
}

#[derive(Debug, Clone, Default)]
pub struct MacosConfig {
    pub icon: Option<String>,
    /// `LSApplicationCategoryType`，默认 `public.app-category.developer-tools`。
    pub category: Option<String>,
    /// `LSMinimumSystemVersion`，默认 `11.0`。
    pub minimum_system_version: Option<String>,
    /// `"ad-hoc"`（默认）| `"none"` | 具体 codesign 身份。
    pub sign: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct WindowsConfig {
    pub icon: Option<String>,
    /// 是否给所有用户/当前用户创建桌面快捷方式（默认 false）。
    pub desktop_shortcut: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LinuxConfig {
    pub icon: Option<String>,
    /// 桌面菜单分类，默认 `["Development"]`。
    pub categories: Vec<String>,
}

/// 一次打包请求：由 `lx build` 在可执行文件生成后填写。
#[derive(Debug, Clone)]
pub struct BundleRequest {
    pub package_dir: PathBuf,
    pub package_name: String,
    pub version: String,
    /// 选中的 `[[bin]]` 名（也是包内可执行文件名）。
    pub bin_name: String,
    pub exe_path: PathBuf,
    pub target_os: String,
    pub target_arch: String,
    pub config: BundleConfig,
}

#[derive(Debug, Clone)]
pub struct BundleArtifact {
    /// 最终产物路径（`.dmg` / `-setup.exe` / `.AppImage`）。
    pub path: PathBuf,
    /// 平台标签：`macos` / `windows` / `linux`。
    pub platform: &'static str,
}

pub fn host_os() -> &'static str {
    std::env::consts::OS
}

pub fn host_arch() -> &'static str {
    std::env::consts::ARCH
}

impl BundleRequest {
    /// 生效的展示名；空则退回包名。
    pub fn display_name(&self) -> &str {
        let n = self.config.name.trim();
        if n.is_empty() { &self.package_name } else { n }
    }

    pub fn identifier(&self) -> String {
        let id = self.config.identifier.trim();
        if id.is_empty() {
            format!("dev.lx.{}", self.package_name)
        } else {
            id.to_string()
        }
    }

    pub fn out_dir(&self) -> PathBuf {
        let raw = self.config.out_dir.trim();
        if raw.is_empty() {
            self.package_dir.join("dist")
        } else {
            // 清单解析阶段已按包根拼好（相对包根的 `out_dir` 已变成相对 cwd 的路径）。
            PathBuf::from(raw)
        }
    }

    pub fn staging_dir(&self) -> PathBuf {
        self.out_dir()
            .join(".lx-bundle")
            .join(self.target_os.as_str())
    }

    /// staging 里可直接复制/安装的成品目录（macOS `<Name>.app`、Windows `app`、
    /// Linux `<Name>.AppDir`），供 `post_build` 钩子通过环境变量拿到。
    pub fn staged_app_dir(&self) -> PathBuf {
        let staging = self.staging_dir();
        match self.target_os.as_str() {
            "macos" => staging.join(format!("{}.app", self.display_name())),
            "windows" => staging.join("app"),
            "linux" => staging.join(format!("{}.AppDir", self.display_name().replace(' ', "_"))),
            _ => staging,
        }
    }

    pub fn artifact_path(&self) -> PathBuf {
        let ext = match self.target_os.as_str() {
            "macos" => "dmg",
            "windows" => "exe",
            "linux" => "AppImage",
            other => other,
        };
        let mut file = artifact_filename(
            self.display_name(),
            &self.version,
            &self.target_os,
            &self.target_arch,
            ext,
        );
        if self.target_os == "windows" {
            if let Some(stem) = file.strip_suffix(".exe") {
                file = format!("{stem}-setup.exe");
            }
        }
        self.out_dir().join(file)
    }

    pub fn macos_icon(&self) -> Option<&str> {
        self.config
            .macos
            .icon
            .as_deref()
            .or(self.config.icon.as_deref())
    }

    pub fn windows_icon(&self) -> Option<&str> {
        self.config
            .windows
            .icon
            .as_deref()
            .or(self.config.icon.as_deref())
    }

    pub fn linux_icon(&self) -> Option<&str> {
        self.config
            .linux
            .icon
            .as_deref()
            .or(self.config.icon.as_deref())
    }
}

/// 打包前预检：配置校验、资源/图标存在性、目标平台是否为宿主、外部工具是否可用。
/// 在编译开始前调用，避免编完才发现缺工具/配置写错。
pub fn preflight(req: &BundleRequest) -> Result<(), BundleError> {
    validate_request(req)?;
    if req.target_os != host_os() || req.target_arch != host_arch() {
        return Err(BundleError::new(
            ERR_TARGET,
            format!(
                "当前请求的目标是 {}-{}，但 `[bundle]` 只支持宿主本机打包（当前宿主 {}-{}）；\
                 跨平台发布请在对应系统上分别执行 `lx build`，或加 `--no-bundle` 只做交叉编译",
                req.target_os,
                req.target_arch,
                host_os(),
                host_arch()
            ),
        ));
    }
    match req.target_os.as_str() {
        "macos" => macos::preflight(req),
        "windows" => windows::preflight(req),
        "linux" => linux::preflight(req),
        other => Err(BundleError::new(
            ERR_TARGET,
            format!("`[bundle]` 不支持宿主平台 `{other}`（只支持 macos / windows / linux）"),
        )),
    }
}

/// 执行打包。成功返回最终产物路径；失败保留 staging 目录便于排查。
pub fn bundle(req: &BundleRequest) -> Result<BundleArtifact, BundleError> {
    preflight(req)?;
    if !req.exe_path.is_file() {
        return Err(BundleError::new(
            ERR_EXEC,
            format!("待打包的可执行文件不存在：{}", req.exe_path.display()),
        ));
    }
    let out_dir = req.out_dir();
    std::fs::create_dir_all(&out_dir).map_err(|e| {
        BundleError::new(
            ERR_EXEC,
            format!("无法创建输出目录 `{}`：{e}", out_dir.display()),
        )
    })?;
    let staging = req.staging_dir();
    if staging.exists() {
        std::fs::remove_dir_all(&staging).map_err(|e| {
            BundleError::new(
                ERR_EXEC,
                format!("无法清理旧 staging 目录 `{}`：{e}", staging.display()),
            )
        })?;
    }
    std::fs::create_dir_all(&staging).map_err(|e| {
        BundleError::new(
            ERR_EXEC,
            format!("无法创建 staging 目录 `{}`：{e}", staging.display()),
        )
    })?;
    let artifact = req.artifact_path();
    if artifact.exists() {
        let _ = std::fs::remove_file(&artifact);
    }
    match req.target_os.as_str() {
        "macos" => macos::build(req, &staging, &artifact)?,
        "windows" => windows::build(req, &staging, &artifact)?,
        "linux" => linux::build(req, &staging, &artifact)?,
        other => {
            return Err(BundleError::new(
                ERR_TARGET,
                format!("未知打包平台：{other}"),
            ));
        }
    }
    if !artifact.is_file() {
        return Err(BundleError::new(
            ERR_EXEC,
            format!(
                "打包工具执行完成但未生成产物：{}（请检查工具输出）",
                artifact.display()
            ),
        ));
    }
    Ok(BundleArtifact {
        path: artifact,
        platform: match req.target_os.as_str() {
            "macos" => "macos",
            "windows" => "windows",
            _ => "linux",
        },
    })
}

/// 只做配置结构校验（不碰磁盘和工具）；清单阶段与 preflight 共用。
pub fn validate_config(req: &BundleRequest) -> Result<(), BundleError> {
    let name = req.display_name().trim();
    if name.is_empty() {
        return Err(BundleError::new(ERR_CONFIG, "`[bundle] name` 不能为空"));
    }
    if name.contains('/') || name.contains('\\') || name.contains('\0') {
        return Err(BundleError::new(
            ERR_CONFIG,
            format!("`[bundle] name` 不能包含路径分隔符：{name}"),
        ));
    }
    let id = req.identifier();
    if id.is_empty()
        || id
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_'))
    {
        return Err(BundleError::new(
            ERR_CONFIG,
            format!(
                "`[bundle] identifier` 只能包含 ASCII 字母/数字/点/连字符/下划线（如 `dev.liuxing.linc`）：{id}"
            ),
        ));
    }
    if req.bin_name.trim().is_empty() || req.bin_name.contains('/') || req.bin_name.contains('\\') {
        return Err(BundleError::new(
            ERR_CONFIG,
            format!("无效的可执行入口名：`{}`", req.bin_name),
        ));
    }
    if req.version.trim().is_empty() {
        return Err(BundleError::new(
            ERR_CONFIG,
            "启用 `[bundle]` 时 `[package] version` 必填（用于产物名与安装器版本号）",
        ));
    }
    if let Some(icon) = req.macos_icon() {
        check_asset_path(req, icon, "macOS 图标")?;
    }
    if let Some(icon) = req.windows_icon() {
        check_asset_path(req, icon, "Windows 图标")?;
    }
    if let Some(icon) = req.linux_icon() {
        check_asset_path(req, icon, "Linux 图标")?;
    }
    for r in &req.config.resources {
        // 清单解析阶段已把相对路径拼上包根，这里直接按当前工作目录口径检查。
        let p = Path::new(r);
        if !p.exists() {
            return Err(BundleError::new(
                ERR_ASSET,
                format!("`[bundle] resources` 条目不存在：{}", p.display()),
            ));
        }
    }
    Ok(())
}

fn validate_request(req: &BundleRequest) -> Result<(), BundleError> {
    validate_config(req)?;
    for r in &req.config.resources {
        let p = Path::new(r);
        if !p.exists() {
            return Err(BundleError::new(
                ERR_ASSET,
                format!("`[bundle] resources` 条目不存在：{r}"),
            ));
        }
    }
    Ok(())
}

fn check_asset_path(_req: &BundleRequest, raw: &str, what: &str) -> Result<(), BundleError> {
    // 清单解析阶段已按包根拼好路径；这里不再二次拼 `package_dir`。
    let p = Path::new(raw);
    if !p.exists() {
        return Err(BundleError::new(
            ERR_ASSET,
            format!("{what}不存在：{}", p.display()),
        ));
    }
    if !p.is_file() {
        return Err(BundleError::new(
            ERR_ASSET,
            format!("{what}不是文件：{}", p.display()),
        ));
    }
    Ok(())
}

/// 诊断入口：`lx build` 打印错误用。
pub fn render_error(err: &BundleError, manifest_path: &str) -> String {
    format!(
        "error[{}]: {}\n  --> {}\n",
        err.code, err.msg, manifest_path
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req() -> BundleRequest {
        BundleRequest {
            package_dir: PathBuf::from("/tmp/pkg"),
            package_name: "linc".into(),
            version: "0.1.0".into(),
            bin_name: "linc".into(),
            exe_path: PathBuf::from("/tmp/pkg/linc"),
            target_os: host_os().into(),
            target_arch: host_arch().into(),
            config: BundleConfig {
                name: "Linc".into(),
                identifier: "dev.liuxing.linc".into(),
                ..Default::default()
            },
        }
    }

    #[test]
    fn names_and_defaults() {
        let mut r = req();
        assert_eq!(r.display_name(), "Linc");
        assert_eq!(r.identifier(), "dev.liuxing.linc");
        assert_eq!(r.out_dir(), PathBuf::from("/tmp/pkg/dist"));
        assert_eq!(
            r.staging_dir(),
            PathBuf::from("/tmp/pkg/dist/.lx-bundle").join(host_os())
        );
        r.target_os = "macos".into();
        assert_eq!(
            r.staged_app_dir(),
            PathBuf::from("/tmp/pkg/dist/.lx-bundle/macos/Linc.app")
        );
        r.target_os = "windows".into();
        assert_eq!(
            r.staged_app_dir(),
            PathBuf::from("/tmp/pkg/dist/.lx-bundle/windows/app")
        );
        r.target_os = "linux".into();
        r.config.name = "Hello App".into();
        assert_eq!(
            r.staged_app_dir(),
            PathBuf::from("/tmp/pkg/dist/.lx-bundle/linux/Hello_App.AppDir")
        );
        r.config.name = "Linc".into();
        r.config.name.clear();
        assert_eq!(r.display_name(), "linc");
        r.config.identifier.clear();
        assert_eq!(r.identifier(), "dev.lx.linc");
    }

    #[test]
    fn artifact_names_per_platform() {
        let mut r = req();
        r.target_os = "macos".into();
        r.target_arch = "aarch64".into();
        assert_eq!(
            r.artifact_path(),
            PathBuf::from("/tmp/pkg/dist/Linc-0.1.0-macos-aarch64.dmg")
        );
        r.target_os = "windows".into();
        r.target_arch = "x86_64".into();
        assert_eq!(
            r.artifact_path(),
            PathBuf::from("/tmp/pkg/dist/Linc-0.1.0-windows-x86_64-setup.exe")
        );
        r.target_os = "linux".into();
        assert_eq!(
            r.artifact_path(),
            PathBuf::from("/tmp/pkg/dist/Linc-0.1.0-linux-x86_64.AppImage")
        );
    }

    #[test]
    fn config_validation_rejects_bad_identifier_and_assets() {
        let mut r = req();
        r.config.identifier = "bad id".into();
        assert_eq!(validate_config(&r).unwrap_err().code, ERR_CONFIG);
        r.config.identifier = "dev.liuxing.linc".into();
        r.config.resources = vec!["/definitely/not/exists".into()];
        assert_eq!(validate_config(&r).unwrap_err().code, ERR_ASSET);
        r.config.resources.clear();
        r.version.clear();
        assert_eq!(validate_config(&r).unwrap_err().code, ERR_CONFIG);
    }

    #[test]
    fn cross_target_preflight_is_rejected() {
        let mut r = req();
        r.target_os = if host_os() == "linux" {
            "macos".into()
        } else {
            "linux".into()
        };
        // 即使资源/工具不满足，也应先在目标检查上给出明确错误
        let err = preflight(&r).unwrap_err();
        assert_eq!(err.code, ERR_TARGET);
        assert!(err.msg.contains("宿主本机"));
    }
}
