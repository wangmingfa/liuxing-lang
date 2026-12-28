# Linc 启动内存飙到 GB 级：Git 命令输出逐行拼接 O(n²) + GC keeps 整作用域驻留（2026-12-28）

## 现象
- Activity Monitor 里 Linc 单进程占用 888MB～1.27GB；启动/刷新 blame 后内存可冲到约 3GB，空闲时还会因 GC 阈值被抬高而持续爬升。
- 用 `MallocStackLogging=1` 启动 Linc 后 `malloc_history -allBySize` 显示约 2.7GB 的 `non-object` 分配全部来自：
  `Editor_ensure_git_blame → refresh_git_blame → git_blame → run_git → run_shell → parse_shell_output → lx_str_concat → lx_gc_new_raw`。

## 根因
1. `packages/linc/git.lx::parse_shell_output` 把 `split("\n")` 后的行用 `out = out + "\n" + lines[oi]` 逐行拼回。`main.lx` 仅 676 行，`git blame --line-porcelain` 输出就有 8747 行、约 300KB；逐行拼接是 O(n²)，累计分配约 2.7GB 中间 `str`。`read_and_close_proc` 里按 4KB chunk 做 `text = text + decode_utf8(chunk)` 同属一类问题。
2. lx 的 GC 把当前函数作用域分配出来的临时缓冲登记在 keepbuf 里，直到 `lx_gc_scope_pop()`（函数返回）才弹出；循环在同一作用域内跑完前，所有中间字符串都被保守地视为存活，GC 无法在循环中回收它们。每次 GC 都看到几 GB “存活”字符串，进而把自适应阈值抬到 3.7GB 左右；函数返回后旧字符串虽已不可达，但堆已提交且阈值被抬高，后续帧分配要等很久才触发回收，表现为进程常驻 1GB+ 并持续上涨。

## 修复与验证
- `parse_shell_output` 改为先收集 `body: Vec<str>` 再 `body.join("\n")` 一次分配，尾部换行用切片去掉（不再复制）。
- `read_and_close_proc` 改为 `chunks: Vec<str>` 收集后 `chunks.join("")` 一次拼接。
- `interaction_check::check_git_integration` 增加 3000 行 `seq` 输出完整性与尾部换行裁剪断言。
- 同一 `main.lx` 无头启动 `LX_GC_STATS=1` 对比：
  - 修复前：`committed=3083669880 peak=3084334520 threshold=3682388484 runs=3346 major=39`
  - 修复后：`committed=117984240 peak=118648880 runs=214 major=28`
- 真实窗口启动后空闲观测：修复前 6 秒内 RSS 2.9GB、随后仍缓慢爬升；修复后稳定在 footprint 约 99MB、峰值 116MB，无持续增长。

## 经验
- 在 lx 中，循环里做字符串 `s = s + piece` 不仅产生 O(n²) 拷贝，还会被函数级 keepbuf 全部兜住，等于循环内所有中间值都“活着”；长文本/长列表输出一律用 `Vec<str>.join(...)` 或一次性缓冲构建。
- 排查 Go/Rust/Lx 这类托管运行时的常驻内存，先看分配栈（`MallocStackLogging=1` + `malloc_history`）确认是真实泄漏、GC 阈值抬升未回收，还是 O(n²) 峰值把阈值永久抬高。
