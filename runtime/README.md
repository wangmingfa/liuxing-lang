# runtime —— 自举共享 C 运行时 / ABI

本目录是 stage0 与自举编译器共用的 C99 运行库快照：

- `lx_rt.h`：类型、宏、原型、extern 声明；
- `lx_rt.c`：运行库实现（含 GC、字符串、容器、异常、IO、进程、网络/HTTP/TLS 等）。

## 约定

- 两个文件都是 **冻结产物**，由 stage0 的 `lx build --split --emit-c` 生成，不允许手改；
- 来源：引导种子 `selfhost/stage0.lock`（当前 `v0.1.1` / `3e412b2e`）；
- 运行库或 ABI 有变化时，先在 stage0 改完并跑绿测试，再执行：

  ```sh
  bash scripts/sync-selfhost-runtime.sh
  ```

- 快检/CI 用下面命令检查漂移（生成结果与仓库文件不一致即失败）：

  ```sh
  bash scripts/sync-selfhost-runtime.sh --check
  ```

- 自举编译器在 M4 起直接复用 `lx_rt.h` / `lx_rt.c`，不得再内嵌一份独立运行库文本；
- 当前快照按宿主平台生成；跨平台差异（如 Windows 子进程实现）在 M6 前单独登记并补目标平台快照。
