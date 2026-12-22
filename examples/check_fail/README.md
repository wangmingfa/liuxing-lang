# check 诊断快照反例

这个目录存放 `lx check` 的**编译期反例**：每个 `*.lx` 都必须让 check 报错，
配套的同名 `*.snap` 锁定期望诊断。`lx check` 会自动识别带专属标记的快照进入反例判定，
错误码、消息、行号、代码高亮任何一处漂移都会让检查失败——反例被「修好」也算失败。

区别于 `examples/failing/`：那里是**运行时失败**（panic / assert），`lx check` 照常通过；
这里专测编译期诊断。

## 日常验证

```sh
lx check examples/check_fail/     # 全部反例符合快照 → 退出码 0，汇总 `Snapshots N matched`
```

任何一处诊断不符 → 退出码 1， stderr 打印「反例诊断不符」+ 期望/实际两段 diff。

## 添加一个反例

1. 在目录下写 `your_case.lx`，确保它能触发期望的 check 错误。
2. 先建空快照，再让 CLI 写入带标记的内容：

   ```sh
   touch examples/check_fail/your_case.lx.snap
   lx check --update examples/check_fail/your_case.lx
   ```

3. `git diff` 看生成的 `your_case.lx.snap`，确认诊断符合预期后提交。
4. 日常由 `./scripts/test-fast.sh` 纳入门禁（`check_snapshots.rs` 驱动 CLI）。

## 快照规则

- 首行必须是专属标记 `# @lx-check-diagnostic-snapshot v1`；`lx test` 的输出快照首行不同，
  不会被误认成反例。
- 只锁 stderr 诊断；stdout 汇总（`Check Files` / `Snapshots` / `Errors`）与耗时不纳入。
- 源文件路径规范化为 `<FILE>`，相对/绝对路径调用都得到同样的快照；ANSI 颜色码会剥离，
  交互终端与管道下结果一致。
- 诊断有意变更时用 `lx check --update <文件>` 刷新，并在提交说明里写清原因。
  `--update` 拒绝把「意外通过」的反例写成空诊断快照。

## 实现位置

- 判定逻辑：`crates/lx/src/check_snap.rs`（CLI 内置，测试不重复实现）。
- 端到端回归：`crates/lx/tests/check_snapshots.rs`。
