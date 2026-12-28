# lxui 动画脏区与半透明整块填充优化（v1）

## 背景与验收目标

Linc Git 日志面板 170ms ease-out 高度展开/闭合动画（1440×900、scale=2、200 段代码文档）此前逐帧约 45–53ms（约 20 FPS），用户反馈“很卡”。目标：降低每帧绘制耗时并保持像素结果一致，动画期间只重绘变化横带，不引入漏重绘。

## 测量口径

命令：`LX_CACHE_ROOT=/tmp/linc_cache_git_perf ./target/debug/lx run packages/linc/examples/git_anim_perf/main.lx`（未跟踪的临时性能脚本，现已删除）。

每帧记录 `render_frame_cached` 总耗时、`damaged` 面积与 `active` 状态；基线：

- 静态整帧 `render_frame`：约 48–50ms。
- 动画前：45–53ms/帧，dirty ≈ 1,258,560 逻辑 px²（接近整窗 1440×900）。

## 根因

1. **脏区按整节点 look 合并**：高度过渡改写的背景/裁剪容器高度会让每个后代节点“祖先 `clip_sig` 哈希”变化，被判定全部变脏；旧/新 ink 并集形成整窗级脏矩形。
2. **半透明大圆角逐像素 SDF**：Git 日志面板 header 半透明 `foreground.alpha(0.03)` 圆角 6 宽 2856 物理 px，`fill_rounded_rect` 只在 `color.a>=1` 时走整块快路径，半透明时对每个像素做 `sqrt`；面板圆角背景同理。
3. **半透明矩形逐像素重新预乘**：`fill_rect` 内部每像素 `blend_pixel`，每次重新 `premultiplied()`。

## 改动与效果

- `packages/lxui/damage.lx`：
  - `PaintRecord` 新增 `look`/`geom`/`kind`；节点分四类：`kind=1` 纯色实心盒（无子节点、有 background、无渐变/边框/可见阴影/ring）、`kind=2` 透明裁剪结构容器、`kind=3` 透明非裁剪结构容器、其余 `kind=0`。
  - `node_look` 不再把祖先 `clip_sig` 混入节点哈希；裁剪容器自身通过 `kind=2` 的几何差反映裁剪边界变化。
  - 新增 `damage_add`/`damage_symdiff`：纯色盒/裁剪容器在 `look` 相同仅几何变化时只累加新旧矩形对称差条带外扩 8px（覆盖圆角/抗锯齿）；透明非裁剪容器不产生脏区；`kind=0` 或 `look` 变化继续按旧逻辑合并新旧 ink。
- `packages/lxui/bitmap.lx`：新增 `Bitmap::fill_over_rect`，预计算一次预乘颜色后整数数学逐像素 source-over，任意 alpha 通用；满 alpha 转 `fill_solid_rect`。
- `packages/lxui/raster.lx`：
  - `fill_rect` 内部整覆盖区对所有颜色走块填充（不透明 `fill_solid_rect`、半透明 `fill_over_rect`），亚像素边界仍逐像素 coverage。
  - `fill_rounded_rect` 整覆盖区从“仅不透明中央矩形”改为“除四个 r×r 角块外的三条互不重叠整数矩形”（中间竖条全高 + 左右中段），SDF 循环用跳段跳过整覆盖区域，只处理四角和亚像素边缘。

复测结果（同脚本/参数）：

- 动画帧耗时：open f1–f13 约 16–21ms，close f1–f10 约 12–16ms（首开帧 36ms 含新面板首次全内容绘制，close 落稳帧 32ms 含退场幽灵移除后的记录错位重绘）；整体由约 20 FPS 提升到约 50–60 FPS。
- damage 面积：open/close 中段从 886k/954k 逐帧递减到 ~350k 左右，脏矩形呈约 100–180px 高横带而非整窗。
- 像素回归：`interaction_check=ok`（含折叠、Git 动画、设置弹窗等像素断言）；`check-quick.sh linc lxui` 全绿。

## 失败尝试与边界

- 首次测量时只观察到总耗时 25–30ms 仍偏慢，临时在 `paint.lx`/`view.lx` 打点定位到半透明圆角 header/面板背景，再做 raster/bitmap 块填充才降到 16–21ms；打点已恢复。
- 记录仍按遍历下标一一对比：节点整块插入/删除（打开首帧、退场幽灵最终移除）会使后续记录下标错位，造成单帧大脏区（本轮留下的 36ms/32ms 边界）。优化方向是记录对齐/稳定路径哈希或面板专用位图缓存，暂不做，以免引入漏重绘风险。
- `fill_over_rect` 与 `fill_rounded_rect` 的整数矩形切分依赖布局几何对齐像素；亚像素坐标仍走原 SDF/coverage 路径，不会改变边缘抗锯齿。需要保持与旧版相同的像素输出时，用 `interaction_check`/`lxui` 示例与历史截图对照。

## 后续可复用清单

1. 判断动画帧脏区先看“变化的是容器几何还是内容外观”：把裁剪/纯色盒的几何差与内容 look 哈希解耦，避免容器高度动画放大成整棵子树重绘。
2. 对高频大块半透明背景，优先把 SDF 限制在四角 r×r 区域；内部整块像素用预乘整数混合，不要在像素循环里反复调用 `Color::premultiplied`。
3. 优化后必须同时跑像素回归（至少 linc `interaction_check` 与 lxui 示例），脏区优化比像素数学优化更容易出现“漏画”。
