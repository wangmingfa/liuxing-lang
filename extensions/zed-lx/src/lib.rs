use zed_extension_api::{self as zed, LanguageServerId, Result, Worktree};

const LSP_DIR: &str = "lsp";
const LSP_SCRIPT: &str = "lx-lsp.py";

struct LxExtension;

/// 定位 `lsp/lx-lsp.py`。
///
/// 先试扩展自身目录（Zed 把扩展工作目录通过 `PWD` 传入，dev extension 即源码目录），
/// 再从工作区根逐级向上找仓库里的 `extensions/zed-lx/lsp/`。
/// 这样无论工作区打开的是仓库根、仓库子目录还是扩展目录本身，都能找到脚本；
/// 找不到时返回 None，由调用方报错，而不是静默不启动。
fn locate_lsp_script(worktree: &Worktree) -> Option<String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();

    if let Ok(dir) = std::env::current_dir() {
        candidates.push(dir.join(LSP_DIR).join(LSP_SCRIPT));
        candidates.push(
            dir.join("extensions")
                .join("zed-lx")
                .join(LSP_DIR)
                .join(LSP_SCRIPT),
        );
    }

    let root = worktree.root_path();
    let mut current = std::path::Path::new(&root);
    loop {
        candidates.push(
            current
                .join("extensions")
                .join("zed-lx")
                .join(LSP_DIR)
                .join(LSP_SCRIPT),
        );
        match current.parent() {
            Some(parent) => current = parent,
            None => break,
        }
    }

    candidates
        .into_iter()
        .find(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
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
        let script = locate_lsp_script(worktree).ok_or_else(|| {
            format!(
                "找不到 lx-lsp.py：扩展目录与工作区根（{}）下都没有 extensions/zed-lx/lsp/{}",
                worktree.root_path(),
                LSP_SCRIPT
            )
        })?;
        let python = worktree
            .which("python3")
            .ok_or_else(|| "PATH 里找不到 python3（需要 Xcode 命令行工具）".to_string())?;
        Ok(zed::Command {
            command: python,
            args: vec![script],
            env: Default::default(),
        })
    }
}

zed::register_extension!(LxExtension);
