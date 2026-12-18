//! git 仓库依赖：镜像缓存、ref 解析、按 commit 物化工作树。
//!
//! 缓存布局见 `docs/design/流星语言包管理git依赖设计-v1.md`：
//!
//! ```text
//! <cache_root>/<url_hash>/
//!   repo.git/          # git clone --mirror 的镜像仓库
//!   src/<commit>/      # 该 commit 的只读工作树
//!   ready/<commit>     # checkout 完成标记（有标记才直接复用，不调用 git）
//!   .lock              # 同一 URL 的并发解析互斥锁
//! ```

use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::manifest::GitSpec;

/// 缓存根目录：`LX_GIT_CACHE_DIR` > `$XDG_CACHE_HOME/lx/git` > `$HOME/.cache/lx/git`
/// （Windows 用 `%USERPROFILE%`）> `<temp>/lx-git-cache`。
pub fn cache_root() -> String {
    if let Ok(d) = std::env::var("LX_GIT_CACHE_DIR")
        && !d.trim().is_empty()
    {
        return crate::paths::normalize(&d);
    }
    if let Ok(d) = std::env::var("XDG_CACHE_HOME")
        && !d.trim().is_empty()
    {
        return crate::paths::join(&crate::paths::normalize(&d), "lx/git");
    }
    let home = std::env::var("HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("USERPROFILE")
                .ok()
                .filter(|s| !s.trim().is_empty())
        });
    if let Some(h) = home {
        return crate::paths::join(&crate::paths::normalize(&h), ".cache/lx/git");
    }
    let tmp = std::env::temp_dir().to_string_lossy().to_string();
    crate::paths::join(&tmp, "lx-git-cache")
}

fn url_hash(url: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn git_bin() -> String {
    std::env::var("LX_GIT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "git".to_string())
}

/// 把 git 的 stderr/stdout 压成一行，避免诊断刷屏。
fn summarize(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let joined = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    if joined.chars().count() > 500 {
        let mut s: String = joined.chars().take(500).collect();
        s.push('…');
        s
    } else {
        joined
    }
}

fn run_git(args: &[String], cwd: Option<&str>) -> Result<String, String> {
    let bin = git_bin();
    let mut cmd = Command::new(&bin);
    cmd.args(args);
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    let out = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!(
                "无法执行 `{bin}`：找不到 git（请安装 git 并加入 PATH，或用环境变量 LX_GIT 指定可执行文件）"
            )
        } else {
            format!("无法执行 `{bin}`：{e}")
        }
    })?;
    if !out.status.success() {
        let detail = summarize(&out.stderr);
        let detail = if detail.is_empty() {
            summarize(&out.stdout)
        } else {
            detail
        };
        let sub = args
            .iter()
            .find(|a| !a.starts_with('-') && !a.contains('='))
            .map(String::as_str)
            .unwrap_or("");
        return Err(format!(
            "git {sub} 失败（退出码 {:?}）：{}",
            out.status.code(),
            if detail.is_empty() {
                "无输出".to_string()
            } else {
                detail
            }
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// 同一 URL 的缓存互斥锁（`create_new` 原子创建；超时/陈旧锁自动清理）。
struct CacheLock {
    path: String,
}

impl CacheLock {
    fn acquire(dir: &str) -> Result<CacheLock, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("无法创建 git 缓存目录 `{dir}`：{e}"))?;
        let path = crate::paths::join(dir, ".lock");
        let start = Instant::now();
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut f) => {
                    let _ = write!(f, "{}", std::process::id());
                    return Ok(CacheLock { path });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = std::fs::metadata(&path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .map(|d| d > Duration::from_secs(600))
                        .unwrap_or(false);
                    if stale {
                        let _ = std::fs::remove_file(&path);
                        continue;
                    }
                    if start.elapsed() > Duration::from_secs(120) {
                        return Err(format!(
                            "等待 git 缓存锁超时：`{path}`（确认没有其它 lx 进程卡住后可删除该文件重试）"
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(format!("无法创建 git 缓存锁 `{path}`：{e}")),
            }
        }
    }
}

impl Drop for CacheLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

struct RepoPaths {
    dir: String,
    repo: String,
    src: String,
    ready: String,
}

fn repo_paths(url: &str) -> RepoPaths {
    let dir = crate::paths::join(&cache_root(), &url_hash(url));
    RepoPaths {
        repo: crate::paths::join(&dir, "repo.git"),
        src: crate::paths::join(&dir, "src"),
        ready: crate::paths::join(&dir, "ready"),
        dir,
    }
}

fn ensure_repo(url: &str, paths: &RepoPaths) -> Result<(), String> {
    if Path::new(&paths.repo).is_dir() {
        return Ok(());
    }
    if Path::new(&paths.repo).exists() {
        let _ = std::fs::remove_dir_all(&paths.repo);
    }
    std::fs::create_dir_all(&paths.dir)
        .map_err(|e| format!("无法创建 git 缓存目录 `{}`：{e}", paths.dir))?;
    let tmp = format!("{}.tmp-{}", paths.repo, std::process::id());
    if Path::new(&tmp).exists() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    let args = vec![
        "clone".to_string(),
        "--mirror".to_string(),
        url.to_string(),
        tmp.clone(),
    ];
    if let Err(e) = run_git(&args, None) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("拉取 git 仓库 `{url}` 失败：{e}"));
    }
    if Path::new(&paths.repo).exists() {
        let _ = std::fs::remove_dir_all(&paths.repo);
    }
    if let Err(e) = std::fs::rename(&tmp, &paths.repo) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("无法就位 git 缓存 `{}`：{e}", paths.repo));
    }
    Ok(())
}

