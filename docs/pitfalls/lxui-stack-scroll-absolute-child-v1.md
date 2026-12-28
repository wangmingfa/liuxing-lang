# lxui stack 容器自身 scroll_y 不作用于绝对定位子节点（2026-12-28）

## 现象

Linc 编辑器平滑滚动到一半（`viewport_frac_px > 0`）时，折叠图标与行号/代码整体错开约一个行高：图标出现在可折叠行下方那一行，滚动停止（`viewport_frac_px` 回 0）后看起来又对齐。单位置测试（`viewport_frac_px=0`）无法复现。

## 根因

- `packages/linc/view.lx` 曾把折叠图标放在独立叠层 `<container direction="stack" absolute ... scroll_y="${v_px}">` 中，期望它像行号栏一样随滚动偏移平移。
- `packages/lxui/layout.lx::place()` 两种分支对自身 `scroll_y` 的处理不一致：
  - column/row 分支会调用 `self.scrolled(i, shift_x, shift_y)` 得到 `sx/sy`，并把它作为 `moved_x/moved_y` 传给包括绝对定位在内的所有子节点；
  - stack 分支（`main < 0`）只用从父级继承的 `shift_x/shift_y`，不调用 `scrolled()`，绝对定位子节点保持原始 `top` 不动。
- 于是行号列容器内容上移 `view_off`，图标叠层不动，视觉上图标比行号/代码低 `view_off`（最多约 `LINE_HEIGHT=15.6px`，即一行）。

## 正确做法

- 折叠图标这类「依附行号行布局」的绝对定位元素，直接放进与行号相同的 column 滚动容器（`gutter_nodes`）中：绝对定位不占列流，不改变行距；同时会继承该容器的 `scroll_y` 偏移，天然与行号/正文同帧对齐。不要再为它单独建一个 `direction="stack"` 滚动叠层。
- 回归必须在 `viewport_frac_px > 0`（如 9.5px）下做像素断言：检查可折叠行的行带内出现图标亮像素，且下一行行带为 0；只在 `viewport_frac_px=0` 下测首行无法发现该偏移。
- 若未来要修 `lxui` 的 stack 滚动语义（让 stack 自身 `scroll_y` 影响绝对定位子节点），需单独评估所有依赖当前行为的叠层并补 lxui 层回归，不要顺手改。
