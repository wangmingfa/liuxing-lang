# 任务看板（多 agent 并行开发用）

这个文件是**索引**，不是权威状态。权威状态永远是 Git：分支还在不在、有没有新提交。
两边不一致时以 `git branch -r --no-merged origin/main` 和 `git log` 为准。

**硬规则见 [`AGENTS.md`](../AGENTS.md) 的「任务认领：别做别人已经在做的事」，这里只放清单和格式。**

## 进行中

| 任务 | owner | 分支 | 开始 | 涉及文件 |
| --- | --- | --- | --- | --- |
| TLS 帧链 阶段 2：标量入链（`byval` 标量从栈上/寄存器改成帧值槽，`decl_q` 改 `slot_home`） | xiaobai-agent | xiaobai/m8-timer | 12-13 17:30（**阶段 0/1 已合 main**：阶段 1 = `93625a3`；按 `docs/design/流星语言TLS帧链设计-v1.md` §9，**剩阶段 2–4**） | `crates/lx/src/codegen.rs`、`docs/design/流星语言TLS帧链设计-v1.md`、`crates/lx/tests/unwind_frame_chain.rs` |
| `Vec::iter_mut`（可变迭代器，产出 `Iter<&mut T>`） | doubao | doubao | 12-13 00:20（**设计稿已出待评审**：`docs/design/流星语言可变迭代器设计-v1.md`） | `docs/design/流星语言可变迭代器设计-v1.md` |

## 待认领（谁空了谁拿，拿走时搬到上面「进行中」并写上自己的名字）

这些是已经核对过「当前 main 上没有实现」的候选，规模按一个 agent 一轮能做完估算。
认领前仍要自己 grep 一遍——表会过期，代码不会。

| 任务 | 规模 | 涉及文件 | 备注（坑 / 验收） |
| --- | --- | --- | --- |
| `async fn main` 无 codegen 定义：生成的 C 里有 `static void lx_main(void);` 声明却无定义，链接期 `Undefined symbols: _lx_main` | 小 | `crates/lx/src/codegen.rs` | 已实测（2026-12-12）；入口现在必须写 `fn main() { task_group { let h = spawn () => { runner().await } h.await } }`。改完要补一条用 `async fn main` 的用例 |
| `lx run` 跑被 `-O1` 编成 SIGSEGV 的程序只返回 rc=1、无任何输出（直接用 `cc -O1` 是 rc=139） | 小 | `crates/lx/src/main.rs`、`crates/lx/src/module.rs` | 驱动层把子进程异常信号吞了；确认后应把信号/退出码透出，报错行也许进 stderr |
| sema 报 unit 值错误文案自相矛盾：`let u = f()` 后再 `g(u)` 报「期望 `()`，实际 `()`」 | 小 | `crates/lx/src/sema.rs` | 用户 2026-12-12 明确「本轮不动」；一句话说不清边界的先拆：unit 能绑不能传 |
| `spawn_blocking_storm` 偶发 SIGSEGV（**既有缺陷**，非帧链改动引入） | 中 | `crates/lx/src/codegen.rs`、`examples/spawn_blocking_storm.lx` | 2026-12-13 实测：旧版未改的 codegen 编译后跑 5 次也崩 1 次（rc=139），不崩时输出与新版完全相同；疑似线程/句柄竞争。修前先缩小到能稳定复现的最小用例 |
| `examples/` 的 md5 门禁不可靠：`lx build --emit-c` 输出依赖哈希迭代顺序，同一份二进制连跑两次 md5 也不同（多个 `lx_*_poll` 发射顺序变） | 小 | `crates/lx/src/codegen.rs`（排序发射）、`AGENTS.md`/门禁脚本 | 已正式改口径：门禁改为「旧/新 codegen 各生成 → `cc -O1` 编译 → 跑 → 比对 stdout + 退出码」（2026-12-13 实测 75 个 example，74 一致，1 为上面那条既有崩溃）。根因要彻底修就把依赖 HashMap 迭代的发射点改成有序容器 |

## 待决问题（要作者拍板，不能认领）

- 借用检查的「逃逸近似」要不要细化到真正的 NLL（在 `match` 解构、解引用转手处记录 carrier 访问）。
  现在是保守近似，会多报。
- `Vec::sort_by` 收的是布尔谓词，Rust 同名方法收 `Ordering`——要不要改名对齐（`sort_by` 保留、
  另给 `sort_by_cmp` 已是现状的折中）。
- `Set` 是否要从内置迁到 `core/set.lx` 自写（现在全靠代码生成的特殊处理）。

## 已完成（保留最近 20 条，更早的删掉）

