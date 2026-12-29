# Linc 文件切到 Git 侧栏卡顿：切换路径同步子进程阻塞 UI（v1）

## 背景与验收目标

用户反馈从文件视图切到 Git（Source Control）时卡顿几百毫秒。目标：双图标切换立即响应（UI 线程不得等待 git 子进程），status/工作树/储藏/最近提交在后台加载并回填；同时把两个切换图标贴侧栏右缘对齐（`SIDEBAR_VIEW_X=150`、`SCM_TOGGLE_X=176`、胶囊右缘 x=202 距侧栏岛右缘 206 留 4pt）。

## 根因（确实存在 UI 线程阻塞）

`packages/linc/editor.lx::git_source_control_action` 切入 Source Control 时调用 `self.refresh_git()`，在 UI 线程串行执行：

1. `git_status(root)` → `git status --porcelain=v1 -b` 同步子进程；
2. `refresh_git_blame()` → 当前文件窗口 `git blame` 同步子进程（即使只是切侧栏）；
3. `refresh_git_panels()` 在 `sidebar_git=true` 时同步执行 `git_worktrees(root)`（内部两次子进程：`git rev-parse --show-toplevel` + `git worktree list --porcelain`）、`git_stashes(root)`、`git_log(root,"")`；
4. 之后才异步提交 branches/commits 两个日志任务。

合计每次切换在 UI 线程同步等待 6+ 个 git 子进程，大仓库/磁盘慢时即数百毫秒卡顿。此外 `refresh_git_panels` 在侧栏打开状态下被调用也会重复上述同步 metadata 读取。

## 改动

- `packages/linc/git.lx`：新增异步命令与解析：`git_status_command`/`parse_git_status_shell`、`git_worktrees_command`/`parse_git_worktrees_shell`（toplevel 与 `__LINC_WT__` 哨兵拼接，复用 `parse_git_worktrees_output`）、`git_stashes_command`/`parse_git_stashes_shell`、`git_latest_commit_command`/`parse_git_latest_commit_shell`。
- `packages/linc/editor.lx`：
  - 新增异步 slot `GIT_ASYNC_SLOT_STATUS=5`、`WORKTREES=6`、`STASHES=7`、`LATEST=8`；`Editor` 新增 `git_scm_loading`/`git_scm_generation`/`git_scm_pending`。
  - 新增 `schedule_git_scm_refresh()`：只做 `.git` 目录 stat 后并行 `async_jobs_submit` 四个后台任务并立即返回；失败时清 loading；`finish_git_scm_job()` 按完成事件递减 pending，全部完成后清 loading。
  - `poll_async_jobs()` 按 generation 应用四个 slot 结果（status→`self.git`、worktrees/stashes/latest 各自解析），过期事件丢弃。
  - `git_source_control_action()` 去掉 `refresh_git()`，改为 `schedule_git_scm_refresh()`；不触发同步 blame。
  - `refresh_git_panels()` 删除 sidebar_git 分支里的同步 worktrees/stashes/latest，改为 `schedule_git_scm_refresh()`；`git_panels_clear()` 取消四个新 slot 并递增 generation，`cancel_async_jobs()` 同步复位 SCM 状态。
- `packages/linc/view.lx`：双图标胶囊移到侧栏右侧贴边（`SIDEBAR_VIEW_X=150`、`SCM_TOGGLE_X=176`、`SIDEBAR_VIEW_SIZE=24`、间隔/内边距 2）；Source Control 待提交区空态在 `git_scm_loading` 时显示“加载中…”。
- 回归：`interaction_check::check_git_panels` 断言切换后立即 `git_scm_loading && has_pending_async_jobs()`，`pump_editor_async` 后 `git_worktrees[0].is_current`、`git_stashes` 1 条、`git_latest.subject=="feat: add b"`、`git.branch=="feat/panel"`；`check_immersive_chrome` 顶栏空白拖拽采样从旧图标区 x=150 改到 x=120。

## 效果与边界

- 切换路径不再执行任何阻塞子进程等待，只提交 4 个后台任务；UI 立即显示 Source Control 壳与加载态，任务完成的下一次 poll 回填数据并重绘。
- 仍保留的同步点（非本次切换路径）：
  - `Editor::new` 初始化仍同步读取一次 `git_status`（启动阶段）；
  - 显式 Git 操作（暂存/提交/差异/刷新按钮等）仍调用 `refresh_git()` 同步刷新，后续如需彻底统一可再迁移到同一异步标准。
