# 任务看板（多 agent 并行开发用）

这个文件是**索引**，不是权威状态。权威状态永远是 Git：分支还在不在、有没有新提交。
两边不一致时以 `git branch -r --no-merged origin/main` 和 `git log` 为准。

**硬规则见 [`AGENTS.md`](../AGENTS.md) 的「任务认领：别做别人已经在做的事」，这里只放清单和格式。**

## 进行中

| 任务 | owner | 分支 | 开始 | 涉及文件 |
| --- | --- | --- | --- | --- |
| TLS 帧链 阶段 2：标量入链（`byval` 标量从栈上/寄存器改成帧值槽，`decl_q` 改 `slot_home`） | xiaobai-agent | xiaobai/m8-timer | 12-13 17:30（**阶段 0/1 已合 main**：阶段 1 = `93625a3`；按 `docs/design/流星语言TLS帧链设计-v1.md` §9，**剩阶段 2–4**） | `crates/lx/src/codegen.rs`、`docs/design/流星语言TLS帧链设计-v1.md`、`crates/lx/tests/unwind_frame_chain.rs` |

## 待认领（谁空了谁拿，拿走时搬到上面「进行中」并写上自己的名字）

这些是已经核对过「当前 main 上没有实现」的候选，规模按一个 agent 一轮能做完估算。
认领前仍要自己 grep 一遍——表会过期，代码不会。

**优先级口径**

- **P0** 正确性缺陷 / CI 会红 / 会生成悬垂指针：先清，别排到后面。
- **P1** 主线能力缺口：教程承诺不了、写程序马上会撞上的东西。
- **P2** 一致性、诊断文案、工具链体验：不影响能不能写，但影响敢不敢信。
- **P3** 需要设计或大改的长期项：认领前先出设计稿，别直接动代码。

**规模口径**：小 ≈ 半天内、只动一两个函数；中 ≈ 一天、跨 sema+codegen；大 ≈ 要多轮 + 设计稿。

