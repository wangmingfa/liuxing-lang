//! 缓存目录容量上限与按 mtime 的最旧优先淘汰。
//!
//! `check` / `codegen` / `build` / `frontend` 四类缓存此前只增不删：键包含整份
//! 展开源码、依赖内容与路径，多 worktree / 多 agent 并发编译会不断产生新键，
//! 旧条目永久留在 `target/` 下（本机实测累积到 7.5 GB）。
//!
//! 本模块在每次缓存写入后调用 `maybe_prune`：超过目录上限时按 mtime 升序
//! （最旧优先）删除，同 mtime 按文件名排序保证确定性；跳过当前刚写入的
//! `protect` 文件与 `.tmp` 临时文件，避免删掉本次产物或打断并发写入。
//! 并发保护采用文件锁租约（而非时间窗）：整个 `build()` 期间持 `.gc.lock` 的
//! shared 锁，淘汰前尝试 exclusive `try_lock`；只要还有进程在构建，就跳过
//! 本次淘汰，从而精确避免删掉别的进程正在使用的 `.o`，无需等待保护期。
//! 进程内按目录节流（默认 5 秒），高频 put 不会每次全目录扫描。
//!
//! 环境变量（见 `USAGE` 与 `docs/tutorial/24.build.md`）：
//! - `LX_CACHE_GC=0` 关闭淘汰，恢复旧的只增不删行为
//! - `LX_CACHE_MAX_BYTES` 覆盖各目录默认字节上限（对所有缓存目录生效）
//! - `LX_CACHE_MAX_FILES` 覆盖各目录默认文件数上限
//! - `LX_CACHE_GC_MIN_AGE` 可淘汰条目的最小年龄（秒，默认 0）
//! - `LX_CACHE_GC_STATS=1` 在 stderr 打印每次清理的目录、文件数与释放字节

use fs2::FileExt;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DEFAULT_MAX_BYTES_CHECK: u64 = 64 * 1024 * 1024;
pub const DEFAULT_MAX_BYTES_CODEGEN: u64 = 512 * 1024 * 1024;
pub const DEFAULT_MAX_BYTES_BUILD: u64 = 256 * 1024 * 1024;
pub const DEFAULT_MAX_BYTES_FRONTEND_PARSE: u64 = 192 * 1024 * 1024;
pub const DEFAULT_MAX_BYTES_FRONTEND: u64 = 192 * 1024 * 1024;
pub const DEFAULT_MAX_FILES: usize = 4000;

const GC_INTERVAL: Duration = Duration::from_millis(5000);
const LOCK_FILE: &str = ".gc.lock";
/// 默认无时间保护期：并发安全由 `.gc.lock` 文件锁租约保证。
const DEFAULT_MIN_AGE_SECS: u64 = 0;

/// 与 `BuildCache::new()` 一致的构建缓存目录。
pub fn build_cache_dir() -> PathBuf {
    std::env::var("LX_BUILD_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().and_then(|d| d.parent()).map(|d| d.to_path_buf()))
                .unwrap_or_else(|| PathBuf::from("target"))
                .join("lx-build-cache")
                .join("v1")
        })
}

fn open_lock(dir: &Path) -> Option<fs::File> {
    fs::create_dir_all(dir).ok()?;
    fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(LOCK_FILE))
        .ok()
}

/// 整个 `build()` 期间持有 shared 锁；GC 的 exclusive `try_lock` 在此期间必然
/// 失败，因此不会删掉本进程或其他进程正在使用的 `.o`。
pub fn lock_shared_build() -> Option<fs::File> {
    let file = open_lock(&build_cache_dir())?;
    file.lock_shared().ok()?;
    Some(file)
}

/// 尝试独占锁；有任何构建正在链接时返回 `None`，调用方跳过本轮淘汰。
fn try_exclusive(dir: &Path) -> Option<fs::File> {
    let file = open_lock(dir)?;
    file.try_lock_exclusive().ok()?;
    Some(file)
}