fn fetch_repo(paths: &RepoPaths) -> Result<(), String> {
    let args = vec![
        format!("--git-dir={}", paths.repo),
        "fetch".to_string(),
        "--prune".to_string(),
        "--tags".to_string(),
        "origin".to_string(),
    ];
    run_git(&args, None).map(|_| ())
}

fn rev_parse(paths: &RepoPaths, rev: &str) -> Result<String, String> {
    let args = vec![
        format!("--git-dir={}", paths.repo),
        "rev-parse".to_string(),
        "--verify".to_string(),
        format!("{rev}^{{commit}}"),
    ];
    run_git(&args, None)
}

fn resolve_ref(paths: &RepoPaths, spec: &GitSpec) -> Result<String, String> {
    if let Some(rev) = &spec.rev {
        if let Ok(c) = rev_parse(paths, rev) {
            return Ok(c);
        }
        // 上游可能没把该 commit 挂在任何 ref 下：再按 commit 拉一次
        let args = vec![
            format!("--git-dir={}", paths.repo),
            "fetch".to_string(),
            "origin".to_string(),
            rev.clone(),
        ];
        let _ = run_git(&args, None);
        return rev_parse(paths, rev)
            .map_err(|_| format!("git 仓库 `{}` 里找不到 rev `{rev}`", spec.url));
    }
    if let Some(branch) = &spec.branch {
        return rev_parse(paths, &format!("refs/heads/{branch}"))
            .map_err(|_| format!("git 仓库 `{}` 里找不到分支 `{branch}`", spec.url));
    }
    if let Some(tag) = &spec.tag {
        return rev_parse(paths, &format!("refs/tags/{tag}"))
            .map_err(|_| format!("git 仓库 `{}` 里找不到 tag `{tag}`", spec.url));
    }
    rev_parse(paths, "HEAD").map_err(|_| format!("git 仓库 `{}` 解析默认分支 HEAD 失败", spec.url))
}

/// 解析清单里的 git 依赖并物化 checkout，返回 `(commit, 本地目录)`。
///
/// 先拉取镜像再解析 ref；拉取失败但本地镜像还能解析出目标 ref 时继续（离线兜底）。
pub fn resolve(spec: &GitSpec) -> Result<(String, String), String> {
    let paths = repo_paths(&spec.url);
    let lock = CacheLock::acquire(&paths.dir)?;
    ensure_repo(&spec.url, &paths)?;
    let fetched = fetch_repo(&paths);
    let commit = match resolve_ref(&paths, spec) {
        Ok(c) => c,
        Err(e) => {
            if let Err(fe) = fetched {
                return Err(format!("拉取 git 仓库 `{}` 失败：{fe}", spec.url));
            }
            return Err(e);
        }
    };
    drop(lock);
    let dir = materialize(&spec.url, &commit)?;
    Ok((commit, dir))
}