| 优先级 | 任务 | 规模 | 涉及文件 | 备注（坑 / 验收） |
| --- | --- | --- | --- | --- |
| P0 | 内联闭包的可变捕获没登记成借用：`v.iter_mut().for_each((x) => { v.push(7) })`、`m.and_modify(k, (x) => { m.insert(…) })` 这类写法语义层不报错（闭包实参的捕获不进 `pending_captures` 借用表），真跑起来是在「迭代器/槽位地址还活着」的时候改容器——`push` 一扩容就是悬垂写。`and_modify` 已单独挡住；`for_each` / `map` / 惰性链这条路还敞着 | 中 | `crates/lx/src/sema.rs`（闭包实参的捕获登记、`seq_methods`） | 12-13 实测 `v.iter_mut().for_each((x) => { v.push(7); *x = 9 })` 通过检查且正常退出（元素数 4）。修法二选一：闭包实参也登记成「捕获变量的借用、端点落在调用点」，或在闭包方法里拿 `root_local(base)` 比对捕获；补一条负例回归 |
| P1 | `Vec::retain_mut(f: fn(&mut T): bool)`：`retain` 只给 `&T`，「就地改 + 顺手删」做不到 | 小 | `core/vec.lx`、`crates/lx/src/codegen.rs` | 比照 `retain` 的语句表达式展开，注意删元素时游标别跳；补 `tests/core` 用例 |
| P1 | `Vec::drain(range)`：移除区间并返回被移除元素的 `Vec<T>`，源向量收缩 | 中 | `crates/lx/src/sema.rs`、`crates/lx/src/codegen.rs`、`core/vec.lx` | 先把「区间实参」（`0 .. v.len()`、`a..b`）传给方法打通——现有组合子只吃标量；临时 Vec 要进 GC 根 |
| P1 | `for (k, v) in map` 双绑定循环头（现在只能 `for p in m.pairs()`） | 中 | `crates/lx/src/parser.rs`、`sema.rs`、`codegen.rs` | 先定范围：只对 `Map` 迭代器特判，还是做成通用元组解构；别顺手动 `for x in v` 的单绑定快路径 |
| P1 | CI 没有 sanitizer job：ASan/UBSan 只在本机手跑，TSAN 也是手跑 | 中 | `.github/workflows/*.yml` | 先加 linux 的 ASan+UBSan job（用 `CC` 包一层 clang）；成本是测试跑两遍，收益是这轮两个堆损坏能提前抓 |
| P1 | `core` 字符串 `replace`/`repeat`/`to_upper`/`to_lower` 逐段拼接，长串是 O(n²) | 小 | `core/str.lx` | 先算总长一次分配再手写复制；验收：长串（10k 字符）耗时不随长度平方增长 |
| P1 | 泛型方法带 `self` 仍被 codegen 拒绝：`LX0250 代码生成暂不支持泛型方法（self 参数）`（关联函数已在 87bc350 支持） | 中 | `crates/lx/src/codegen.rs`（`collect_fn` 的 `LX0250` 分支） | 典型 `impl<T> Vec<T> { fn wrap<U>(&self, x: U) }`：sema 过、codegen 拒；单态化要拼「自身泛型 + 方法泛型」两段 |
| P1 | `--split` 下 lambda / async trampoline 的定义进了 `lx_prog.h` 且带 `static`，与头里的非 static 声明冲突（`static declaration of 'lx_async_tramp_2' follows non-static declaration`）——任何含闭包或 async 的程序 `lx run --split` 都编不过 | 中 | `crates/lx/src/csplit.rs`、`crates/lx/src/codegen.rs` | 12-13 实测（`spawn` 与 `async fn main` 两个探针都红，与入口改造无关）；先定「实现进 `.c`、声明进头」的口径，再改切分规则 |
| P2 | 惰性 `Iter` 缺 `chain` / `rev` / `step_by` / `nth` / `last`（现有 map/filter/take/skip/enumerate/zip） | 中 | `crates/lx/src/codegen.rs`（惰性链） | 先做消费端 `nth`/`last`（最便宜），`rev`/`step_by` 要给句柄加反向/步长状态 |
| P2 | `Vec::swap_remove(i)` | 小 | `core/vec.lx` | 与 `remove` 的语义差（乱序 vs 保序）写进教程；`i` 越界要 panic |
| P2 | `for x in <方法返回值>`（`for x in v.split(',')`）报 `LX0251`，必须先 `let` 绑定 | 中 | `crates/lx/src/sema.rs`（临时值寿命/借用区间） | 把临时值寿命撑到循环结束（现在只到语句末）；修好可删教程里一堆「先绑定」的话 |
| P2 | `f64` 没有 `sqrt`/`pow`/`floor`/`ceil`，运行库没链 `-lm` | 小 | `crates/lx/src/codegen.rs`（链接参数）、内建方法表 | 加 `-lm`，macOS 与 linux 都要验；`powf` 同批补 |
| P2 | `docs/design/*.md` 的 lx 代码块不进门禁，设计稿里的示例可能早就编不过 | 小 | `crates/lx/src/docmd.rs`、`main.rs` | 先数设计稿里有多少块；不想全接就给「`lx-ignore` 标记」留口子 |
| P2 | README 已知限制口径过期：还写着「方法不能自带泛型参数」，但 87bc350 已支持；`Map` 迭代器也早有了 | 小 | `README.md` | 逐条拿代码核一遍，过期就删/改；这种文档债最伤下一个 agent |
| P2 | sema unit 值错误文案自相矛盾：`let u = f()` 后 `g(u)` 报「期望 `()`，实际 `()`」 | 小 | `crates/lx/src/sema.rs` | 用户 12-12 明确「本轮不动」；边界一句话：unit 能绑不能传，文案就按这句写（xiaobai 提，原文保留） |
| P2 | `Map`/`Set` 键只支持整数/`char`/`bool`/`str`，结构体当键要 `impl Hash` + `impl Eq` | 大 | `crates/lx/src/codegen.rs`、`core/` | 设计先行：键的哈希与相等怎么挂到 impl 上、冲突怎么检测；没设计稿别动 |
| P3 | Unicode 字符串：`len`/`trim`/大小写/`split` 全按字节，`chars` 只返回码点 | 大 | runtime、`core/str.lx` | 设计先行：下标口径（字节 vs 码点）、`char` 扩到 4 字节的连锁影响、`Vec<u32>` 与 `str` 的互转 |
| P3 | 去掉 `match` 的 `__extension__ ({ … })`：MSVC / `-pedantic-errors` 会拒 | 大 | parser/sema/codegen | 要引 MIR 或临时变量提升；和「类型转换表」一起做才划算 |
| P3 | 代码生成没有类型转换表（README #9）：只在收窄处强转，其余靠 C 隐式提升，浮点 `%` 直接拒 | 中 | `crates/lx/src/codegen.rs` | 先补浮点 `%`（走 `fmod`）这种明确缺失，再谈统一转换表 |
| P3 | `m[k]` 作 Map 下标（现在报 `LX0230`，只能 `get_or`） | 小 | parser + sema + codegen | 语义先定：缺键 panic 还是给默认值；与 `Vec` 下标返回值（非引用）保持口径 |

| P2 | `examples/` 的 md5 门禁不可靠：`lx build --emit-c` 输出依赖哈希迭代顺序，同一份二进制连跑两次 md5 也不同（多个 `lx_*_poll` 的发射顺序会变） | 小 | `crates/lx/src/codegen.rs`、`AGENTS.md` | 门禁口径已改为「旧/新 codegen 各生成 → `cc -O1` 编译 → 跑 → 比对 stdout + 退出码」（2026-12-13：75 个 example，74 一致，1 为上面那条偶发崩溃）。要根治就把依赖 HashMap 迭代的发射点改成有序容器 |
> 表中 xiaobai 12-12 提的三条：`async fn main`、`lx run` 吞信号已完成，unit 文案仍在 P2（原文保留）。
> 其余候选来自 README「已知限制」逐条核对、本会话 `iter_mut` 的遗留（闭包 `&mut` 形参、逃逸收紧）、以及 CI/工具链现状。

## 待决问题（要作者拍板，不能认领）