| 任务 | owner | 分支 | 完成 | 提交 |
| --- | --- | --- | --- | --- |
| 附录 A 阶段 1：帧链值槽落地（聚合量进 arena）——desugar 后 `let` 聚合量落进 `_fr{fid}` 值槽、`lx_frame_enter/pop/release/exit/retire_flush`、`restore_unwind_to` 逐层判定；修掉 `-O1`/`-O2` 下 defer 读聚合量打垃圾值 | xiaobai-agent | xiaobai/m8-timer | 12-13 17:26 | `93625a3`（帧头实测 176 B；5 个新 fixture 三档全绿） |
| 附录 A 阶段 0：`gen_async_poll` / `gen_spawn_taskified` 补 `prescan_unwind`（修掉状态机路径 defer 的 debug 断言 panic）+ 捕获单元指针走 `T *volatile`（修掉 `-O1` SIGSEGV） | xiaobai-agent | xiaobai/m8-timer | 12-12 22:11 | `7bece7f`、`3d16b69` |
| 修 Linux 上 `unit_state_machine_local` 的堆损坏：unit 结果的 Future 申请了 0 字节（生成端 + `lx_gc_alloc` 兜底） | doubao-agent | doubao | 12-12 23:10 | `7206177` |
| `docmd` 三处收口：`warn-ok` 混入真错误仍失败、`exec_block` 摘告警给提示、未知围栏标记报错 | xiaobai-agent | xiaobai/m8-timer | 12-12 21:30 | `1ca53a3` |
| `let r = h.await` 在任务结果类型为 `()` 时生成非法 C（同源泛化：任何 unit 值的 `let` / 状态机 env 字段都用 1 字节占位） | xiaobai-agent | xiaobai/m8-timer | 12-12 22:05 | `8f8ae4a` |
| 测试覆盖巡检：`tests/core/*.lx` 里每个 `core/*.lx` 公开方法至少一条断言（补 `str::chars` / `Vec::min_by`） | doubao-agent | doubao | 12-12 22:05 | `5f003ff` |
| 文档一致性巡检：`docs/tutorial/08.collections.md` 的方法表 vs `core/*.lx` 实际方法（顺带修 README 的 str 方法数、用例行数口径、测试总数） | doubao-agent | doubao | 12-12 22:20 | `9873da5` |
| 补 `spawn () => …` 箭头闭包任务体的教程文档（17.15.2 任务体的三种写法） | xiaobai-agent | xiaobai/m8-timer | 12-12 20:30 | `320e67c` |
| `Vec` 切片族：`split_at` / `chunks` / `windows` / `rotate_left` / `rotate_right` | doubao-agent | doubao | 12-12 21:10 | `09f74b7` |
| `char::to_digit(radix)` 支持任意进制（对齐 Rust，改签名并更新全部调用点） | doubao-agent | doubao | 12-12 20:40 | `a6aa3b5` |
| `spawn` / `spawn_blocking` 的 `() => …` 内联闭包任务体被多包一层（任务不执行、结果类型错成 `fn(): T`） | xiaobai-agent | xiaobai/m8-timer | 12-12 20:12 | `7610502` |
| `Ordering::then` / `then_with`（多键比较；顺带修闭包块体尾值被丢） | doubao-agent | doubao | 12-12 20:05 | `043de8b` |
| `str` 切分族：`split_once` / `rsplit_once` / `splitn` / `trim_matches` | doubao-agent | doubao | 12-12 19:30 | `3a10717` |
| 建立任务看板与认领规则 | doubao-agent | doubao | 12-12 10:20 | 见本文件首个提交 |
| `core/set.lx`：`impl<T: Ord> Set<T>` 的 `is_subset`/`is_disjoint`/`union`/`intersection`/`difference`；codegen 先按 `Set` 名查方法表（原先 `impl Set<T>` 的方法永远找不到，报「只支持直接函数调用」） | doubao | doubao | 12-12 23:30 | 本条提交 |

## 怎么用（30 秒版）

1. **开工前**（三条命令，别跳过）：

   ```sh
   git fetch origin
   git log --oneline -15 origin/main                  # 别人刚做了什么
   git branch -r --no-merged origin/main             # 谁手上还有活
   ```

   再看一眼本文件的「进行中」表。

2. **认领**：没有指定活时，先从「待认领」池挑一行（已在表里的任务不用自己想），
   把这一行搬进「进行中」并补上 owner / 分支 / 开始时间（涉及文件照抄，需要就补）。
   也可以认领表外的新任务，那就**追加一行**。然后立刻提交：

   ```sh
   git add .agents/TASKS.md && git commit -m "chore(tasks): 认领 <任务简述>"
   ```

   认领本身就是一个提交——有 git 时间戳，别人 `git log -- .agents/TASKS.md` 就能看见。
   不要改别人的行，只追加自己的。

3. **查重**：认领前先确认没人做过、也没人在做：

   ```sh
   grep -rn "你想加的名字" core/ crates/lx/src/ crates/lx/tests/ docs/
   git log --oneline --all --grep "<关键词>"
   ```

4. **完成**：删掉自己的「进行中」行，往「已完成」追加一行（带提交号），
   和功能提交放在同一笔里。只动自己加的行。

5. **放弃**：删掉自己的行，提交说明 `chore(tasks): 放弃 <任务>`，并在正文写一句
   卡在哪——别人接手时少走弯路。

6. **过期接管**：「开始」超过 **3 小时**、且对应分支没有新提交的，视为无人推进：

   ```sh
   git log --since="3 hours ago" origin/<分支>   # 没有输出 = 没推进
   ```

   任何人都可以在**新的提交**里把这一行的 owner 改成自己，备注 `（接管，原 owner X 无推进）`，
   然后继续做。接管不需要征求原 owner 同意，但要在提交说明里写清楚。

## 认领时别做的事

- 别认领一个「一句话说不清边界」的任务（比如「完善标准库」）——这种必然和别人的活重叠。
  拆到具体 API / 具体文件 / 具体红灯再认领。
- 别同时认领两行。手上那行做完归档了再拿下一行。
- 别在「进行中」直接写大段设计——设计写进提交说明或 `.agents/notes/<主题>.md`，
  看板保持一行一条，方便对比。