fn is_hex_commit(s: &str) -> bool {
    (7..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 把某个 commit 物化成缓存里的只读工作树并返回目录。
///
/// 已有完成标记时完全不调用 `git`（离线 / 无 git 也能重复构建）。
pub fn materialize(url: &str, commit: &str) -> Result<String, String> {
    if !is_hex_commit(commit) {
        return Err(format!(
            "lx.lock 里的 commit `{commit}` 不是合法的十六进制提交号"
        ));
    }
    let paths = repo_paths(url);
    let checkout = crate::paths::join(&paths.src, commit);
    let marker = crate::paths::join(&paths.ready, commit);
    if Path::new(&marker).is_file() && Path::new(&checkout).is_dir() {
        return Ok(checkout);
    }
    let _lock = CacheLock::acquire(&paths.dir)?;
    if Path::new(&marker).is_file() && Path::new(&checkout).is_dir() {
        return Ok(checkout);
    }
    ensure_repo(url, &paths)?;
    if rev_parse(&paths, commit).is_err() {
        let fetch_err = fetch_repo(&paths).err();
        if rev_parse(&paths, commit).is_err() {
            let args = vec![
                format!("--git-dir={}", paths.repo),
                "fetch".to_string(),
                "origin".to_string(),
                commit.to_string(),
            ];
            let by_commit = run_git(&args, None);
            if rev_parse(&paths, commit).is_err() {
                let detail = match by_commit.err().or(fetch_err) {
                    Some(e) => format!("（拉取失败：{e}）"),
                    None => String::new(),
                };
                return Err(format!(
                    "git 仓库 `{url}` 的缓存里找不到 commit `{commit}`{detail}"
                ));
            }
        }
    }
    std::fs::create_dir_all(&paths.src)
        .map_err(|e| format!("无法创建 git 缓存目录 `{}`：{e}", paths.src))?;
    std::fs::create_dir_all(&paths.ready)
        .map_err(|e| format!("无法创建 git 缓存目录 `{}`：{e}", paths.ready))?;
    if Path::new(&checkout).exists() {
        let _ = std::fs::remove_dir_all(&checkout);
    }
    let tmp = crate::paths::join(&paths.src, &format!(".tmp-{commit}-{}", std::process::id()));
    if Path::new(&tmp).exists() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    let clone_args = vec![
        "clone".to_string(),
        "--no-checkout".to_string(),
        paths.repo.clone(),
        tmp.clone(),
    ];
    if let Err(e) = run_git(&clone_args, None) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("从缓存检出 `{url}` 失败：{e}"));
    }
    let co_args = vec![
        "-C".to_string(),
        tmp.clone(),
        "checkout".to_string(),
        "--detach".to_string(),
        commit.to_string(),
    ];
    if let Err(e) = run_git(&co_args, None) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("检出 `{url}` 的 commit `{commit}` 失败：{e}"));
    }
    if let Err(e) = std::fs::rename(&tmp, &checkout) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("无法就位 git 依赖目录 `{checkout}`：{e}"));
    }
    std::fs::write(&marker, b"").map_err(|e| format!("无法写 git 缓存标记 `{marker}`：{e}"))?;
    Ok(checkout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_hash_is_stable_and_distinct() {
        assert_eq!(url_hash("https://example.com/a.git").len(), 16);
        assert_eq!(
            url_hash("https://example.com/a.git"),
            url_hash("https://example.com/a.git")
        );
        assert_ne!(
            url_hash("https://example.com/a.git"),
            url_hash("https://example.com/b.git")
        );
    }

    #[test]
    fn hex_commit_validation_rejects_path_traversal() {
        assert!(is_hex_commit("0123456789abcdef0123456789abcdef01234567"));
        assert!(is_hex_commit("abc1234"));
        assert!(!is_hex_commit(""));
        assert!(!is_hex_commit("../../etc/passwd"));
        assert!(!is_hex_commit("xyz1234"));
    }
}
