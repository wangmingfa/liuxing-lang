# Linc Git 日志面板高度展开过渡踩坑（2026-12-28）

## 现象

`<transition>` 给面板写了 `opacity=0 translate_y=14 → 1/0`，但打开时看起来没有「高度逐步变大」的展开过程：面板容器和编辑区让位尺寸一开始就是最终值，只是整块淡入/平移。

## 根因与改法

- `lxui` 的 `transition` 支持 `height`（固定像素间插值）与 `top`，但不支持 `bottom`。想底边固定向上展开，可以把 `height` 和 `top` 放进同一个 `prop`，入场目标写成 `height=0 top=${pb}`（`pb = pt + ph` 为最终底边），两者共用同一缓动进度：任意时刻 `top + height = pb` 恒定。
- 根容器加 `overflow_hidden` 裁剪未展开内容；但**不要保留根上的 `rounded`**：否则 `clip && radius > 0` 会走离屏图层（打开后每帧都为整块面板分配/合成大图层，违背之前为性能移除 `overflow_hidden` 的初衷）。把圆角岛背景挪到第一个绝对定位子节点 `<boxed absolute left=0 top=0 w_fill h_fill bg=... rounded=ISLAND_RADIUS>`，让它随根容器高度 `h_fill` 伸缩；根容器无圆角、opacity=1 时绘制走 `clip_direct` 快路径。
- 旧动画里的 `translate_y` 不要拿来当布局位移：它只影响绘制变换，不改变布局高度，也不改变命中/让位几何。改用 `height/top` 后，过渡在 layout 前改写值树样式，面板几何真正随帧变化。
- 回归不要只测「首帧与终帧像素不同」：用固定 x 的顶/中/底三个探针验证 30ms 只覆盖底部、85ms 覆盖中部但顶部未到、170ms 全到且底部像素与 30ms 一致，才能证明高度是底边锚定逐步增大的。
