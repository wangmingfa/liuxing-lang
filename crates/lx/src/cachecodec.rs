//! 缓存编解码：落盘压缩、内容寻址单元池与缓存键路径归一化。
//!
//! 旧版缓存头为 `8 字节 magic + 16 字节 key + 明文 payload`。压缩版把 magic 的
//! 第 6 字节改成 `Z`（如 `LXCGEN01` -> `LXCGEZ01`），payload 改为 zlib 流；
//! 读取时同时接受两种魔数，旧缓存无需迁移即可命中，新写入一律压缩。
//!
//! `--split` 的缓存进一步拆为「小索引 + 内容寻址单元池」：运行库三段与每个
//! 编译单元的 C 文本按 sha256 只存一份，多个键（改一行、换 worktree）共享
//! 未变化部分，避免每次编译重复落一份约 12 MB 的全量 C。

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 缓存头长度：magic(8) + key(16)。
pub const HEADER_LEN: usize = 24;

pub const MAGIC_CODEGEN_BIN: &[u8; 8] = b"LXCGEN01";
pub const MAGIC_CODEGEN_BIN_Z: &[u8; 8] = b"LXCGEZ01";
pub const MAGIC_CODEGEN_SPLIT: &[u8; 8] = b"LXCGEN02";
pub const MAGIC_CODEGEN_SPLIT_Z: &[u8; 8] = b"LXCGEZ02";
pub const MAGIC_PARSE: &[u8; 8] = b"LXFEP002";
pub const MAGIC_PARSE_Z: &[u8; 8] = b"LXFEZ002";
pub const MAGIC_SEMA: &[u8; 8] = b"LXFEC008";
pub const MAGIC_SEMA_Z: &[u8; 8] = b"LXFEZ008";

/// 压缩版本 split 索引的内容标记。
const SPLIT_INDEX_TAG: &[u8; 8] = b"ZSPLIT01";

/// 解码后的 split 索引：(rt_header hash, rt_source hash, prog_header hash, [(unit name, hash)])。
pub type SplitIndex = (String, String, String, Vec<(String, String)>);

/// 单元池默认容量上限（256 MiB）；压缩后单元通常只有原先的 1/7。
pub const DEFAULT_UNIT_MAX_BYTES: u64 = 256 * 1024 * 1024;

/// 缓存落盘的 zlib 压缩级别。
///
/// `Compression::fast()`（level 1）写入最快但体积偏大。整例实测（多模块 `lx build`
/// 冷编译，miniz_oxide 后端）：level 3 把 codegen 缓存从 0.72MB 压到 0.46MB（-36%）、
/// frontend 从 0.77MB 压到 0.63MB（-18%），冷构建只多约 0.1s（~2%）；level 6 仅再
/// 省几个百分点（0.43/0.60MB），冷构建却多 0.45–0.7s（8–12%），不划算。命中解压
/// 耗时基本不变。zlib 流与级别无关，旧 level 1 缓存无需迁移仍可读。
const CACHE_ZLIB_LEVEL: u32 = 3;

pub fn compress_zlib(data: &[u8]) -> Option<Vec<u8>> {
    let mut enc = ZlibEncoder::new(
        Vec::with_capacity(data.len() / 4),
        Compression::new(CACHE_ZLIB_LEVEL),
    );
    enc.write_all(data).ok()?;
    enc.finish().ok()
}

pub fn decompress_zlib(data: &[u8]) -> Option<Vec<u8>> {
    let mut dec = ZlibDecoder::new(data);
    let mut out = Vec::new();
    dec.read_to_end(&mut out).ok()?;
    Some(out)
}

