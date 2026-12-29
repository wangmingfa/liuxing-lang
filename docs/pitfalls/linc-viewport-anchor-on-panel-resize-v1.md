# Linc 底部面板开合时编辑器视口自动滚动拉回光标导致代码位置跳动（2026-12-29）

## 现象

展开/收起 Git 日志面板（或终端岛、拖动岛间隙）时，编辑区高度变化，屏幕上的代码整体上/下跳；例如打开日志前顶部是第 81 行，打开后变成第 88 行（光标在 99 行被 `ensure_cursor_visible` 拉住）。

## 根因

`Editor.set_viewport_lines` 更新 `viewport_lines` 后无条件调用 `ensure_cursor_visible()`；该函数容量变小且光标在视口下方时把 `viewport_top` 设为 `cur_line - h + 1`，直接改变代码滚动位置。Git 日志打开动画期间虽然用 `viewport_lines_for_ed_expanded` 保留展开行数，但动画结束回填实际行数时仍落到旧方法，必然跳一次。

## 正确做法

- 新增 `Editor.set_viewport_lines_keep_scroll(lines)`：只更新 `viewport_lines`，保留 `viewport_top`/`viewport_frac_px`；仅当 `viewport_top > max_top`（视口变高使可滚动上限变小）时钳制到 `max_top` 并清零 `viewport_frac_px`，避免底部空白；无活动文档归零。原 `set_viewport_lines` 保留给窗口 resize 等“希望光标保持可见”的路径。
- `app.lx` 中 Git 日志展开动画、动画结束回填、收起后回填、终端岛显隐、岛间隙拖拽全部改用 `set_viewport_lines_keep_scroll`。Git 日志相关分支以 `git_log_visible || last_git_log_visible` 判断，确保收起面板那帧也保持滚动位置。
- 注意 lx 借用检查：`st.ed.set_viewport_lines_keep_scroll(viewport_lines_for_ed(&st.ed, ...))` 会在 `&mut self` 借用存续期间读取 `&st.ed` 报 LX0216；且 `else if st.ed.xxx` 条件里的读取也可能让后续分支的可变借用报错。先把 `viewport_lines_for_ed*` 结果与 `git_log_visible` 存到局部变量，再调用方法。

## 验证与踩坑

- 交互回归 `check_viewport_resize_keeps_code_position`：缩/扩行数顶部行号与亚行偏移不变、前后帧顶部正文逐像素一致、越界钳制到底部、普通 resize 仍拉回光标。
- 若并行开发的 `main` 工作树有其他 agent 未提交改动导致 `interaction_check` 在无关用例失败，可把改动放进独立 git worktree，并用仅导入 `linc` 的最小示例包（拷 `examples/interaction_check` 的 `lx.toml`/`lx.lock`，`linc = { path = "../.." }`）单独跑目标断言（如本任务输出 `viewport_probe=ok`），确认自身逻辑后再合入。
- 不要在共享 main 工作树直接改正在被其他 agent 修改的文件（如 `app.lx`/`editor.lx`/`interaction_check/main.lx`）；本任务最初混入共享工作树后又按 hunk 精确撤回，改用独立 worktree 提交。
