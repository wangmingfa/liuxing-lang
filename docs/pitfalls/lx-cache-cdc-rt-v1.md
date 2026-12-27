# lx 编译缓存 CDC 分块与运行库去重踩坑记录 v1

## 1. 背景与验收目标

主仓库 `~/.cache/lx` 的编译缓存在 12-27 实测：`codegen` 585 MB（约 1545 文件）、`build` 43 MB、`frontend` 3.2 MB、`check` 228 KB；运行库 `.o` 缓存 `$TMPDIR/lx-rt-cache` 81 个对象 30 MB，按内容统计只有 10 份唯一内容、合计 3.53 MB（同一对象重复 27/25/22 次）。

目标：在不改变生成结果与不牺牲构建速度的前提下，压掉整段 codegen `.bin` 的跨程序重复与运行库 `.o` 的重复，并把运行库缓存纳入统一缓存根和容量上限。

## 2. 测量/复现口径

- 机器：本机 x86_64 macOS 26，debug 构建（`cargo build -p lx --locked`）。
- 对拍样例：`examples/basics/` 30 个 `.lx`，每个执行 `lx build <file> --c <out.c>`，隔离 `LX_CACHE_ROOT=/tmp/lx-cdc-bench2/{old,new}` 并设 `LX_NO_BUILD_CACHE=1`。
- 旧实现二进制：主仓库 `main`（`5196f4ce`）的 `target/debug/lx`；新实现：worktree `perf/lx-cache-cdc-rt` 的 `target/debug/lx`。
- 冷构建：清空隔离缓存根后跑一轮 30 个；热构建：同一缓存根再跑一轮，重复 4 次取稳定值。
- 输出 C 用 `diff` 逐文件比较。

## 3. 现象与证据

- 输出一致：30 份 C 与旧实现逐字节一致。
- 缓存体积：旧 `codegen/v1` 10 MB（38 个整份 `.bin`）；新 `codegen/v1` 4.3 MB（30 个 `LXCGEZ03` 索引共 29,097 B + `chunks/` 548 个压缩块 2.87 MB，块原始文本 23.35 MB）。
- 单文件 2.3 MB 生成 C 的 CDC 切点：相邻两版 C 分别切出 51/50 块，共享 34 块（仅各 17/16 块不同，约 2/3 被复用）；差异点散布在站点表、core 模块等处，但块边界能局部化。
- CDC 参数对比（30 份 C 原始 69.5 MB）：bits=12（min 512 B / max 8 KiB）唯一 raw 15.1 MB（22%）；bits=15（min 2 KiB / max 128 KiB）唯一 raw 23.4 MB（34%）。bits=12 更省空间但块数成倍增加，读取打开文件数也更多，最终取 bits=15。
- 第一版直接用 SHA-256 做块哈希：30 例冷构建比旧实现多约 0.21 s（单份 2.3 MB 的 SHA-256 在 debug 下约 98 ms）；改为双域分离 SipHash（`DefaultHasher` 两次）后哈希耗时约 1 ms。
- 分块读回仍比旧整份慢：30 例热构建 1.67 s vs 旧 1.50 s（+11%），即每程序多约 5.7 ms。拆分耗时发现主要不是磁盘 IO/rename，而是 debug 构建下 `miniz_oxide` 未做优化：`lx` 自身在 `[profile.dev.package.lx]` 是 opt-level 3，但依赖 `miniz_oxide` 仍为 opt-level 0，单份 0.3 MB 缓存解压约 25 ms，且分块把一次整份解压拆成约 18 次小流解压放大了这块开销。

## 4. 根因

1. 非 split codegen 缓存按「整份 C 一个键一份 `.bin`」存储，不同程序共用的运行库与 core 模块被重复压缩落盘。
2. 运行库 `.o` 缓存键含 CC 字符串/flags/target 等，同一对象字节在不同键下重复存储，且目录在系统临时目录，不受统一容量管理。
3. `[profile.dev]` 只给 `lx` 包自身开了优化，缓存编解码依赖 `miniz_oxide` 在 dev/test 下是 opt-level 0，放大了分块小流解压成本。

## 5. 改动与效果

- A：`crates/lx/src/cachecodec.rs` 新增 CDC 切块（min 2 KiB / 平均 32 KiB / max 128 KiB，固定 splitmix64 gear 表，滚动哈希 `((h ^ (h >> 32)) * 0x9e3779b97f4a7c15) >> 49 == 0`）、分块索引编解码、`ChunkStore`（`codegen/v1/chunks/<xx>/<hash>.c` 压缩块池、引用保护清理）；新魔数 `LXCGEN03`/`LXCGEZ03`；旧整份格式可读，首次写新格式清理旧 `.bin`。`main.rs::CodegenCache` 接入并按需回退 miss。
- C：`main.rs` 运行库缓存默认目录改 `<cache_root>/rt/v1`（`LX_RT_CACHE_DIR` 可覆盖），改为 `rt-<key>.ref` + `blob-<hash>.o` 内容去重，`prune_rt_cache_to` 清失效 ref、60 秒宽限外孤立 blob 与超 `LX_RT_CACHE_MAX_BYTES`（默认 32 MiB）的最旧 blob。
- 哈希：`content_hash_bytes` 改为双域分离 SipHash，仅用于内容去重寻址；旧索引里存的是哈希字符串，不影响兼容读取。
- 配置：`Cargo.toml` 增加 `[profile.dev.package.miniz_oxide] opt-level = 3`。
- 复测结果：30 例冷构建 21.74 s → 17.51 s（-19%），热构建 1.50 s → 1.06–1.13 s（-29%），`codegen` 目录 10 MB → 4.3 MB（-57%）。`miniz_oxide` 优化前热构建 1.67 s（+11%），优化后回到正向收益。

## 6. 失败尝试与边界

- 直接用 SHA-256 给 CDC 块做内容哈希：debug 下明显拖慢冷构建（+0.21 s），已换 SipHash。`DefaultHasher` 跨 rustc 版本不保证固定，但旧块按索引字符串引用仍可读，新写入换哈希只造成未来去重的重复，不会读错。
- 仅做分块不改 `miniz_oxide` 优化：热构建回退 11%，用户要求速度与空间都不能牺牲，不能只靠「release 会更快」解释过去。
- 更小块（bits=12）虽然唯一 raw 只占 22%，但每份 C 块数过多；bits=15 是空间与读文件数的折中。
- 运行库清理没有接构建互斥锁：靠 60 秒孤立宽限与 32 MiB 上限规避并发安装窗口；按现有唯一内容约 3.5 MB 实测远低于上限，暂不触发淘汰。未来运行库对象种类大增时需补构建锁或引用保护。
- 旧 `$TMPDIR/lx-rt-cache` 不迁移；新目录从空开始，旧目录等 OS 清理临时目录。

## 7. 后续可复用检查清单

1. 改缓存格式前先用 30 例 `lx build --c` 做新旧二进制对拍，确认生成 C 逐字节一致，再比目录体积与冷/热耗时。
2. 内容哈希先确认在 debug（deps opt-level 0）下的耗时；去重寻址无需密码学哈希时优先快速稳定哈希。
3. 缓存压/解压依赖未单独开优化时，记得量一下 dev profile 下的依赖优化状态；分块小流解压对未优化 `miniz_oxide` 很敏感。
4. 分块池清理必须「扫引用 → 只删未引用」，读侧缺块要按 miss 回退，不能拼残缺内容。
5. 运行库/对象缓存按内容去重时保留引用文件，清理由「引用保护 + 上限 + 孤立宽限」三件套组成，避免并发写到一半被删。
