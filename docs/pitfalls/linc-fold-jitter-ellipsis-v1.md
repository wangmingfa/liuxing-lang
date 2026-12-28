# Linc 折叠时视口抖动与折叠行省略号胶囊（v1）

## 背景与验收目标

用户反馈三项编辑区/动画体验问题（2026-12-28）：

1. 代码折叠之后，代码位置会抖动；
2. 折叠行右侧的三个点需要特殊样式（灰色背景），并且可以点击展开；
3. Git 日志面板打开/关闭动画很卡（另见 `lxui-damage-anim-raster-v1.md`）。

目标：折叠时视口不动（光标未被隐藏时保持含亚行偏移的原视口）；折叠省略号呈灰色圆角胶囊且点击命中展开；保留既有 gutter 折叠图标与可见行映射。

## 现象与证据

- `Editor::toggle_fold_line` 折叠成功后**无条件**调用 `self.ensure_cursor_visible()`。
- `ensure_cursor_visible()` 在 `self.viewport_top != old_top || (self.viewport_frac_px > 0.0f32 && cur_line == self.viewport_top)` 时把 `viewport_frac_px` 置 0。平滑滚动常停在半行（`viewport_frac_px` 0~15.6px），若光标恰在视口顶行，点击 gutter 折叠后 `viewport_frac_px` 被重置，整页上跳最多约一个行高（`LINE_HEIGHT=15.6`），表现为“折叠后抖动”。
- `view.lx` 折叠省略号原先是纯文本 `ui<span text="  ..." color=muted_foreground/>`，无背景也无命中；`hit_test_in` 只有 gutter 折叠图标命中。

## 根因

- 抖动：`ensure_cursor_visible` 的目的是“光标被折叠区间吞没时把光标移回折叠起始行并滚到可见”，但折叠未影响光标时也被执行，还顺带清零亚行滚动偏移。
- 省略号：纯文本没有 `kind="code"` 的底色/圆角/内边距，并且没有单独命中区，若直接按正文列点击会落到 `editor_pos_at_in` 只移动光标而不会展开。

## 改动与效果

- `packages/linc/editor.lx::toggle_fold_line`：仅当 `hidden`（光标落入被折叠区间）时才 `ensure_cursor_visible()`；光标未移动时保持 `viewport_top`/`viewport_frac_px` 原样。
- `packages/linc/view.lx`：
  - 折叠省略号放到行内提示/装饰之前（保证命中宽度只由行文本决定），改为前导两空格 + `<span text="..." color=muted_foreground background=theme.foreground.alpha(0.12) kind="code"/>`，由 lxui 的 code span 提供灰色圆角胶囊与左右 3pt 内边距。
  - 新增 `pub fn fold_ellipsis_hit_at(ed, x, y, window_width)`：按可见行映射计算折叠行正文右缘（计入横向滚动），命中前导 2 空格 + `...` 胶囊范围返回真实行号，否则 -1；`hit_test_in` 在 gutter 折叠命中之后、正文命中之前返回 `HitTarget::FoldToggle(line)`，与既有 `app.lx` 展开逻辑复用。
- 回归（`packages/linc/examples/interaction_check/main.lx`）：
  - `check_code_folding_and_indent_guides` 新增省略号命中（`fold_ellipsis_hit_at` 与 `hit_test_in` 均返回行 0）、胶囊内边距灰底像素与空白编辑区背景差值 >10、展开后命中失效、再次折叠恢复。
  - 新增折叠抖动回归：光标停在视口顶行（行 2）且 `viewport_frac_px=5.5`，折叠第 8..10 行后断言 `viewport_top` 与 `viewport_frac_px` 保持原值（旧实现会被 `ensure_cursor_visible` 重置为 0）。

## 失败尝试与边界

- 未改 `scroll_by`/`scroll_by_px` 的 `max_top` 原始行数口径（尚未证实与本次抖动直接相关，保留后续独立处理）。
- 折叠省略号目前只响应点击；双击/键盘展开未做快捷键。

## 后续可复用清单

1. 任何“视图动作后重新保证光标可见”的调用先判断动作是否真的改变/隐藏了光标；不要让纯视图切换顺带清零平滑滚动亚行偏移。
2. 富文本行内可点击小控件要么在 span 命中表注册，要么按“行文本宽度 + 滚动偏移”计算矩形并在正文命中之前拦截；若前面还有动态 inlay hints/插件装饰，需要把占位宽度一并纳入，或把可点击胶囊移到动态装饰之前（本实现选后者）。