- 借用检查的「逃逸近似」要不要细化到真正的 NLL（在 `match` 解构、解引用转手处记录 carrier 访问）。
  现在是保守近似，会多报。收紧力度已定：`&mut` 一律不可存储（`LX0303`，见已完成表），
  放开要等显式生命周期（`&'a mut T`）——那时才谈 `Vec<&'a mut T>`。
- `Vec::sort_by` 收的是布尔谓词，Rust 同名方法收 `Ordering`——要不要改名对齐（`sort_by` 保留、
  另给 `sort_by_cmp` 已是现状的折中）。
- `Set` 是否要从内置迁到 `core/set.lx` 自写（现在全靠代码生成的特殊处理）。
- `Map::get(k) -> Option<V>` 要不要做：按值给要求 `V: Copy`，否则得给 `Option<&V>`（借用进 `Option` 又是一整套规则）。
- Unicode 排进 v1 还是 v1.5：影响 `str` 下标、`char` 宽度、`split` 语义，定了才好排 P3 那条。

## 已完成（保留最近 20 条，更早的删掉）

| 任务 | owner | 分支 | 完成 | 提交 |
| --- | --- | --- | --- | --- |
| `Map` 的闭包版 upsert：`get_or_insert_with(k, f)`（`f: fn(): V` 只在未命中时求值，插入后重取下标再给地址）、`and_modify(k, f)`（`f: fn(&mut V)` 只在命中时改、未命中不插表、返回是否命中）。裸函数名（`make` / `bump`）可直接当闭包实参传（新增 `closure_arg_value` 兜底）；`and_modify` 的闭包里引用同一张表被挡（改 `LX0217` / 读 `LX0216`） | doubao-agent | doubao | 12-13 20:55 | 「本条提交」 |
| `Map` 可变迭代与「查不到就插」：`values_mut()` / `iter_mut()` 让 `next()` 写槽位地址（`*v = …` 直接落回桶数组，含结构体改字段）；`get_or_insert(k, v)` 命中给已有槽位、未命中插默认值后**重取下标**再给地址；`for` 循环变量按元素类型带 `&mut` 时可写（否则 `*e.1 = …` 报 `LX0204`）。迭代器/槽位地址存活期间 `insert`/`remove` 报 `LX0217`；非 `let mut` 表报 `LX0204`。三条内建都刻意不用 `borrow_escape`，借用止于变量最后一次使用 | doubao-agent | doubao | 12-13 20:10 | `bde689e` |
| `async fn main` 当入口：真挂起时只有 `lx_main_poll`，补一个 `lx_main` 驱动（零初始化 `lx_fe_main`、登记 GC 根、poll 到完成），不再链接失败；切分模式按原型的链接性生成 | doubao-agent | doubao | 12-13 17:00 | `4c1d8d5` |
| ubuntu 上 `spawn { … }` + `h.await` 偶发 SIGSEGV（此前记为「stdout 为空」，实为 `lx_task_group_task_done` 读已释放句柄）：任务体收尾改成先归还组、再置 done，等待方拿到 done 就 free 句柄的窗口消失；补 codegen 顺序回归单测 | doubao-agent | doubao | 12-13 17:30 | `7c1b132`（xiaobai 12-13 复测：`examples/spawn_blocking_storm.lx` 旧 codegen 5 次崩 1 次，修复后 -O1/-O2 各 20 次零崩溃、输出 md5 相同——那条偶发崩溃就是这个根因，不是新缺陷） |
| `&mut` 不能存起来（方案 A）：`Vec`/`Map`/`Option`/元组/数组的元素槽位、结构体字段、枚举载荷、返回类型、闭包捕获一律 `LX0303`；形参、`iter_mut` 循环变量、`let` 局部别名保留（`LX0217` 已护住别名期间的写冲突）。核心标准库豁免（`Vec::get_mut` 自己就要 `Option<&mut T>`） | doubao-agent | doubao | 12-13 18:20 | `7cf0e5d` |
| `lx run` / `lx test` 信号透出：子进程被信号杀掉时退出码给 `128 + 信号`（SIGSEGV = 139）并在 stderr 写信号名，不再压成 rc=1；`lx test` 的失败报告同样显示「被信号 N（NAME）终止」 | doubao-agent | doubao | 12-13 16:53 | `7fa4a18` |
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
| `Vec::iter_mut` / `&mut [T]::iter_mut`（产出 `Iter<&mut T>`，`next` 写元素地址）+ 三处顺带修：`for` 给迭代对象记访问（`let it = v.iter(); v.push` 曾漏诊）、`&mut [T]` 子借用撑长源借用（reborrow）、`&mut Vec` 接收者上的组合子曾生成非法 C | doubao | doubao | 12-13 01:40 | `53fe8d7` |

## 怎么用（30 秒版）

1. **开工前**（三条命令，别跳过）：

   ```sh
   git fetch origin
   git log --oneline -15 origin/main                  # 别人刚做了什么
   git branch -r --no-merged origin/main             # 谁手上还有活
   ```

   再看一眼本文件的「进行中」表。

2. **认领**：没有指定活时，先从「待认领」池按 **P0 → P3** 顺序挑一行（同优先级挑规模小的），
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
