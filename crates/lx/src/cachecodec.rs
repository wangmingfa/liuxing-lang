//! 缓存编解码：落盘压缩、内容寻址单元池与缓存键路径归一化。
//!
//! 旧版缓存头为 `8 字节 magic + 16 字节 key + 明文 payload`。压缩版把 magic 的
//! 第 6 字节改成 `Z`（如 `LXCGEN01` -> `LXCGEZ01`），payload 改为 zlib 流；
//! 读取时同时接受两种魔数，旧缓存无需迁移即可命中，新写入一律压缩。
//!
//! `--split` 的缓存进一步拆为「小索引 + 内容寻址单元池」：运行库三段与每个
//! 编译单元的 C 文本按 128 位内容哈希只存一份，多个键（改一行、换 worktree）共享
//! 未变化部分，避免每次编译重复落一份约 12 MB 的全量 C。
//!
//! 非 split 的整段 codegen 缓存（`*.bin`）自 `LXCGEN03`/`LXCGEZ03` 起改为
//! 「压缩分块索引 + 内容定义分块（CDC）共享池」：原 C 按内容边界切成平均
//! 32 KiB 的块，每块按 128 位内容哈希只存一份压缩副本（`chunks/<xx>/<hash>.c`）。
//! 不同程序的 C 文本绝大部分是相同的运行库与 core 模块，改一行只影响局部块，
//! 整份 `.bin` 不再每个键各存一份约 0.5 MB 的压缩 C。旧版 `LXCGEN01`/`LXCGEZ01`
//! 整份格式仍可读；首次写入新格式时顺带清掉旧整份 `.bin`，避免它们继续占满上限。

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 缓存头长度：magic(8) + key(16)。
pub const HEADER_LEN: usize = 24;

pub const MAGIC_CODEGEN_BIN: &[u8; 8] = b"LXCGEN01";
pub const MAGIC_CODEGEN_BIN_Z: &[u8; 8] = b"LXCGEZ01";
pub const MAGIC_CODEGEN_BIN_CDC: &[u8; 8] = b"LXCGEN03";
pub const MAGIC_CODEGEN_BIN_CDC_Z: &[u8; 8] = b"LXCGEZ03";
pub const MAGIC_CODEGEN_SPLIT: &[u8; 8] = b"LXCGEN02";
pub const MAGIC_CODEGEN_SPLIT_Z: &[u8; 8] = b"LXCGEZ02";
pub const MAGIC_PARSE: &[u8; 8] = b"LXFEP002";
pub const MAGIC_PARSE_Z: &[u8; 8] = b"LXFEZ002";
pub const MAGIC_SEMA: &[u8; 8] = b"LXFEC008";
pub const MAGIC_SEMA_Z: &[u8; 8] = b"LXFEZ008";

/// 压缩版本 split 索引的内容标记。
const SPLIT_INDEX_TAG: &[u8; 8] = b"ZSPLIT01";
/// CDC 分块索引的内容标记（`[tag][raw_len u64][count u64][32B hash]*`）。
const CHUNK_INDEX_TAG: &[u8; 8] = b"LXCCHK01";

/// 解码后的 split 索引：(rt_header hash, rt_source hash, prog_header hash, [(unit name, hash)])。
pub type SplitIndex = (String, String, String, Vec<(String, String)>);

/// 单元池默认容量上限（256 MiB）；压缩后单元通常只有原先的 1/7。
pub const DEFAULT_UNIT_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// CDC 分块池默认容量上限（128 MiB）；去重后不同程序共享运行库，通常远小于此值。
pub const DEFAULT_CHUNK_MAX_BYTES: u64 = 128 * 1024 * 1024;

/// 内容定义分块参数：最小 2 KiB、最大 128 KiB、平均 32 KiB。
const CDC_MIN_CHUNK: usize = 2 * 1024;
const CDC_MAX_CHUNK: usize = 128 * 1024;
const CDC_MASK_BITS: u32 = 15;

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

