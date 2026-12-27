# lx 链接期 section 死段裁剪（section GC）

## 背景与验收目标

Phase 1/2 的可达性死代码裁剪只减少生成的 C 与 codegen 缓存；最终 `cc` 链接后的可执行文件仍偏大：`--split` 下运行库 `lx_rt.c` 与各模块单元各自是独立 `.o`，非 `static` 函数在编译期无法删除，且默认每个 `.o` 的代码都在同一个 `.text`/`.data` 段里，链接器不能按函数丢弃。目标是在不改变生成 C、语义与跨程序 `.o` 缓存的前提下，让最终链接只保留真正被引用的运行库/模块函数与数据，缩小可执行文件，并保证冷构建耗时基本不变。

## 测量 / 复现口径

- 2026-12-27，worktree 分支 `perf/link-section-gc`（基于 `b495ec2b`），debug `lx`，默认 `-O1`（`lx build` 默认）；`LX_CACHE_ROOT` 指向新目录冷构建，`LX_BUILD_CACHE_STATS=1` 观察未命中迁移。
- 对比命令（`LX_NO_SECTION_GC=1` 走旧参数）：

  ```sh
  LX_CACHE_ROOT=<新目录> ./target/debug/lx build [--split] <源文件> -o <可执行>
  LX_CACHE_ROOT=<新目录> LX_NO_SECTION_GC=1 ./target/debug/lx build [--split] <源文件> -o <可执行>
  ```

- 体积取 `wc -c <exe>`；耗时为墙钟 `time -p`；输出用 `cmp` 对比。

## 现象与证据

| 样例 | 模式 | 关闭（旧） | 默认开启 | 变化 | 冷构建（关 → 开） |
| --- | --- | --- | --- | --- | --- |
| `examples/basics/hello.lx` | 单文件 | 326,616 B | 45,464 B | **-86.1%** | 3.46 → 3.53 s |
| `examples/basics/hello.lx` | `--split` | 378,656 B | 45,488 B | **-88.0%** | 3.48 → 3.49 s |
| `examples/std/collections_iter.lx` | `--split` | 396,144 B | 72,152 B | **-81.8%** | 3.49 → 3.51 s |
| `packages/lxui/examples/dsl/main.lx` | `--split` | 1,545,848 B | 492,456 B | **-68.1%** | 6.71 → 6.82 s |

- `hello` / `collections_iter` 开关前后产物运行输出逐字节一致。
- 生成 C 文本完全未变（改的是 `cc` 参数与缓存键）；split 单元数、codegen 缓存不受影响。

## 根因

- 运行库/模块单元独立编译成 `.o` 后，其中的函数是外部可见符号，编译器 `-O` 不会删除未用函数；默认不给每个函数单独分节，链接器只能整段保留 `.text`。
- 所有构建路径（单文件、`--split`、`lx test`、`lx bench`）都把运行库单独编译成 `lx_rt.o`（`csplit::externalize_runtime`），所以无 section GC 时即使是最小 hello 也会把整份运行库代码链接进产物。

## 改动与效果

- `BuildSpec::default_for_with_section_gc(opt, target, section_gc)`（`crates/lx/src/buildcfg.rs`）：
  - 编译追加 `-ffunction-sections -fdata-sections`；
  - 链接按目标追加 `-Wl,-dead_strip`（macOS）或 `-Wl,--gc-sections`（Linux/Windows），未知 OS 不追加链接旗标；
  - `default_for` 默认开启；`current_build_spec` / `bench_build_spec` 读取 `LX_NO_SECTION_GC`（非空且不是 `0/false/FALSE/no` 时关闭）选择关闭版。
- 这些旗标在 `spec.cflags` / `spec.ldflags`，自动进入 `build_object_key`、`build_exe_key`、`runtime_cache_key`、FFI `cache_key`：升级时缓存一次性换键，切换开关时两套参数各自缓存、互不覆盖（`tests/section_gc.rs` 回归）。
- 新增 `crates/lx/tests/section_gc.rs`：缩体 ≥20%、输出一致、开关进缓存键；`buildcfg.rs` 新增跨目标旗标/开关/缓存键单测并同步 `merge_entry` 期望；同步文档 `24.build.md`、USAGE/`22.reference.md`、设计稿 §12。

## 失败尝试与边界

- **不给 section GC 就不行**：只靠 Phase 1/2 的可达性裁剪，`--split` 与单文件产物仍 ~327–379 KiB（运行库 `.o` 全量链接）；必须同时有 `-ffunction-sections -fdata-sections`（每函数/数据独立段）与链接器丢弃参数才能生效。
- **`-Wl,-no_dead_strip_inits_and_terms`**：macOS ld 已标为 obsolete 并告警（`use '-dead_strip' instead`），且实测 `-dead_strip` 默认保留 `__attribute__((constructor))` 调用的函数，不需要加。
- **Linux/Windows 未本机实测**：本机仅 macOS；`--gc-sections` 旗标与缓存键由 `buildcfg` 单测覆盖，实际链接行为由 CI 四平台全量门禁复验。
- **`docmd` 文档块**：仍沿用独立 `-std=c11 -O1 -Wno-pass-failed` 参数（不落盘可执行产物、只验证输出语义），本轮不改。
- 运行库 FFI 的 `dlopen`/`dlsym` 指向外部 OpenSSL 动态库，不依赖自身导出符号表，不受死段裁剪影响；构造函数保留、GC/FFI/async/dyn/raise 套件已验证。

## 后续可复用清单

1. 改默认编译/链接参数前先看是否进 `BuildSpec.cflags/ldflags`——进字段即自动进四类缓存键，别漏掉运行库 `.o`。
2. 关注 `.o` 边界：跨程序共享的 `.o` 里函数不会被编译器删，二进制瘦身优先考虑链接期段裁剪或单函数分段。
3. 新增链接平台分支时：macOS `-Wl,-dead_strip`，GNU ld/lld `-Wl,--gc-sections`；不要混用。
4. 排查产物运行异常时用 `LX_NO_SECTION_GC=1` 与 `LX_NO_DEADCODE_TRIM=1` 分别隔离链接期与生成期裁剪。
