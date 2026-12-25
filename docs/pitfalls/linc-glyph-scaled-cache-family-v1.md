# Linc 等宽 `i`/`l` 渲染成实心粗条：字形预缩放缓存键缺字体族

## 背景与验收目标

用户反馈 Linc 编辑区 `main.lx` 里的 `print`、`hello`、`let` 显示奇怪：等宽文本中的 `i`/`l` 变成整格高的实心亮条（截图 1568×980，`print` 像 `prınt`、`hello` 的两个 `l` 是大白块）。目标是等宽 `i`/`l` 恢复 SF Mono 细竖笔与 `i` 的分离圆点，同时保留 PROGRESS 293 的预缩放缓存提速（不退回逐像素 64px 源字形采样）。

## 复现口径

```sh
mkdir -p /tmp/lincglyph2
printf 'iiiiiiii llllllll\n' > /tmp/lincglyph2/main.lx
./target/debug/lx run packages/linc -- --headless /tmp/lincglyph2/main.lx --out /tmp/lincglyph2/broken.png
```

- 旧实现（`git show a93f735:packages/lxui/paint.lx`）：编辑行强亮像素（RGB 均 >200，区域 x=209..470、y=44..68）约 328，`i`/`l` 呈 2px 宽实心条。
- 对照：临时关闭 `paint_glyph_bitmap` 预缩放快路径（`if false && target_h < ...`）后渲染 `slow.png`，`i`/`l` 字形正确（细竖笔 + 分离点/脚）。
- 修复后：`interaction_check::check_mono_glyph_families` 实测强亮像素约 160；把 `paint.lx` 回退到旧版后该断言失败，恢复修复后 `interaction_check=ok`。

## 现象与证据

- 同一进程里界面侧栏/标签先绘制 `main.lx`，`paint_text_styled` 以 family 1（SF Pro）查找并缓存 `i`/`l` 的预缩放位图。
- 编辑区等宽文本以 family 2（SF Mono，0.6em 格）查找，命中 `glyph_scaled_index(cp, bucket)` 返回的却是 family 1 条目；`GlyphEntry` 的 `gw`/`gh` 来自 mono 条目，但 `falpha` 来自 UI 条目的 `ScaledGlyph`，绘制时按 mono 格宽拉伸，窄比例字形的竖笔被拉成整格实心条。
- 其他 ASCII 字母因比例宽度接近等宽格或竖笔较宽，不明显；`i`/`l` 最窄、对比最强。

## 根因

`glyph_scaled_cache` 的键只有 `(cp, bucket)`，丢失了字形身份 `(family, weight, italic)`；同一码点在不同字体族/字重/斜体下是不同位图。另外：

1. `clear_glyph_cache` 只清 `glyph_cache`，未清 `glyph_scaled_cache`；
2. `register_glyph_em_family`/`register_color_em_glyph` 覆盖旧条目与 `GLYPH_CACHE_MAX` 淘汰时未清对应预缩放条目；
3. 预缩放快路径未应用 `shear`，斜体字形走快路径会丢失切变。

## 改动与效果

- `packages/lxui/paint.lx`：
  - `ScaledGlyph` 增 `family`/`weight`/`italic`；`glyph_scaled_index(cp, family, weight, italic, bucket)` 按完整身份匹配；`rasterize_scaled_glyph` 写回身份；
  - `paint_glyph_bitmap` 增 `family`/`weight` 参数，四类调用点传 `glyph_cache[gi].family/weight`；
  - 新增 `drop_scaled_glyph(cp, family, weight, italic)`，在覆盖注册、缓存淘汰、颜色字形替换时失效；`clear_glyph_cache` 同步 `glyph_scaled_cache.truncate(0)`；
  - 快路径条件加 `!italic`，斜体仍走 2×2 双线性 + 切变。
- `packages/linc/examples/interaction_check/main.lx`：新增 `check_mono_glyph_families`（8 个 `i` + 8 个 `l`，阈值 240；修复约 160、坏时约 328）。
- 文档：lxui README、设计稿 §7.190、PROGRESS 301、看板。

## 失败尝试与边界

- 只给 `glyph_scaled_index` 补 `family` 一层仍不够：粗体/斜体同族同码点也会串；必须带 `weight`/`italic`。
- 直接删掉预缩放缓存（始终慢路径）视觉正确但丢掉 PROGRESS 293 的矩形重绘收益，未采用。
- 预缩放位图仍是 `bucket×bucket` 对方形做双线性（目标高度定桶）后按目标格宽/高取样；当前观测的粗条来自跨族串用而非采样本身，方形桶的各向异性留待后续如需像素级贴合再调整。

## 后续可复用清单

1. 任何「按码点缓存位图/度量」的缓存，键必须包含影响位图的全部身份维度（字体族、字重、斜体、源宽高/字号桶）。
2. 覆盖注册、淘汰、清空任一入口都要同步失效派生缓存；把失效点集中在注册/淘汰函数和 `clear_glyph_cache`。
3. 快路径必须与慢路径检查同一组变换开关（斜体切变、粗体加厚、镜像），不能只看缩放比。
4. 像素回归用「真实混合场景」：先渲染界面文本（缓存 UI 字形）再渲染编辑区等宽文本，才能触发跨族缓存串用；单独渲染等宽文本不会暴露。