/// 构建收尾时补跑一次 build 目录淘汰（此时本进程已结束全部链接）。
pub fn prune_after_build() {
    if !gc_enabled() {
        return;
    }
    let dir = build_cache_dir();
    let Some(_lock) = try_exclusive(&dir) else {
        return;
    };
    let max_bytes = env_u64("LX_CACHE_MAX_BYTES").unwrap_or(DEFAULT_MAX_BYTES_BUILD);
    let max_files = env_usize("LX_CACHE_MAX_FILES").unwrap_or(DEFAULT_MAX_FILES);
    let min_age =
        Duration::from_secs(env_u64("LX_CACHE_GC_MIN_AGE").unwrap_or(DEFAULT_MIN_AGE_SECS));
    let (removed, freed) = prune(&dir, max_bytes, max_files, None, min_age);
    if removed > 0 && env_off("LX_CACHE_GC_STATS", false) {
        eprintln!(
            "cache-gc: {} removed {} files, freed {} bytes",
            dir.display(),
            removed,
            freed
        );
    }
}

fn last_gc_map() -> &'static Mutex<HashMap<PathBuf, SystemTime>> {
    static MAP: OnceLock<Mutex<HashMap<PathBuf, SystemTime>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn env_off(name: &str, default: bool) -> bool {
    std::env::var(name)
        .map(|v| !matches!(v.trim(), "" | "0" | "false" | "FALSE" | "no"))
        .unwrap_or(default)
}

/// `LX_CACHE_GC=0` 关闭；默认开启。
pub fn gc_enabled() -> bool {
    env_off("LX_CACHE_GC", true)
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok())
}

fn env_usize(name: &str) -> Option<usize> {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok())
}

/// 写入缓存后调用；按目录节流，避免高频 put 反复扫描。
pub fn maybe_prune(dir: &Path, default_max_bytes: u64, protect: Option<&str>) {
    if !gc_enabled() {
        return;
    }
    let now = SystemTime::now();
    {
        let mut map = last_gc_map().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(last) = map.get(dir)
            && now.duration_since(*last).unwrap_or_default() < GC_INTERVAL
        {
            return;
        }
        map.insert(dir.to_path_buf(), now);
    }
    // 有并发构建正在链接时跳过本轮淘汰，避免误删正在使用的 `.o`。
    let Some(_lock) = try_exclusive(dir) else {
        return;
    };
    let max_bytes = env_u64("LX_CACHE_MAX_BYTES").unwrap_or(default_max_bytes);
    let max_files = env_usize("LX_CACHE_MAX_FILES").unwrap_or(DEFAULT_MAX_FILES);
    let min_age =
        Duration::from_secs(env_u64("LX_CACHE_GC_MIN_AGE").unwrap_or(DEFAULT_MIN_AGE_SECS));
    let (removed, freed) = prune(dir, max_bytes, max_files, protect, min_age);
    if removed > 0 && env_off("LX_CACHE_GC_STATS", false) {
        eprintln!(
            "cache-gc: {} removed {} files, freed {} bytes",
            dir.display(),
            removed,
            freed
        );
    }
}

