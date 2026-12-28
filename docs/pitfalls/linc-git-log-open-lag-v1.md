# Linc Git 日志面板打开卡顿（2026-12-28）

## 现象

- 点击状态栏 Git 日志图标或 `⌥⇧L` 打开底部日志面板时明显卡住；打开后滚动/悬停也偏卡。

## 测量（无头探针，1440×900 scale=2）

- 打开动作同步刷新：1353ms；再次打开（详情缓存命中前）：419ms
- 打开后首帧：121ms；面板滚动重绘：116ms；常规编辑整帧对照：28ms

## 根因

1. `git_log_toggle_action` 调 `refresh_git()`，为打开日志面板串行执行 `git status`、整文件 `git blame`、worktrees（`git_toplevel` + `git worktree list`）、stash、git_latest、200 条提交日志、提交 body、numstat 等约 11 个 git 子进程；其中 status/blame/worktrees/stash/git_latest 与日志面板无关。
2. `open_git_log_for_hash` 先由 `refresh_git_panels` 自动选首个提交，再选目标提交，详情重复 fetch。
3. `build_git_log_panel` 外层、列、列表、每行 4 个单元格都使用 `overflow_hidden`；`lxui::paint` 对每个 `overflow_hidden` 建离屏图层，仅面板外层整岛层就让首帧多约 65ms、滚动每帧多约 70ms。

## 修复

- 日志面板仅走 `refresh_git_panels()`，跳过 status/blame；`sidebar_git` 关闭时不拉 worktrees/stashes/git_latest。
- `git_log_panel_data` 用 `proc_spawn` 并发启动分支列表与提交日志两个 git 子进程，再按顺序读结果；spawn 失败回退串行。
- `git_commit_detail` 用一次 `git show --format=%B__LINC_DETAIL_SPLIT__ --numstat` 同时取正文与文件统计；`git_log_select_commit` 对同一 `git_log_detail_hash` 直接复用。
- 去掉面板全部 `overflow_hidden`：标题栏自带圆角，分支行数按高度截断，详情文件行数按保守预算截断。

## 结果

| 指标 | 前 | 后 |
| --- | --- | --- |
| 首次打开同步刷新 | 1353ms | 176ms |
| 再次打开 | 419ms | 58ms |
| 打开首帧 | 121ms | 49ms |
| 滚动重绘 | 116ms | 15ms |

## 备注

- `lx` 中把 `Ptr<()>` 传给普通函数参数会移动句柄（LX0201），因此进程读取 helper 直接负责 `proc_close`，避免调用方再使用已移动值。
- 在 interaction_check 顶部额外加两个 `use` 触发了无关 `.to_i64() or` 的 LX0308 增量代码生成问题；测试里改为全限定 `linc::git::git_commit_detail(...)` 规避。