pub fn content_hash_bytes(data: &[u8]) -> String {
    // 128 位内容寻址哈希（双域分离 SipHash）：缓存去重用，不做密码学防篡改。
    // 不用 sha256 是因为 debug 构建下 2.3MB 的 sha256 要 ~98ms，会明显拖慢冷构建；
    // 这里约 1ms。旧索引/ref 里存的是哈希字符串本身，换哈希实现只影响后续去重，
    // 不影响已写入条目的读取（分块与运行库 blob 都按索引里的哈希找文件）。
    // 注意 `DefaultHasher` 算法跨 rustc 版本不保证固定：升级编译器后新写入的
    // 内容会按新哈希另存，旧块/对象只会在无人引用后由清理回收，不影响正确性。
    use std::hash::Hasher;
    let mut a = std::collections::hash_map::DefaultHasher::new();
    a.write(b"lx-cache-a");
    a.write(data);
    let mut b = std::collections::hash_map::DefaultHasher::new();
    b.write(b"lx-cache-b");
    b.write(data);
    format!("{:016x}{:016x}", a.finish(), b.finish())
}

pub fn content_hash(text: &str) -> String {
    content_hash_bytes(text.as_bytes())
}

/// 是否是本模块生成的 32 位小写十六进制内容哈希（同时防止路径穿越）。
pub fn is_hex_hash(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn tmp_seq() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    SEQ.fetch_add(1, Ordering::Relaxed)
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

/// 内容定义分块（CDC）的齿轮表：固定 splitmix64 序列，跨进程/版本稳定，
/// 同一段内容才能始终切出同样的块哈希。不随机构造，避免每次启动行为不同。
fn gear_table() -> &'static [u64; 256] {
    static TABLE: std::sync::OnceLock<[u64; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u64; 256];
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        for slot in t.iter_mut() {
            x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = x;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            *slot = z ^ (z >> 31);
        }
        t
    })
}

