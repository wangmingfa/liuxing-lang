# check 诊断快照用例

这个目录存放 `lx check` 的**编译期诊断用例**：每个 `*.lx` 都必须产生诊断（error 或 warning），
配套的同名 `*.snap` 锁定期望诊断。`lx check` 会自动识别带专属标记的快照进入判定，
错误码、消息、行号、代码高亮任何一处漂移都会让检查失败——用例被「修好」也算失败。

支持两类，靠快照里的「退出码」区分：

- **error 用例**（`LX` 码）：check 期望退出码 1。
- **warning 用例**（`W` 码）：warning 不阻断构建，check 期望退出码 0；文件前缀 `w<码>_`。

区别于 `examples/failing/`：那里是**运行时失败**（panic / assert），`lx check` 照常通过；
这里专测编译期诊断。

## 覆盖范围

目前约 100 个反例，覆盖 80+ 个诊断码：类型/名字/字段/变体（LX0201–0213）、
借用与所有权（LX0214–0217）、运算与模式（LX0220–0247）、trait 与泛型（LX0256–0263）、
属性（LX0280–0299）、字面量与 catch（LX0304–0314）、具名参数（LX0340–0345）、
全局与常量（LX0370–0374）、RawBuf（LX0390–0392）、parser 语法码（LX1001–1009）等；
另有 9 个 warning 用例：`w0101_must_close`、`w0111_capture_drop`、`w0111_res_capture_drop`、
`w0121_drop_result`、`w0121_drop_option`、`w0121_drop_option_from_fn`、`w0122_errdefer_no_exit`、
`w0123_bad_exemption`、`w0127_unreachable_json`。

文件名约定 `lx<码>_<场景>.lx`（warning 用 `w<码>_` 前缀）：码是该文件实际触发的主要诊断（有的场景会连带触发多个码，
快照会一并锁定）。少数码只在代码生成阶段出现（`lx run` 才能看到）、或需要多文件/包配置
（如依赖相关 LX0290–0300），不适合单文件 check 反例，未纳入。

所有反例都在这个目录，统一受 `lx fmt --check examples/**` 门禁约束。像 LX0275（标识符含
`__`）这种词法层诊断也能通过格式门禁：`lx fmt` 对「token 流完整、只是命名违规」的 LX0275
照常格式化，诊断仍由 `lx check` 报出。真正无法重排的词法错误（未闭合字面量等）不在反例范围。

## 日常验证

```sh
lx check examples/check_snapshots/     # 全部反例符合快照 → 退出码 0，汇总 `Snapshots N matched`
```

任何一处诊断不符 → 退出码 1， stderr 打印「反例诊断不符」+ 期望/实际两段 diff。

## 添加一个反例

1. 在目录下写 `your_case.lx`，确保它能触发期望的 check 错误。
2. 先建空快照，再让 CLI 写入带标记的内容：

   ```sh
   touch examples/check_snapshots/your_case.lx.snap
   lx check --update examples/check_snapshots/your_case.lx
   ```

3. `git diff` 看生成的 `your_case.lx.snap`，确认诊断符合预期后提交。
4. 日常由 `./scripts/test-fast.sh` 纳入门禁（`check_snapshots.rs` 驱动 CLI）。

## 快照规则

- 首行必须是专属标记 `# @lx-check-diagnostic-snapshot v1`；`lx test` 的输出快照首行不同，
  不会被误认成用例。
- 只锁 stderr 诊断；stdout 汇总（`Check Files` / `Snapshots` / `Warnings` / `Errors`）与耗时不纳入。
- `# 退出码：N` 参与判定：error 用例 1、warning 用例 0。旧快照没有这行时按「必须报错」处理。
- 源文件路径规范化为 `<FILE>`，相对/绝对路径调用都得到同样的快照；ANSI 颜色码会剥离，
  交互终端与管道下结果一致。
- 诊断有意变更时用 `lx check --update <文件>` 刷新，并在提交说明里写清原因。
  `--update` 拒绝把「没有产生任何诊断」的用例写成空快照。

## 实现位置

- 判定逻辑：`crates/lx/src/check_snap.rs`（CLI 内置，测试不重复实现）。
- 端到端回归：`crates/lx/tests/check_snapshots.rs`。
