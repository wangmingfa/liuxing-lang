# Linc Git 日志提交列表滚动时中列宽度抖动

- **日期**：2026-12-28
- **场景**：底部 Git 日志面板中间提交列表（`packages/linc/view.lx::build_git_log_panel`）滚动时，中列宽度随可见行内容变化，右侧详情列左右抖动。

## 根因 1：`w_fill` 主轴 grow 会保留自然内容宽度下限

`lxui/layout.lx::grow` 在主轴分配 `Sizing::Grow` 子节点时用 `bounded_size(ch, axis, target)`：`target.min(hi).max(floor)`，其中 `floor = 当前 rect 宽度`（来自初始测量得到的自然内容宽度）。中列 `center_col` 原来用 `w_fill` 放在水平 `body` 行里；它的自然宽度等于可见提交行的内容宽度。滚动后可见行变化 → 自然宽度变化 → `center_col` 的最终宽度变化 → 挤动后面的详情列。列里某个子列用 `w_fill` 不是问题，因为它在固定宽父列里是交叉轴，会被直接设成父内宽；关键是**固定在行里占位的列本身必须用显式宽度 `w="..."`，不要用 `w_fill` 让它按内容测自然宽**。

## 根因 2：按字符数估算省略宽度低估中文

原提交说明用 `ellipsize_chars(c.subject, subject_chars)`，`subject_chars = subject_room / 5.8`。ASCII 11px 大致接近，但中文/CJK 等宽字符每个约 11px，远超 5.8，超长中文说明即使省略后仍远宽于分配空间，直接把中列的自然宽度撑大。分支标签/作者也存在按字符数省略、中文列宽不足的问题。

**修复**：新增 `ellipsize_px(s, max_w, size)`，用 `lxui::font::text_width(s, size, 1.0f32)`（与渲染同一套比例字体前进宽度）逐字累加截断并追加 `…`；对 subject、refs 标签、author、time 都按各自列宽像素截断。注意 `text_width` 返回物理像素，scale=1 时即逻辑宽度。

## 附带修正

`git_log_center_w` 原公式 `git_log_detail_x - git_log_center_x0 - 1` 只减了一条分隔线，但 `body_kids` 里分支列与中列、中列与详情列之间各有一条 1px `<boxed>`，应为 `- 2`，否则固定宽后总宽超出面板 1px。

## 回归验证

`interaction_check::check_git_panels` 构造首行超长中文说明（含长中文作者/分支标签）与滚动后全短行的两帧，逐像素比对右侧详情列矩形；旧实现中列被撑宽会平移详情列导致大量差异像素，修复后 `detail_diff == 0`。断言结束后恢复 `git_log_view`/`git_commits`/`git_log_scroll`，避免影响后续详情滚动测试。
