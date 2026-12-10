use zed_extension_api::{self as zed, LanguageServerId, Result, Worktree};

struct LxExtension;

/// 定位 `lx` 可执行文件（`lx lsp` 内置语言服务器）。
///
/// 顺序：PATH 里的 `lx` → 仓库根 `lx.sh`（自动备好工具链并按需重建）。
/// 两者都找不到时报错，而不是静默不启动。
fn locate_lx(worktree: &Worktree) -> Option<(String, Vec<String>)> {
    if let Some(path) = worktree.which("lx") {
        return Some((path, vec!["lsp".to_string()]));
    }

    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(dir) = std::env::current_dir() {
        candidates.push(dir.join("lx.sh"));
        candidates.push(dir.join("..").join("..").join("lx.sh"));
    }
    let root = worktree.root_path();
    let mut current = std::path::Path::new(&root);
    loop {
        candidates.push(current.join("lx.sh"));
        candidates.push(
            current
                .join("extensions")
                .join("zed-lx")
                .join("..")
                .join("..")
                .join("lx.sh"),
        );
        match current.parent() {
            Some(parent) => current = parent,
            None => break,
        }
    }

    candidates
        .into_iter()
        .find(|path| path.is_file())
        .map(|path| (path.to_string_lossy().into_owned(), vec!["lsp".to_string()]))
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
                "找不到 lx：PATH 里没有 `lx`，工作区根（{}）及其上级也没有 lx.sh",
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
