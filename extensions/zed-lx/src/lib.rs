use zed_extension_api::{self as zed, LanguageServerId, Result, Worktree};

struct LxExtension;

impl zed::Extension for LxExtension {
    fn new() -> Self {
        Self
    }

    fn language_server_command(
        &mut self,
        _language_server_id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<zed::Command> {
        let root = worktree.root_path();
        let script = format!("{root}/extensions/zed-lx/lsp/lx-lsp.py");
        let python = worktree
            .which("python3")
            .ok_or_else(|| "python3 was not found in PATH".to_string())?;
        Ok(zed::Command {
            command: python,
            args: vec![script],
            env: Default::default(),
        })
    }
}

zed::register_extension!(LxExtension);
