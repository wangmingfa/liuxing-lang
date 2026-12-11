# Logo

流星（Liuxing）的标志：一颗拖着三条尾迹的彗星，取"流星"的字面意象。

| 文件 | 用途 |
| --- | --- |
| `logo.svg` | 主标志，256×256、透明底，README / 文档 / 幻灯片通用 |
| `logo-badge.svg` | 深色圆角底板版（112–256 px 场景：应用图标、头像、社媒分享） |

编辑器侧的小尺寸图标（16–24 px）由同一几何派生，放在扩展里，跟主标志共用配色：

- `extensions/vscode-lx/icons/lx-dark.svg`、`lx-light.svg`
- `extensions/zed-lx/icons/lx-dark.svg`、`lx-light.svg`（由 `icon_themes/lx-icons.json` 引用）

## 配色

| 名称 | 值 | 用在哪 |
| --- | --- | --- |
| 紫 | `#7C3AED`（亮）/ `#A78BFA`（暗底） | 彗核，浅色主题用深一档保证对比 |
| 青 | `#22D3EE` | 尾迹尾部与主尾中部 |
| 天蓝 | `#38BDF8` | 主尾过渡段 |
| 底板 | `#12142B` → `#1D1038` | `logo-badge.svg` 的圆角方形底 |

## 改图注意

- 图形全部是手写 SVG（无嵌入位图、无字体依赖），改完直接用浏览器或 `qlmanage -t -s 512 -o out logo.svg` 看效果。
- 小图标是 24×24 viewBox、纯色填充、无渐变——16 px 下渐变会糊成一团。
- 新增编辑器时，请引用 `assets/logo.svg` 的几何而不是重画一份。
