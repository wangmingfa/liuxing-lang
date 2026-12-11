use zed_extension_api::{self as zed, LanguageServerId, Result, Worktree};

struct LxExtension;

/// 定位 `lx` 可执行文件（`lx lsp` 内置语言服务器）。
///
/// 顺序：PATH 里的 `lx` → 仓库根的 `lx.sh`（自动备好工具链并按需重建）。
/// 两者都找不到时报错，而不是静默不启动。
///
/// 注意：扩展跑在 wasm 沙箱里，`std::fs` 看不到宿主机文件
/// （`Path::is_file()` 恒为 false，曾因此误报“没有 lx.sh”），
/// 所以仓库里有没有 `lx.sh` 必须用宿主的 `worktree.read_text_file` 去问。
fn locate_lx(worktree: &Worktree) -> Option<(String, Vec<String>)> {
    if let Some(path) = worktree.which("lx") {
        return Some((path, vec!["lsp".to_string()]));
    }

    if worktree.read_text_file("lx.sh").is_ok() {
        let script = std::path::Path::new(&worktree.root_path()).join("lx.sh");
        return Some((
            script.to_string_lossy().into_owned(),
            vec!["lsp".to_string()],
        ));
    }

    None
}

impl zed::Extension for LxExtension {
    fn new() -> Self {
        Self
    }

    fn language_server_command(
        &mut self,
        _language_server_id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<zed::Command> {
        let (command, args) = locate_lx(worktree).ok_or_else(|| {
            format!(
                "找不到 lx：PATH 里没有 `lx`，工作区根（{}）下也没有 lx.sh。\
                 装上 lx（或把仓库的 lx.sh 软链成 PATH 里的 `lx`）再重开文件。",
                worktree.root_path()
            )
        })?;
        Ok(zed::Command {
            command,
            args,
            env: Default::default(),
        })
    }
}

zed::register_extension!(LxExtension);
