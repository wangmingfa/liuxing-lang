# Linc Git 日志面板快速滚轮直接到底踩坑（2026-12-28）

## 现象

在 Git 日志面板这类较小的滚动区域里，快速滚动鼠标滚轮会瞬间滚到底部（一次跳几十到几百行）；编辑区/侧栏/设置页滚动速度正常。

## 根因与改法

- 编辑区、侧栏、设置页的滚动状态都是**逻辑像素**，`app.lx` 用 `wheel_scroll_px(...)` 得到像素步长 `v_step` 后直接按像素滚。
- Git 日志三列（分支 / 提交 / 详情）是**按行索引**滚动（`git_log_scroll_by_visible(delta_rows, vis)` 的 `delta` 是行数），但旧代码把像素步长 `v_step` 直接传了进去：鼠标滚轮 1 格约 `3 * LINE_HEIGHT ≈ 63px` 被当成 63 行，快速滚轮 `dy=3~5` 就是 189~315 行，于是直接到底。
- 另外 `scroll_acc` 是全局共享的像素累积器，指针在 Git 日志上滚动时仍会被喂入像素，切到编辑区/侧栏时可能残留余量。
- 改法：`scroll.lx` 新增 `wheel_scroll_rows(dy, precise, row_h, fast)`：复用 `wheel_scroll_px` 再除以该列行高，非精确滚轮每格精确 3 行（Alt 5 倍），触控板按逻辑像素/行高折算成小数行；`app.lx` 在 Git 日志分支按 `git_log_area_at` 选列（分支 `GIT_LOG_BRANCH_ROW_H=22`、提交 `GIT_LOG_ROW_H=24`、详情 `GIT_LOG_DETAIL_ROW_H=19`），用独立的 `git_log_scroll_acc`（`ScrollAccumulator`）累积小数行、换列清余量，再把整数行传给 `*_by_visible`；同时 `wheel_over_git_log`/终端聚焦时不再向共享像素累积器 `scroll_acc` 喂增量。

## 回归

`interaction_check::check_scroll_and_clipboard_classification` 增加断言：提交列行高 24 时 `wheel_scroll_rows(1,false,24,false) == -3`、20 格 = 60 行、Alt 行高 19 = 15 行、触控板 -12px = 0.5 行、行高 <=0 返回 0，以及 1/3 行连续两次累积进位成 1 行；旧实现里 `v_step=63` 当行数的路径已被移除。

## 二次修正（2026-12-28：仍偏快 + 提交信息提前省略）

- **滚动仍偏快**：上一版用 `wheel_scroll_px(dy,false,row_h,fast)/row_h`，鼠标滚轮每格固定 3 行；但编辑区每格实际是 `WHEEL_LINES * LINE_HEIGHT = 3 * 15.6 = 46.8pt`，提交行高 24pt 下只相当于 1.95 行。固定 3 行等于 72pt，比编辑区/侧栏快约 54%。现 `wheel_scroll_rows(dy, precise, wheel_line_h, row_h, fast)` 非精确滚轮改用编辑区行高 `LINE_HEIGHT` 算像素步长再除以面板行高（提交 1.95 行/格、分支 2.13 行/格、详情 2.46 行/格），触控板仍按逻辑像素/行高 1:1 折算；`app.lx` 调用传 `LINE_HEIGHT` 与各自行高。
- **提交信息右侧大片空白却打省略号**：提交行旧布局固定保留 `GIT_LOG_REFS_W=92` 的分支标签列，但大多数提交没有 ref 标签，于是提交说明可用宽度被白扣 92pt，右侧留空却提前 `…`。现移除固定标签列，结构改为 `圆点 | hash | 说明+内联标签(w_fill) | 作者 | 时间`：无标签时提交说明拿到全部弹性宽度；有标签时用实际标签宽 `text_width(tag)+8` + 6pt 间距从弹性宽度中扣除，标签紧随说明之后；`view.lx` 新增 `git_log_subject_room(center_w, tag_w)` 供布局与回归断言。
