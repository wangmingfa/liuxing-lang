# Linc 设置弹窗滚动掉帧优化（v1）

## 背景与目标

用户反馈 Linc 设置弹窗内滚动「卡卡的、帧数很低」，截图 HUD 为 23 FPS（深色主题、设置→快捷键页）。目标：保持设置各页外观、几何、悬停/编辑交互与滚动条命中不变，把 2x 缩放、960×640 窗口下的设置页滚动单帧压到接近 60fps。

## 测量/复现口径

仓库内临时加入 `packages/linc/examples/perf_probe`（测完删除，不提交）：`setup_default_font()` + 200 行 lx 文件 + `open_settings()`，`scale=2.0`、960×640 窗口，`render_frame_cached` 暖帧后按 `settings_scroll_by(47)` / `42` 步进，记录 build / layout / render 毫秒与布局节点数。直接 import lxui 会因重复模块产生大量假报错，探针经 `packages/linc/view.lx` 的临时 `perf_probe_frame`/`perf_probe_save_png` 调用 `build_shell`/`layout_widget_themed`/`lxui_render_frame`；验证完已删除。

## 现象与证据

- 基线快捷键页滚动单帧约 39ms（build ~16ms、layout ~14ms、render ~9ms），即 HUD 23 FPS。拆解：`build_shell` 中编辑器约 1.7ms、其他 chrome/status 约 1.6ms、设置弹窗约 3–5ms；59 行快捷键 × 每行约 15 个控件是主因；layout 约 6ms（整树）、render 约 7ms；脏矩形只有 2 个（列表与滚动条），绘制本身已被裁剪到视口。
- 外观页基线约 33ms/帧（build 10、layout 8、render 15、节点数 463）。
- 实验：短路文本测量只省约 1ms，说明瓶颈是节点数量与整树布局（约 17µs/节点），不是文字测量。
- 第一版虚拟化（只构建视口内分组/行 + spacer 补齐高度）把快捷键页降到约 25ms（build 7–10、layout 6–7、render 7–8），仍不够 60fps。

## 根因

1. 设置列表每帧都构建并布局全部行；即使绘制被裁剪，节点构建与布局开销仍按全量行数增长。
2. 快捷键行/外观主题网格由大量小控件组成（圆角容器、富文本、图标、键帽），每行十几到几十个节点，外观页达到 463 节点。
3. `<canvas on_paint>` 在无回调路径会先画 `paint_placeholder`（不透明底色+边框），自绘 canvas 若不跳过会让整块列表底色偏移。

## 改动

- 快捷键页：`packages/linc/view/panels/settings_keys_paint.lx` 新增单 canvas 自绘列表。每帧 `settings_keys_paint_prepare` 只快照视口内分组/行到模块全局，用签名串决定 canvas revision（不变则不重绘）；`settings_keys_paint_callback` 绘制分组底/标题/分隔线、行 hover/edit 底、两色文本、编辑按钮、还原图标、键帽与录制态胶囊。方案卡仍复用 `settings_scheme_widget` 按 scroll 偏移绝对定位，空态复用 `settings_empty_widget`，搜索框/导航/滚动条/下拉命中逻辑不动。
- 外观页：`packages/linc/view/panels/settings_theme_grid_paint.lx` 将浅色/深色主题网格各自改为 canvas 自绘（tile 背景圆角、侧栏、三条圆角线、居中名称，复刻原配色与尺寸公式）；`build_settings_appearance_content` 按 `view_h/scroll`（`settings_app_visible`，上下 pad 24）裁剪不可见标题/分组/链接/字体行/界面行/背景行，节点原本绝对定位且总高固定 `SETTINGS_APP_CONTENT_H=1450`，裁剪不改变布局。
- `packages/lxui/paint.lx`：painter 指令新增 kind=4 `painter_fill_rounded_rect`、kind=5 `painter_draw_icon`（复用 `fill_rounded_rect` / `paint_icon`），`painter_replay` 补分支；`Content::Drawing` 存在 `on_paint` 时不再先画 `paint_placeholder`，仅无回调时画占位底。
- 清理：删除旧的 `settings_group_widget` / `build_settings_keys_content` 及仅为其服务的键帽控件与临时探针。

## 效果与验证

- 快捷键页滚动：约 11–13ms/帧（build 3–5、layout 2–3、render 6–7），节点约 169；scroll=0 截图与改造前逐像素一致，scroll=260 / hover / edit 仅 10 个像素差 1。
- 外观页滚动：约 8–9ms/帧（build 1–2、layout 0–1、render 5–8），节点 114–225（基线 463）；scroll=0/300/650/1000/1400 五档截图与改造前逐像素 0 差异。
- `lx check packages/linc`（88 文件通过）、`lx run packages/linc/examples/interaction_check` 输出 `interaction_check=ok`、改动 `.lx` 的 `lx fmt --check` 与 `cargo fmt --check` 干净。`Content::Drawing` 跳过 placeholder 的全局改动由 interaction_check 的终端/查找/编辑区 canvas 等断言覆盖。

## 失败尝试与边界

- 仅做视口内控件虚拟化：节点仍多、每行约 15 控件，滚动约 25ms，不足以 60fps；最终改为单 canvas 自绘。
- 自绘 canvas 若不处理 `paint_placeholder`，列表区域会整体偏色（示例中差 29 灰阶）；`Content::Drawing` 已在有 `on_paint` 时跳过占位底。
- canvas 自绘的字体尺寸沿用原 DSL 写死值（键帽 13、键位说明 `ui_text_size(11)` 等），不要把 `ui_scale` 误套到原本不缩放的尺寸上，否则像素对比会偏移。
- 外观页裁剪依赖所有内容块绝对定位且总高固定；若未来加入流式布局，需要同步更新 `SETTINGS_APP_CONTENT_H` 与 `settings_app_visible` 裁剪假设。

## 后续可复用清单

1. 设置/列表面板滚动慢先拆 build/layout/render 与节点数；节点数不降，仅裁剪绘制收益有限。
2. 静态行列表优先单 canvas 自绘 + 视口快照 + 签名 revision；交互控件仍可复用 lxui 绝对定位叠加。
3. 用 `<canvas on_paint>` 自绘前确认 `paint_placeholder` 不会铺底；需要透明/自绘底时在 Drawing 分支跳过占位底。
4. 优化后用同尺寸同状态截图逐像素对比，确认外观 0 差异，再跑 `interaction_check` 回归。