/// 立即按上限清理一个目录，返回（删除文件数，释放字节数）。
/// 只删除 mtime 早于 `min_age` 的条目；全部文件计入总量统计。
/// 供 `maybe_prune` 与单元测试直接调用。
pub fn prune(
    dir: &Path,
    max_bytes: u64,
    max_files: usize,
    protect: Option<&str>,
    min_age: Duration,
) -> (usize, u64) {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return (0, 0),
    };
    let cutoff = SystemTime::now()
        .checked_sub(min_age)
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    let mut all: Vec<(Duration, String, u64, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with(".tmp") || name == LOCK_FILE {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .unwrap_or_default();
        all.push((mtime, name, meta.len(), entry.path()));
    }
    let mut total_bytes: u64 = all.iter().map(|x| x.2).sum();
    let mut total_files = all.len();
    if total_bytes <= max_bytes && total_files <= max_files {
        return (0, 0);
    }
    // 最旧优先；同 mtime 按文件名排序，避免并发下顺序抖动。
    all.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut removed = 0usize;
    let mut freed = 0u64;
    for (mtime, name, len, path) in all {
        if total_bytes <= max_bytes && total_files <= max_files {
            break;
        }
        if mtime > cutoff || protect == Some(name.as_str()) {
            continue;
        }
        if fs::remove_file(&path).is_ok() {
            total_bytes = total_bytes.saturating_sub(len);
            total_files -= 1;
            removed += 1;
            freed += len;
        }
    }
    (removed, freed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "lx-cachegc-test-{}-{}-{}",
            tag,
            std::process::id(),
            {
                static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            }
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_file(dir: &Path, name: &str, size: usize, age_secs: u64) {
        let path = dir.join(name);
        let mut f = fs::File::create(&path).unwrap();
        f.write_all(&vec![b'x'; size]).unwrap();
        f.flush().unwrap();
        let mtime = SystemTime::now() - Duration::from_secs(age_secs);
        f.set_modified(mtime).unwrap();
        drop(f);
    }

    #[test]
    fn prune_removes_oldest_by_mtime() {
        let d = temp_dir("mtime");
        write_file(&d, "old.bin", 100, 300);
        write_file(&d, "mid.bin", 100, 200);
        write_file(&d, "new.bin", 100, 10);
        let (removed, freed) = prune(&d, 200, 100, None, Duration::ZERO);
        assert_eq!(removed, 1);
        assert_eq!(freed, 100);
        assert!(!d.join("old.bin").exists());
        assert!(d.join("mid.bin").exists());
        assert!(d.join("new.bin").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn prune_respects_max_files_and_protect() {
        let d = temp_dir("files");
        write_file(&d, "a.bin", 10, 300);
        write_file(&d, "b.bin", 10, 200);
        write_file(&d, "c.bin", 10, 100);
        let (removed, _) = prune(&d, 1000, 2, Some("c.bin"), Duration::ZERO);
        assert_eq!(removed, 1);
        assert!(!d.join("a.bin").exists());
        assert!(d.join("b.bin").exists());
        assert!(d.join("c.bin").exists());
        // 保护文件即使超过全部上限也不会被删。
        let (removed, _) = prune(&d, 1, 0, Some("c.bin"), Duration::ZERO);
        assert_eq!(removed, 1);
        assert!(d.join("c.bin").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn prune_respects_min_age() {
        let d = temp_dir("age");
        write_file(&d, "old.bin", 100, 1200);
        write_file(&d, "fresh.bin", 100, 10);
        let (removed, _) = prune(&d, 100, 100, None, Duration::from_secs(900));
        assert_eq!(removed, 1);
        assert!(!d.join("old.bin").exists());
        assert!(d.join("fresh.bin").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn prune_noop_when_under_limits_and_skips_tmp() {
        let d = temp_dir("noop");
        write_file(&d, "a.bin", 50, 10);
        write_file(&d, "a.123.tmp", 1000, 900);
        let (removed, freed) = prune(&d, 100, 10, None, Duration::ZERO);
        assert_eq!((removed, freed), (0, 0));
        assert!(d.join("a.bin").exists());
        assert!(d.join("a.123.tmp").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn prune_ignores_directories() {
        let d = temp_dir("dirs");
        fs::create_dir_all(d.join("subdir")).unwrap();
        write_file(&d.join("subdir"), "nested.bin", 100, 900);
        let (removed, _) = prune(&d, 0, 0, None, Duration::ZERO);
        assert_eq!(removed, 0);
        assert!(d.join("subdir/nested.bin").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn prune_skips_gc_lock_file() {
        let d = temp_dir("lockskip");
        write_file(&d, "a.bin", 100, 900);
        write_file(&d, LOCK_FILE, 100, 900);
        let (removed, _) = prune(&d, 0, 0, None, Duration::ZERO);
        assert_eq!(removed, 1);
        assert!(!d.join("a.bin").exists());
        assert!(d.join(LOCK_FILE).exists());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn exclusive_lock_blocked_by_shared_lease() {
        let d = temp_dir("lease");
        let path = d.join(LOCK_FILE);
        let shared = fs::File::create(&path).unwrap();
        shared.lock_shared().unwrap();
        let exclusive = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        assert!(exclusive.try_lock_exclusive().is_err());
        drop(shared);
        assert!(exclusive.try_lock_exclusive().is_ok());
        fs::remove_dir_all(&d).unwrap();
    }
}