pub fn content_hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(32);
    for b in &digest[..16] {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// 读缓存条目：校验 magic 与 key，按版本解压，返回 payload。
pub fn read_payload(
    path: &Path,
    plain_magic: &[u8; 8],
    z_magic: &[u8; 8],
    key: &str,
) -> Option<Vec<u8>> {
    let data = fs::read(path).ok()?;
    if data.len() < HEADER_LEN || &data[8..24] != key.as_bytes() {
        return None;
    }
    let payload = &data[HEADER_LEN..];
    if &data[..8] == plain_magic {
        return Some(payload.to_vec());
    }
    if &data[..8] == z_magic {
        return decompress_zlib(payload);
    }
    None
}

/// 写压缩缓存条目：先写 tmp，再原子替换 dst（调用方负责后续 GC）。
pub fn write_payload(dst: &Path, tmp: &Path, z_magic: &[u8; 8], key: &str, payload: &[u8]) -> bool {
    let compressed = match compress_zlib(payload) {
        Some(c) => c,
        None => return false,
    };
    let mut buf = Vec::with_capacity(HEADER_LEN + compressed.len());
    buf.extend_from_slice(z_magic);
    buf.extend_from_slice(key.as_bytes());
    buf.extend_from_slice(&compressed);
    if fs::write(tmp, &buf).is_err() {
        return false;
    }
    let _ = fs::remove_file(dst);
    fs::rename(tmp, dst).is_ok()
}

/// 把展开源码里白盒测试段注释 `// # <绝对路径>` 的绝对路径归一化为文件名。
/// 该注释不参与代码生成；去掉 worktree 前缀后，同一份逻辑源码在不同 worktree
/// 可命中同一份 codegen 缓存，不再每次新落一份 12 MB 产物。
pub fn normalize_expanded_src_for_key(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix("// # ") {
            let path = rest.trim_end_matches(['\r', '\n']);
            let name = normalize_cache_key_path(path);
            out.push_str("// # ");
            out.push_str(&name);
            if line.ends_with('\n') {
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    out
}

/// 依赖路径归一化：只保留末尾文件名。文件内容本身已单独喂进哈希，
/// 因此不同 worktree 的同名文件不会串味，而路径前缀变化不再产生新键。
pub fn normalize_cache_key_path(path: &str) -> String {
    let p = path.replace('\\', "/");
    p.rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(&p)
        .to_string()
}

/// 内容寻址单元池：按 sha256 存每份 C 文本（压缩），跨键共享公共运行时与未改单元。
pub struct UnitStore {
    dir: PathBuf,
    last_prune: std::sync::Mutex<Option<SystemTime>>,
}

impl UnitStore {
    pub fn new(codegen_dir: &Path) -> Self {
        UnitStore {
            dir: codegen_dir.join("units"),
            last_prune: std::sync::Mutex::new(None),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, hash: &str) -> PathBuf {
        self.dir.join(format!("{hash}.u"))
    }

    /// 写入单元；同内容已存在时不重复写。
    pub fn put(&self, text: &str, hash: &str) -> bool {
        let dst = self.path(hash);
        if dst.is_file() {
            return true;
        }
        if fs::create_dir_all(&self.dir).is_err() {
            return false;
        }
        let compressed = match compress_zlib(text.as_bytes()) {
            Some(c) => c,
            None => return false,
        };
        let tmp = self.dir.join(format!("{hash}.{}.tmp", std::process::id()));
        if fs::write(&tmp, &compressed).is_err() {
            return false;
        }
        if !dst.exists() && fs::rename(&tmp, &dst).is_ok() {
            return true;
        }
        let _ = fs::remove_file(&tmp);
        dst.is_file()
    }

    pub fn get(&self, hash: &str) -> Option<String> {
        let compressed = fs::read(self.path(hash)).ok()?;
        let raw = decompress_zlib(&compressed)?;
        String::from_utf8(raw).ok()
    }

    /// 序列化 split 索引：三段公共部分的 hash + 单元 (name, hash) 列表。
    pub fn encode_index(
        rt_header: &str,
        rt_source: &str,
        prog_header: &str,
        units: &[(String, String)],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(SPLIT_INDEX_TAG);
        out.extend_from_slice(content_hash(rt_header).as_bytes());
        out.extend_from_slice(content_hash(rt_source).as_bytes());
        out.extend_from_slice(content_hash(prog_header).as_bytes());
        out.extend_from_slice(&(units.len() as u64).to_le_bytes());
        for (name, src) in units {
            out.extend_from_slice(&(name.len() as u64).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(content_hash(src).as_bytes());
        }
        out
    }

    pub fn decode_index(data: &[u8]) -> Option<SplitIndex> {
        if data.len() < 8 || &data[..8] != SPLIT_INDEX_TAG {
            return None;
        }
        let mut pos = 8;
        let take_hash = |data: &[u8], pos: &mut usize| -> Option<String> {
            let s = std::str::from_utf8(data.get(*pos..*pos + 32)?)
                .ok()?
                .to_string();
            *pos += 32;
            Some(s)
        };
        let rt_header = take_hash(data, &mut pos)?;
        let rt_source = take_hash(data, &mut pos)?;
        let prog_header = take_hash(data, &mut pos)?;
        let count = get_u64(data, &mut pos)? as usize;
        let mut units = Vec::with_capacity(count.min(1 << 16));
        for _ in 0..count {
            let n = get_u64(data, &mut pos)? as usize;
            let name = std::str::from_utf8(data.get(pos..pos + n)?)
                .ok()?
                .to_string();
            pos += n;
            let hash = take_hash(data, &mut pos)?;
            units.push((name, hash));
        }
        if pos != data.len() {
            return None;
        }
        Some((rt_header, rt_source, prog_header, units))
    }

    /// 定期按引用保护 + 容量上限清理单元池：只删没有索引引用的最旧单元。
    pub fn maybe_prune(&self, codegen_dir: &Path) {
        const INTERVAL: Duration = Duration::from_secs(30);
        let now = SystemTime::now();
        {
            let mut last = self.last_prune.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = *last
                && now.duration_since(t).unwrap_or_default() < INTERVAL
            {
                return;
            }
            *last = Some(now);
        }
        let max_bytes = std::env::var("LX_CACHE_UNIT_MAX_BYTES")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(DEFAULT_UNIT_MAX_BYTES);
        let mut referenced = HashSet::new();
        if let Ok(entries) = fs::read_dir(codegen_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.ends_with(".split") {
                    continue;
                }
                let Some(data) = read_payload(
                    &entry.path(),
                    MAGIC_CODEGEN_SPLIT,
                    MAGIC_CODEGEN_SPLIT_Z,
                    name.trim_end_matches(".split"),
                ) else {
                    continue;
                };
                if let Some((rh, rs, ph, units)) = Self::decode_index(&data) {
                    referenced.insert(rh);
                    referenced.insert(rs);
                    referenced.insert(ph);
                    for (_, h) in units {
                        referenced.insert(h);
                    }
                }
            }
        }
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut items: Vec<(SystemTime, u64, String, PathBuf)> = Vec::new();
        let mut total = 0u64;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".u") {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            total += meta.len();
            items.push((
                meta.modified().unwrap_or(UNIX_EPOCH),
                meta.len(),
                name,
                entry.path(),
            ));
        }
        if total <= max_bytes {
            return;
        }
        items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
        for (_, len, name, path) in items {
            if total <= max_bytes {
                break;
            }
            let hash = name.trim_end_matches(".u");
            if referenced.contains(hash) {
                continue;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
            }
        }
    }
}

fn get_u64(data: &[u8], pos: &mut usize) -> Option<u64> {
    let v = u64::from_le_bytes(data.get(*pos..*pos + 8)?.try_into().ok()?);
    *pos += 8;
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compress_roundtrip_and_magic_compat() {
        let text = "int main(void) { /* repeated runtime */ return 0; }\n".repeat(1000);
        let d = std::env::temp_dir().join(format!("lx-codec-{}.bin", std::process::id()));
        let tmp = d.with_extension("tmp");
        assert!(write_payload(
            &d,
            &tmp,
            MAGIC_CODEGEN_BIN_Z,
            "0123456789abcdef",
            text.as_bytes()
        ));
        let got = read_payload(
            &d,
            MAGIC_CODEGEN_BIN,
            MAGIC_CODEGEN_BIN_Z,
            "0123456789abcdef",
        )
        .unwrap();
        assert_eq!(got, text.as_bytes());
        let raw = fs::read(&d).unwrap();
        assert_eq!(&raw[..8], MAGIC_CODEGEN_BIN_Z);
        assert!(raw.len() < text.len() / 4);
        // 旧格式明文也能读
        let mut legacy = MAGIC_CODEGEN_BIN.to_vec();
        legacy.extend_from_slice(b"0123456789abcdef");
        legacy.extend_from_slice(b"old");
        fs::write(&d, &legacy).unwrap();
        assert_eq!(
            read_payload(
                &d,
                MAGIC_CODEGEN_BIN,
                MAGIC_CODEGEN_BIN_Z,
                "0123456789abcdef"
            )
            .unwrap(),
            b"old"
        );
        // key 不匹配必须拒绝
        assert!(
            read_payload(
                &d,
                MAGIC_CODEGEN_BIN,
                MAGIC_CODEGEN_BIN_Z,
                "ffffffffffffffff"
            )
            .is_none()
        );
        fs::remove_file(&d).unwrap();
    }

    #[test]
    fn unit_store_dedup_and_index() {
        let d = std::env::temp_dir().join(format!("lx-units-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let store = UnitStore::new(&d);
        let rt = "runtime".repeat(100);
        let u1 = "unit one".to_string();
        let h_rt = content_hash(&rt);
        let h1 = content_hash(&u1);
        assert!(store.put(&rt, &h_rt));
        assert!(store.put(&u1, &h1));
        assert_eq!(store.get(&h_rt).unwrap(), rt);
        let idx = UnitStore::encode_index(&rt, &rt, &rt, &[("m1".into(), u1.clone())]);
        let (rh, rs, ph, units) = UnitStore::decode_index(&idx).unwrap();
        assert_eq!(
            (rh.as_str(), rs.as_str(), ph.as_str()),
            (h_rt.as_str(), h_rt.as_str(), h_rt.as_str())
        );
        assert_eq!(units, vec![("m1".to_string(), h1.clone())]);
        // 相同内容再次写入不新增文件
        let before = fs::read_dir(store.dir()).unwrap().count();
        assert!(store.put(&u1, &h1));
        assert_eq!(fs::read_dir(store.dir()).unwrap().count(), before);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn normalize_key_paths() {
        assert_eq!(
            normalize_cache_key_path("/Volumes/Data/Projects/a/packages/linc/main.lx"),
            "main.lx"
        );
        assert_eq!(
            normalize_expanded_src_for_key("fn main() {}\n// # /tmp/wt1/lib/a.lx\nlet x = 1\n"),
            "fn main() {}\n// # a.lx\nlet x = 1\n"
        );
    }
}
