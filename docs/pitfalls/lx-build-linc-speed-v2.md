# lx 构建 linc 提速 v2：开发构建 clang 参数分级

## 背景与目标

延续 [lx-build-linc-speed-v1.md](lx-build-linc-speed-v1.md)（冷构建 38.5s→21.4s），
继续优化 `lx run packages/linc` 的开发构建等待时间，目标是在**不牺牲 Linc 运行期
渲染体验、不提高默认并发、不改生产构建参数**的前提下，缩短 clang 编译耗时。

## 测量口径

- 机器：macOS 15.6 / Darwin 24.6.0 / arm64，14 核；默认并发仍是 CPU 核数 1/3=4。
- 编译器：`target/debug/lx`，无 `LX_OPT_LEVEL`，独立缓存目录 `LX_CACHE_ROOT=/tmp/...`。
- 冷构建命令：`env -u LX_OPT_LEVEL LX_CACHE_ROOT=<fresh> ./target/debug/lx run packages/linc -- --headless`。
- 对比基线：v1 收尾提交后的冷构建 21.37s（`user 60.0s sys 7.0s`）。

## 实测方案（146/174 单元抽测 + 完整 linc）

| 方案 | C 编译耗时 | `render_frame` 单帧 | 结论 |
| --- | --- | --- | --- |
| 全量 `-O1` | 15.59s（完整 linc） | 3.00ms | 基线 |
| 全量 `-O0` | 6.72s | 12.34ms | UI 退化 4.1×，不采用 |
| `-O1 -fno-inline-functions` | 13.66s | 2.82ms | 采用为开发单元默认 |
| 冷模块 `-O0` + 其余 `-O1 -fno-inline-functions` | 10.24s（含 png/terminal 等） | 2.90ms | 采用保守子集 |

早期评估还验证过：全量 `-O0` / 仅 paint+editor 保留 O1 / `-Oz` / `-Os` / TCC 均不适合
（`-Oz` 渲染 5.08ms、TCC 输出文字缺失且慢约 4.5×，见 v1 与上一轮记录）。

## 改动

1. 新增包级配置 `[dev] opt_o0 = ["lsp", "lxui::pdf"]`（`crates/lx/src/manifest.rs`）：
   - 条目是模块 key 或后缀，按 `::` 边界匹配（`lsp` 命中 `lsp`/`linc::lsp`）；
   - 入口包及本地 path 依赖的配置合并进 `BuildSpec.dev_o0_modules`；
   - 只认 `opt_o0`，错误配置报 `LX0278`。
2. 开发构建参数（`crates/lx/src/main.rs`、`crates/lx/src/buildcfg.rs`）：
   - 只有声明了非空 `[dev] opt_o0` 的包在 `lx run` / `lx dev`（`--dev-module`）启用，
     且当前优化级别仍是默认 `-O1` 时，给生成 C 单元追加 `-fno-inline-functions`；
   - 命中 `opt_o0` 的冷模块单元把 `-O1` 换成 `-O0` 并去掉 `-fno-inline-functions`；
   - 每个单元的实际 flags 进入对象缓存键（`build_object_key` 使用 unit spec），
     冷/热单元的 `.o` 不会混用；
   - 共享运行库 `lx_rt.c` 保持纯 `-O1`（`without_dev_noinline`）；FFI 源码继续用
     `ffi_cflags`（如 `paint_kernel.c` 的 `-O2`），不受开发参数影响；
   - 显式 `LX_OPT_LEVEL=0/2/3/s` 时尊重用户设置，不追加、不降级；
   - 普通 `lx build` 不应用 `[dev]` 配置，生产构建行为不变；
   - 未声明 `[dev]` 的包保持 `run`/`build` 同 flags，避免破坏两者的对象缓存复用。
3. `packages/linc/lx.toml` 增加保守冷模块列表：
   `lsp`、`remote`、`plugin_state`、`async_proc`、`watcher` 与 `lxui::pdf/svg/office/webp/jpeg/bmp/gif`；
   明确不放 `png`、`terminal*`、`git`、`view::git_log*`、`settings`、`vim_state`、`preview`、
   `search`/`palette` 等交互或工具模块，避免对应功能运行期退化。

## 效果

- 完整 linc 冷构建：**21.37s → 17.90s**（-3.47s，约 -16.2%；`user 60.0s→46.75s`，CPU 时间约 -22%，`sys 7.0s→6.40s`）。
- 热缓存 `lx run packages/linc -- --headless`：**0.49s**。
- 无头截图输出与 O1 基线完全一致：PNG 48582 字节，SHA-256 前 12 位 `84bc56fd3099`。
- 无头完整流程（`lx run --headless --out` 含 debug lx 包装进程）约 1.8s；直接运行对照二进制
  O1 1.22s、全量 noinline 1.40s，新构建与 noinline 运行期同档，未出现全量 O0 的 4× 退化。

## 失败尝试与边界

- **全局（所有包）`lx run` 默认追加 `-fno-inline-functions`**：破坏
  `incremental_build` 中「`lx build` 后热 `lx run` 零未命中」的缓存契约（2 个用例失败），
  因此改为 `[dev] opt_o0` 显式启用的包级开发参数。
- **运行库 `lx_rt.c` 也跟着 `-fno-inline-functions`**：无头流程变慢，且运行库本就跨程序
  缓存只编一次，收益小；改为运行库固定 `-O1`。
- **`png.c` 放进冷模块 O0**：无头截图流程约 4.4s（O1 约 1.3s），因为 PNG 编码热路径退化；
  `terminal`、`git log`、`settings` 等交互模块同理不放进保守列表。
- **冷模块列表里加入 `terminal` / `git` / `settings`**：未纳入本次默认配置；如需进一步提速，
  仍需按对应交互路径单独基准验证后再加入 `[dev] opt_o0`。

## 验证

- `cargo build -p lx`
- `cargo test -p lx --bin lx`：795 passed
- `cargo test -p lx --test unwind_volatile --test incremental_build --test hot --test bench_cli`：全部通过
- 冷/热构建与无头截图哈希对比见上。