/// 滚动哈希到切点判定：再混一次高位，避免 C 文本字符集有限导致低位分布偏斜。
#[inline]
fn cdc_cut(h: u64) -> bool {
    let mixed = (h ^ (h >> 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (mixed >> (64 - CDC_MASK_BITS)) == 0
}

/// 按内容边界把字节切成块（min 2K / avg 32K / max 128K）。切点只取决于局部内容，
/// 前后插入或修改少量字节不会让后面所有块全部变化（整份按固定长度切做不到）。
pub fn cdc_split(data: &[u8]) -> Vec<&[u8]> {
    let gear = gear_table();
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < data.len() {
        let rem = data.len() - start;
        if rem <= CDC_MIN_CHUNK {
            out.push(&data[start..]);
            break;
        }
        let limit = (start + CDC_MAX_CHUNK).min(data.len());
        let mut h = 0u64;
        let mut cut = limit;
        for (i, &b) in data[start..limit].iter().enumerate() {
            h = (h << 1).wrapping_add(gear[b as usize]);
            let len = i + 1;
            if len >= CDC_MIN_CHUNK && cdc_cut(h) {
                cut = start + len;
                break;
            }
        }
        out.push(&data[start..cut]);
        start = cut;
    }
    out
}

/// CDC 分块索引编码：`[tag 8][raw_len u64][count u64][hash 32]*count`。
pub fn encode_chunk_index(raw_len: u64, hashes: &[String]) -> Vec<u8> {
    let mut out = Vec::with_capacity(24 + hashes.len() * 32);
    out.extend_from_slice(CHUNK_INDEX_TAG);
    out.extend_from_slice(&raw_len.to_le_bytes());
    out.extend_from_slice(&(hashes.len() as u64).to_le_bytes());
    for h in hashes {
        out.extend_from_slice(h.as_bytes());
    }
    out
}

/// 解码 CDC 分块索引；校验标签、长度与哈希格式（哈希会拼进缓存文件路径）。
pub fn decode_chunk_index(data: &[u8]) -> Option<(u64, Vec<String>)> {
    if data.len() < 24 || &data[..8] != CHUNK_INDEX_TAG {
        return None;
    }
    let raw_len = u64::from_le_bytes(data[8..16].try_into().ok()?);
    let count = u64::from_le_bytes(data[16..24].try_into().ok()?);
    let count_usize = usize::try_from(count).ok()?;
    let need = count_usize.checked_mul(32)?.checked_add(24)?;
    if data.len() != need {
        return None;
    }
    let mut hashes = Vec::with_capacity(count_usize);
    let mut pos = 24usize;
    for _ in 0..count_usize {
        let h = std::str::from_utf8(&data[pos..pos + 32]).ok()?;
        if !is_hex_hash(h) {
            return None;
        }
        hashes.push(h.to_string());
        pos += 32;
    }
    Some((raw_len, hashes))
}

/// CDC 分块池：按内容哈希把 C 片段压缩存成 `chunks/<hash[..2]>/<hash>.c`。
/// 不同程序的 C 文本共享运行库/core 块，写新键时只落盘变化处的块。
pub struct ChunkStore {
    dir: PathBuf,
}

impl ChunkStore {
    pub fn new(codegen_dir: &Path) -> Self {
        ChunkStore {
            dir: codegen_dir.join("chunks"),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, hash: &str) -> PathBuf {
        self.dir.join(&hash[..2]).join(format!("{hash}.c"))
    }

    /// 写入一个块，返回其内容哈希；同内容已存在时不重复写。
    pub fn put(&self, data: &[u8]) -> Option<String> {
        let hash = content_hash_bytes(data);
        let dst = self.path(&hash);
        if dst.is_file() {
            return Some(hash);
        }
        let parent = dst.parent()?;
        fs::create_dir_all(parent).ok()?;
        let compressed = compress_zlib(data)?;
        let tmp = parent.join(format!("{hash}.{}.{}.tmp", std::process::id(), tmp_seq()));
        if fs::write(&tmp, &compressed).is_err() {
            let _ = fs::remove_file(&tmp);
            return None;
        }
        if !dst.exists() && fs::rename(&tmp, &dst).is_ok() {
            return Some(hash);
        }
        let _ = fs::remove_file(&tmp);
        dst.is_file().then_some(hash)
    }

    pub fn get(&self, hash: &str) -> Option<Vec<u8>> {
        if !is_hex_hash(hash) {
            return None;
        }
        let compressed = fs::read(self.path(hash)).ok()?;
        decompress_zlib(&compressed)
    }

    /// 切块并写入全部块，返回按顺序排列的块哈希。
    pub fn put_all(&self, data: &[u8]) -> Option<Vec<String>> {
        let mut hashes = Vec::new();
        for chunk in cdc_split(data) {
            hashes.push(self.put(chunk)?);
        }
        Some(hashes)
    }

    /// 按哈希顺序读回并拼接，长度必须与写入时一致。
    pub fn get_all(&self, hashes: &[String], raw_len: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(raw_len);
        for h in hashes {
            let chunk = self.get(h)?;
            out.extend_from_slice(&chunk);
            if out.len() > raw_len {
                return None;
            }
        }
        if out.len() != raw_len {
            return None;
        }
        Some(out)
    }

    /// 定期按引用保护 + 容量上限清理分块池：只删没有 `.bin` 索引引用的最旧块。
    pub fn maybe_prune(&self, codegen_dir: &Path) {
        const INTERVAL: Duration = Duration::from_secs(30);
        static LAST: std::sync::OnceLock<
            std::sync::Mutex<std::collections::HashMap<PathBuf, SystemTime>>,
        > = std::sync::OnceLock::new();
        let now = SystemTime::now();
        {
            let map = LAST.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
            let mut map = map.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = map.get(&self.dir)
                && now.duration_since(*t).unwrap_or_default() < INTERVAL
            {
                return;
            }
            map.insert(self.dir.clone(), now);
        }
        let max_bytes = std::env::var("LX_CACHE_CHUNK_MAX_BYTES")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(DEFAULT_CHUNK_MAX_BYTES);
        self.prune_to(codegen_dir, max_bytes);
    }

    /// 立即按上限清理分块池；返回（删除块数，释放字节数）。测试可直接调。
    pub fn prune_to(&self, codegen_dir: &Path, max_bytes: u64) -> (usize, u64) {
        let mut referenced = HashSet::new();
        if let Ok(entries) = fs::read_dir(codegen_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.ends_with(".bin") {
                    continue;
                }
                let Ok(raw) = fs::read(entry.path()) else {
                    continue;
                };
                if raw.len() < HEADER_LEN {
                    continue;
                }
                let payload = if &raw[..8] == MAGIC_CODEGEN_BIN_CDC_Z {
                    match decompress_zlib(&raw[HEADER_LEN..]) {
                        Some(p) => p,
                        None => continue,
                    }
                } else if &raw[..8] == MAGIC_CODEGEN_BIN_CDC {
                    raw[HEADER_LEN..].to_vec()
                } else {
                    continue;
                };
                if let Some((_, hashes)) = decode_chunk_index(&payload) {
                    referenced.extend(hashes);
                }
            }
        }
        let Ok(shards) = fs::read_dir(&self.dir) else {
            return (0, 0);
        };
        let mut items: Vec<(SystemTime, u64, String, PathBuf)> = Vec::new();
        let mut total = 0u64;
        for shard in shards.flatten() {
            let Ok(meta) = shard.metadata() else { continue };
            if !meta.is_dir() {
                continue;
            }
            let Ok(files) = fs::read_dir(shard.path()) else {
                continue;
            };
            for f in files.flatten() {
                let name = f.file_name().to_string_lossy().to_string();
                let Some(hash) = name.strip_suffix(".c") else {
                    continue;
                };
                if !is_hex_hash(hash) {
                    continue;
                }
                let Ok(meta) = f.metadata() else { continue };
                if !meta.is_file() {
                    continue;
                }
                total += meta.len();
                items.push((
                    meta.modified().unwrap_or(UNIX_EPOCH),
                    meta.len(),
                    hash.to_string(),
                    f.path(),
                ));
            }
        }
        if total <= max_bytes {
            return (0, 0);
        }
        items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
        let mut removed = 0usize;
        let mut freed = 0u64;
        for (_, len, hash, path) in items {
            if total <= max_bytes {
                break;
            }
            if referenced.contains(&hash) {
                continue;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
                removed += 1;
                freed += len;
            }
        }
        (removed, freed)
    }
}

/// 内容寻址单元池：按 128 位内容哈希存每份 C 文本（压缩），跨键共享公共运行时与未改单元。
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
    pub fn encode_index_hashes(
        rt_header_hash: &str,
        rt_source_hash: &str,
        prog_header_hash: &str,
        units: &[(String, String)],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(SPLIT_INDEX_TAG);
        out.extend_from_slice(rt_header_hash.as_bytes());
        out.extend_from_slice(rt_source_hash.as_bytes());
        out.extend_from_slice(prog_header_hash.as_bytes());
        out.extend_from_slice(&(units.len() as u64).to_le_bytes());
        for (name, hash) in units {
            out.extend_from_slice(&(name.len() as u64).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(hash.as_bytes());
        }
        out
    }

    /// 按文本内容现场计算哈希再序列化（测试/单次调用方便入口）。
    #[cfg(test)]
    pub fn encode_index(
        rt_header: &str,
        rt_source: &str,
        prog_header: &str,
        units: &[(String, String)],
    ) -> Vec<u8> {
        let relabel = |pairs: &[(String, String)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(name, src)| (name.clone(), content_hash(src)))
                .collect()
        };
        Self::encode_index_hashes(
            &content_hash(rt_header),
            &content_hash(rt_source),
            &content_hash(prog_header),
            &relabel(units),
        )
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
    fn cdc_split_deterministic_and_local() {
        let mut data = Vec::new();
        for i in 0..4000u32 {
            data.extend_from_slice(
                format!("static int helper_{i}(int x) {{ return x + {i}; }}\n").as_bytes(),
            );
        }
        let a = cdc_split(&data);
        assert!(a.len() > 2, "应切出多块，实际 {}", a.len());
        assert_eq!(a.concat(), data, "拼回必须逐字节一致");
        let b = cdc_split(&data);
        assert_eq!(
            a.iter().map(|c| content_hash_bytes(c)).collect::<Vec<_>>(),
            b.iter().map(|c| content_hash_bytes(c)).collect::<Vec<_>>(),
            "同输入分块必须确定"
        );

        // 局部插入/修改不应让全部块失效：大部分块哈希仍能复用
        let mut ins = b"// an unrelated inserted comment line\n".to_vec();
        ins.extend_from_slice(&data);
        let orig: HashSet<String> = a.iter().map(|c| content_hash_bytes(c)).collect();
        let ins_set: HashSet<String> = cdc_split(&ins)
            .iter()
            .map(|c| content_hash_bytes(c))
            .collect();
        let shared_ins = orig.intersection(&ins_set).count();
        assert!(
            shared_ins * 2 >= orig.len(),
            "前置插入后应共享多数块：{shared_ins}/{}",
            orig.len()
        );
        let mut edited = data.clone();
        let mid = edited.len() / 2;
        for byte in &mut edited[mid..mid + 64] {
            *byte = b'X';
        }
        let ed_set: HashSet<String> = cdc_split(&edited)
            .iter()
            .map(|c| content_hash_bytes(c))
            .collect();
        let shared_edit = orig.intersection(&ed_set).count();
        assert!(
            shared_edit * 2 >= orig.len(),
            "改中部一段后应共享多数块：{shared_edit}/{}",
            orig.len()
        );
    }

    #[test]
    fn chunk_index_roundtrip_and_rejects_bad_input() {
        let hashes = vec![
            content_hash("one"),
            content_hash("two"),
            content_hash("three"),
        ];
        let data = encode_chunk_index(12345, &hashes);
        let (len, got) = decode_chunk_index(&data).unwrap();
        assert_eq!(len, 12345);
        assert_eq!(got, hashes);
        // 截断 / 尾部多余 / 非十六进制哈希都要拒绝
        assert!(decode_chunk_index(&data[..data.len() - 1]).is_none());
        let mut extra = data.clone();
        extra.push(0);
        assert!(decode_chunk_index(&extra).is_none());
        let mut bad = data.clone();
        bad[24] = b'g';
        assert!(decode_chunk_index(&bad).is_none());
        let mut traversal = bad;
        traversal[24..56].copy_from_slice(b"../0123456789abcdef0123456789abc");
        assert!(decode_chunk_index(&traversal).is_none());
    }

    #[test]
    fn chunk_store_dedup_roundtrip_and_prune_references() {
        let d = std::env::temp_dir().join(format!("lx-chunks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let store = ChunkStore::new(&d);
        // 足够长以切出多块，内容可压缩
        let raw: String = (0..4000).map(|i| format!("int v{i} = {i};\n")).collect();
        let hashes = store.put_all(raw.as_bytes()).unwrap();
        assert!(hashes.len() > 1);
        let back = store.get_all(&hashes, raw.len()).unwrap();
        assert_eq!(back, raw.as_bytes());
        // 同内容重复 put 不新增文件
        let before = hashes.len();
        let again = store.put_all(raw.as_bytes()).unwrap();
        assert_eq!(again, hashes);
        // 少一块则重组失败
        assert!(store.get_all(&hashes[..before - 1], raw.len()).is_none());

        // 引用保护：被 .bin 索引引用的块不被清理，未引用块被删
        let orphan = store.put(b"orphan chunk payload").unwrap();
        let idx = encode_chunk_index(raw.len() as u64, &hashes);
        let bin = d.join("key.bin");
        let tmp = d.join("key.tmp");
        assert!(write_payload(
            &bin,
            &tmp,
            MAGIC_CODEGEN_BIN_CDC_Z,
            "0123456789abcdef",
            &idx
        ));
        let (removed, freed) = store.prune_to(&d, 0);
        assert_eq!(removed, 1, "只能删未引用的 orphan 块");
        assert!(freed > 0);
        for h in &hashes {
            assert!(store.get(h).is_some(), "被索引引用的块不能被删");
        }
        assert!(store.get(&orphan).is_none());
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
