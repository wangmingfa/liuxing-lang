# Linc 顶栏左侧控件与标签胶囊垂直对齐 v2（island 布局）

## 现象与根因

- island 布局后，顶栏左侧交通灯、折叠按钮、`EXPLORER` 仍按窗口内容顶 `CHROME_H=36` 的一半 `CHROME_H*0.5=18` 居中；右侧标签胶囊从 `TABS_TOP=10` 起、高 `TAB_BAR_HEIGHT=28`，垂直中心在 y=24。两套基准相差 6pt：展开侧栏时两块岛分隔开不明显，折叠侧栏后交通灯紧邻标签栏，出现明显的上下错位。
- Winc 参考截图（3372×2042，2x）像素测量：交通灯红/黄/绿圆 y 40..63（圆心 51.5px），活动标签胶囊 y 26..78（中心 52px），两者中心重合。说明系统交通灯应与标签胶囊共用同一水平线，而不是单独按窗口顶居中。

## 修复

- `packages/linc/view.lx`：
  - 新增 `pub fn chrome_center_y(): f32` = `tabs_top() + TAB_BAR_HEIGHT * 0.5f32` = 24（标签胶囊中心）。
  - 新增私有 `chrome_toggle_top()` = `chrome_center_y() - CHROME_TOGGLE_SIZE * 0.5f32` = 12；`chrome_toggle_hit` 与 `build_chrome` 共用，避免渲染与命中两套公式漂移。
  - `build_chrome`：折叠按钮 top=12..36；`EXPLORER` 标题容器 top=6、h=36（中心 24）；标签胶囊几何保持 `top=10,h=28` 不变（仍位于右岛顶 6 下方 4pt）。
- `packages/linc/app.lx`：`center_traffic_lights(chrome_center_y())`（24 → 外框 y=16、x=7/spacing=20，圆心 y=24）。
- 侧栏折叠只改变水平起点（标签 `tabs_left` 从右岛内缩进变为 `CHROME_TABS_LEFT_HIDDEN=104`），不改变上述垂直坐标，因此折叠前后均保持对齐。

## 回归与验证

- `packages/linc/examples/interaction_check/main.lx`：`check_tabs_layout`/`check_immersive_chrome` 的顶栏命中与像素采样改用 `chrome_center_y()`；断言 `chrome_center_y() == TABS_TOP + TAB_BAR_HEIGHT * 0.5f32`，并断言折叠按钮命中区上下边界（中心 y ±12、±12.5）。
- 验证：`lx check packages/linc` 43 通过；`interaction_check=ok`；`lx fmt --check` 通过；真实 GUI（960×600，2x）截图测得红/黄/绿圆心与活动标签胶囊中心同在图内 y=105.5px（逻辑 y=24），折叠按钮/`EXPLORER` 与标签同排。

## 可复用结论

沉浸式顶栏进入 island 模式后，左侧控件垂直基准必须取岛内标签栏中心，不能再取窗口内容顶 `CHROME_H/2`；统一由单个几何函数产出供渲染、命中与原生交通灯调用。
