# lx 构建提速：lx run packages/linc 冷构建排查与优化-v1

## 背景与目标

`lx run packages/linc` 冷构建曾出现终端卡在 `编译 C 单元 112/174 · 29.8s`，体验很差。目标是在**不改变默认并发（CPU 核数 1/3、最小 1）**、**不降低 linc/lxui 运行期热路径性能**、**保持 `lx run` 默认优化级别契约**的前提下，尽量压低冷构建墙钟时间。

## 测量/复现口径

- 机器：macOS x86_64，14 核，`target/debug/lx`，默认并发 `14/3 = 4`。
- 冷构建：`rm -rf /tmp/lx_cache /tmp/linc_out && LX_CACHE_ROOT=/tmp/lx_cache /usr/bin/time -p ./target/debug/lx build packages/linc -o /tmp/linc_out`
- 前端/emit-c：同上加 `--split --emit-c --c /tmp/linc_split`，需要 sema 细分时加 `LX_SEMA_PROFILE=1`。
- 热构建：保留 `LX_CACHE_ROOT` 再跑一次同一 `build` 命令。
- 说明：本机是共享机器，load average 5~9 时墙钟会有约 ±0.5s 抖动，趋势结论以多次测量与单单元 cc 计时相互印证。

## 现象与根因

1. **FFI cflags 泄漏进全局编译参数**（`e1a416c2`）：`packages/lxui/lx.toml` 的 `[[ffi]] cflags=["-std=c99","-O2"]` 被 `BuildSpec::merge_entry` 合并进全局 `cflags`，导致 lx 生成的 C 和运行库也带上 `-O2` 与重复 `-std=c99`，明显拖慢 clang。拆出 `BuildSpec.ffi_cflags` 仅用于 `[[ffi]]` 外部 C 源。
2. **sema move 快照深拷贝**（`e1a416c2`）：`Local.moved` 每次块/分支快照都克隆 Vec，`or` 探测也深拷贝状态；改为写时复制 `MovedList(Option<Arc<Vec<MovedPath>>>)`、稀疏 `MovedSnap`、`LocalProbeState` 与 `local_ty_undo` 回滚日志。
3. **热重载编解码巨型函数参与 O1 优化**（`e1a416c2`）：`*_lx_hot_encode` / `*_lx_hot_decode` 只在 reload 时执行，却占去大量优化时间；生成 C 增加 `LX_HOT_NOOPT`（clang `optnone` / GCC `O0` 属性），普通运行时函数仍保持默认 `-O1`。
4. **split 单元缓存哈希过慢且重复计算**（本轮）：`cachecodec::content_hash` 仍用软件 SHA-256（尽管同文件 `content_hash_bytes` 已改成 128 位 SipHash），且 `encode_index` 对每个单元再次算哈希；26MB C 文本在 debug 版编译器里哈希约占 1s。
5. **split 缓存写入串行阻塞编译**（本轮）：`put_split` 的哈希/压缩/索引落盘与后续写 C 文件、并行 clang 互不依赖，却先同步完成。
6. **并行编译按文件名顺序派发**（本轮）：大单元 `u_editor.c`、`u_lxui__icons.c`、`u_lxui__paint.c` 按字母序较晚进入队列，收尾不均。
7. **图标路径分派巨型 if 链参与 O1**（本轮）：`packages/lxui/icons.lx` 的 `icon_paths_cpui1..6` 生成每个 5~7k 行字符串比较链，只在首次光栅化图标蒙版时查询，结果进蒙版缓存，不在逐帧热路径。

## 改动与效果

- `e1a416c2`：FFI cflags 分离 + sema 移动状态 COW/稀疏快照 + 热编解码函数 noopt。`sema bodies` 约 `13.7s -> 4.2s`；冷构建 `38.5s -> 23.7s`。
- `1e4f724b`：更新 6 个已过期的 `codegen::tests` 断言（迭代器状态新增 `int failed;`/错误槽、`rev_buf` 惰性缓冲、`random` 空区间 panic 文案），全量 `cargo test -p lx --bin lx` 793 passed。
- 本轮：
  - `content_hash` 统一走 128 位 SipHash；新增 `UnitStore::encode_index_hashes`，`put_split` 只哈希一次单元文本；移除 `crates/lx` 的 `sha2` 直接依赖。冷 `emit-c` 从约 `7.32s -> 6.1~6.25s`（省约 1.1s）。
  - `put_split` 放到 `std::thread::scope` 后台线程，与 `build_split_files` 写 C/编译重叠，scope 结束前汇合。
  - `build_split_files` 按 C 源文本字节数降序（LPT）派发并行编译，结果按原 jobs 下标回收、保持链接顺序与错误确定。
  - `hot_noopt` 同时覆盖 `*__icons__icon_paths_cpui*`；单独编译 `u_lxui__icons.c` 约 `3.79s -> 2.1~2.4s`。
  - sema `ExprKind::OrElse` 回滚 `accesses` 改为记录长度并 `truncate`，不再整份 clone。
- 综合结果：冷构建 `23.68s -> 21.37s`（load 5 左右测得；`user 60.0s sys 7.0s`），热构建 `0.36s`；全量 `cargo test -p lx --bin lx` 793 passed，`or_else` 5、`try_move` 1、`incremental_build` 26、`hot` 3 全过。
- 当前剩余最大头仍是 clang：4 并发下 C 编译墙钟约 15.7s，单测时 `u_lxui__paint.c`/`u_editor.c` 各约 4.8~5.0s，`u_lxui__icons.c` noopt 后约 2.2s。

## 失败尝试与边界

- **sema `moved_locals` 稀疏下标集合**：用 `BTreeSet` 在每个 `or` 探测处 clone，debug 下树节点分配使 sema 从 `4.1s` 退化到 `6.4s`；换升序 `Vec<usize>` 后回到 `4.03s`，相对基线只省约 0.1s 却增加写点不变量风险，已回退，只保留无风险的 `accesses` 截断。
- **全局 `-fno-inline-functions`**：`u_lxui__paint.c` 单测约 `4.8s -> 2.7s`，但会影响 linc/lxui 热路径内联与运行性能，违反「不降低运行时体验」，未采纳为默认。
- **`-fno-unwind-tables` / `-fno-asynchronous-unwind-tables`**：对三个大单元无可见收益。
- **默认降到 `-O0` 或提高并发**：实验显示 O0 全量 C 编译墙钟可到约 8s（O1 约 16s），但会改变 `lx run` 默认优化契约/测试依赖及 linc 运行期性能；提高并发违反用户明确要求，均未改动，保留为需要明确取舍的后续选项。
- **PCH / 每单元公共声明瘦身**：待验证；目前每个 unit 重复包含约 6~99KB 公共 typedef/原型，可能有解析/优化空间。

## 后续可复用清单

1. 排查 `lx run` 慢先分三段：前端（`LX_SEMA_PROFILE=1` + `--emit-c`）、C 编译（单测各 unit 计时 + 调度模拟）、缓存写盘（`put_split` / `UnitCache`）。
2. 大单元单独计时，不要只看总时间；`--split --emit-c` 产物可直接用 `python3` ThreadPool 复现并发编译。
3. 巨型生成函数若不在运行期热路径，优先考虑 `LX_HOT_NOOPT`/源级减少生成代码，而不是全局降优化级别。
4. 改缓存哈希时确认输出格式兼容（本仓 `is_hex_hash` 要求 32 位小写十六进制，SipHash 双 64 位正好兼容）。
5. 并行派发用「源文本大小降序 + 结果回填原下标」，避免改变链接参数顺序。
