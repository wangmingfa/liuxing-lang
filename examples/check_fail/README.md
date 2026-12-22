# check 诊断快照反例

这个目录存放 `lx check` 的**编译期反例**：每个 `*.lx` 都必须让 check 非零退出，
配套的同名 `*.snap` 锁定期望诊断。测试逐字节比对规范化后的 stderr 与退出码，
错误码、消息、行号、代码高亮任何一处漂移都会让门禁变红。

区别于 `examples/failing/`：那里是**运行时失败**（panic / assert），`lx check` 照常通过；
这里专测编译期诊断。

## 添加一个反例

1. 在目录下写 `your_case.lx`，确保它能触发期望的 check 错误。
2. 生成快照：

   ```sh
   LX_UPDATE_CHECKS=1 cargo test -p lx --test check_snapshots
   ```

3. `git diff` 看生成的 `your_case.lx.snap`，确认诊断符合预期后提交。
4. 日常由 `./scripts/test-fast.sh` 自动纳入门禁，新增 `.lx` 不需要改测试代码。

## 快照规则

- 只锁 stderr 诊断 + 退出码；stdout 汇总（`Check Files` / `Errors`）是派生信息，不纳入。
- 源文件路径统一规范化为 `<FILE>`，用相对或绝对路径调用都得到同样的快照。
- `Duration` / 进度条只在交互终端显示，测试用管道捕获，天然没有。
- 诊断有意变更时重跑上面的生成命令刷新快照，并在提交说明里写清原因。

## 测试实现

`crates/lx/tests/check_snapshots.rs` 遍历本目录的 `*.lx`，按文件名排序，逐个跑 check 并比对。
新增反例、删除反例都自动生效。
