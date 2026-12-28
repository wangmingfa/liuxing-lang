# lx GC 多实参调用临时未登记根导致块值被回收（Linc 启动后 SIGSEGV）

## 背景与验收目标

Linc 启动日志走到 `会话恢复完成 tabs=2` → `首帧渲染` → `进入事件循环` 后，很快报 `error: 程序被信号 11（SIGSEGV）终止`，表现为应用一启动就被关闭。目标是定位并修掉真正的崩溃根因，保证恢复会话后持续重绘不再崩溃。

## 测量 / 复现口径

- 环境：macOS，主仓库 `/Users/11048490/shared/liuxing-lang`，会话数据从 `~/Library/Application Support/linc` 复制到隔离目录 `LINC_DATA_DIR=/tmp/linc-crash-data2`，`PWD=/Users/11048490/shared/liuxing-lang`，启动后激活窗口触发插入符闪烁重绘。
- 调试构建：`LX_GC_NURSERY=16384 LX_GC_THRESHOLD=131072 LX_NO_CACHE=1 lx build packages/linc --split -o /tmp/LincGCDbg`，压低 GC 阈值后首帧布局稳定触发；lsp/日志可用伪终端捕获。
- lldb 抓栈：`LayoutTree_add_widget_themed` 递归约 2467 层后 `EXC_BAD_ACCESS`；调试版在 `add_widget_themed` 深度 ≥20 时回溯 `LayoutNode.parent`，路径为：
  `root[0] workspace → workspace[3] chrome_wrapper → [0] build_chrome → kids[4] 加号按钮 → [0] 无限循环`，每个节点都是 `Box kids=1`。

## 现象与证据

- 在 `build_chrome` 构造加号按钮后立即做树深度检查，`kids.push` 之前就已经损坏：`[dbg] corrupt at plus-before-push depth=13`。
- 细分构造步骤：单独构造 `icon`、把 `icon` push 进 `Vec<Widget>` 都正常；损坏发生在 `single(ui`<container ...><icon .../></container>`)` 的容器构造阶段。
- 对照生成的 C：`container(0.0f, <块表达式>, ..., new_tab_x(ed), ...)` 的块表达式内部先 `lx_gc_scope_push()`，把子 Widget 向量 `v___dsl_75_c` 登记根，块尾会先 `lx_gc_scope_pop()` 再 `m_blk = v___dsl_75_c`。此时 `m_blk` 只剩 C 临时值，未登记 GC 根。
- 同一调用的后续实参 `new_tab_x(ed)` 会调用 `tab_width_at` → `tab_text_width_13`，其中 `s.chars().collect()` 分配 `Vec<char>`；在低阈值下这次分配触发 GC，刚构造好的子 Widget 缓冲区被回收，`container` 复制进去的是悬垂 `children` 指针，布局遍历时读出无限 `Box kids=1` 链。
- 对照验证：只把 `let new_left = new_tab_x(ed)` 提到 `ui!` 之前（去掉实参求值期间那次分配）后，同一低阈值构建连续多帧渲染不再崩溃，确认根因在**调用实参求值时的 GC 根缺失**，不是会话恢复、渲染树或 `Widget` 构造本身。

## 根因

1. 代码生成把多实参用户函数调用直接拼成 C 调用 `lx_name(arg0, arg1, ...)`，各实参表达式只作为 C 临时值存在。
2. C 的实参求值顺序未指定；先求值的 GC 托管实参（`str`、`Vec`、结构体）在后续实参分配内存触发 GC 时没有任何根引用。块表达式交出的值尤其危险：块内 `lx_gc_scope_pop()` 已经把它在块内登记的根弹出，赋值给 `m_blk` 后仅在返回前短暂存在。
3. 一旦被回收，结构体里的 `Vec`/字符串缓冲区指向已复用内存，后续读取表现为任意脏数据（本次是 `Widget.children` 变成循环深链），最终栈溢出或 SIGSEGV。

## 改动与效果

- `crates/lx/src/codegen.rs` 新增 `gen_call_with_rooted_args`：普通用户函数调用与泛型函数调用在多实参与存在 `needs_root` 实参时，按顺序把实参落成 C 临时量，对 GC 托管实参 `if (LX_GC_ON) lx_gc_push(&_ar..., sizeof/sizeof(void*))`，调用返回后用 `lx_gc_pop_to(_rt...)` 还原根栈顶；单实参、无 GC 托管实参、返回数组或含数组/unit 实参时保持原内联形状，避免无谓膨胀。
- 回归：`crates/lx/tests/gc_generational.rs` 新增 `call_arg_block_temp_is_rooted_during_sibling_gc`，用块表达式交出带 `Vec<Node>` 的结构体、下一实参制造大量分配，在 `LX_GC_NURSERY=16384 LX_GC_THRESHOLD=131072` 下循环校验 `kids` 深度。修复前该测试/最小复现立即 `panic: call arg temp collected`，修复后通过。
- Linc 验证：修复后的 `lx` 在低阈值下构建 `packages/linc` 并激活连续渲染不再崩溃；正常构建与 `lx run packages/linc` 启动后都能稳定停在事件循环；`lx check packages/linc` 43 项通过，`gc_generational` 4 项、`gc_liveness` 2 项通过。

## 失败尝试与边界

- 不要靠把 `new_tab_x(ed)` 改为无分配/提前求值来收尾：这只掩盖当前一处分配点，其它 `ui!` 属性里的函数调用或未来新实参仍会触发同类悬垂；应在调用点统一保护实参临时。
- 调试插桩要小心改变 GC 时序：给 `add_widget_themed` 加参数/给 `LayoutTree` 增字段会改变分配和栈布局，一度让普通阈值下复现率变成 0；用低阈值 + 不额外分配的深度回溯才稳定抓到路径。
- 纯 `combine(make(), alloc())` 不一定复现：普通函数返回值受被调函数 `keepbuf` 暂存保护；必须用**块表达式结果作实参**才能把未登记根的窗口稳定暴露出来。
- 本次修复覆盖普通/泛型用户函数调用；方法调用接收者与实参、内建函数调用存在各自独立的 C 生成路径，尚未统一改造，后续若再遇同类 GC 悬垂应按同一模式审计（待验证/后续项）。

## 后续可复用清单

1. 任何「先构造 GC 结构体、后执行可能触发 GC 的兄弟表达式」场景，先检查该结构体是否已进根栈/keepbuf；块表达式出口是高风险边界。
2. 排查 GC 崩溃时优先把阈值压到 `LX_GC_NURSERY=16384 LX_GC_THRESHOLD=131072` 并反复重绘/循环；若插桩后消失，减少高分配插桩并保留仅深度触发的路径打印。
3. 生成 C 调用多实参时不要依赖 C 求值顺序；逐项落临时量并按 `needs_root` 登记 `lx_gc_push`，调用结束再 `lx_gc_pop_to`。
4. 回归测试应使用块表达式产出嵌套 `Vec` 结构体，确保「块内根已弹出 + 后续实参触发 GC」这个窗口被直接覆盖。
