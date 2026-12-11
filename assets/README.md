# Logo

流星（Liuxing）的标志：一道霓虹渐变（青→蓝→紫）的**星轨**绕成一圈，交汇处是一颗**四角星芒**，右上一颗小星点收尾——轨迹是运行，星芒是"划破边界"的那一下闪光。

原图是黑底的 AI 出图（`logo-source.png`），仓库里的其余文件都从它**派生**出来，不手改。

| 文件 | 用途 |
| --- | --- |
| `logo-source.png` | 原图（1672×941，黑底），唯一的"母版" |
| `logo.png` | 主标志，1400 px 宽、**透明底**，README / 文档 / 幻灯片通用 |
| `logo-badge.png` | 512×512 深色圆角底板版（应用图标、头像、社媒分享） |
| `gen_logo.py` | 从原图派生上面三项 + 编辑器小图标 |

## 改图只改脚本

```sh
python3 assets/gen_logo.py       # 在仓库根执行，一次重出全部文件（需要 pillow）
```

脚本做三件事：

1. **抠黑底**：以像素亮度当 alpha（`NOISE_FLOOR=12` 以下当背景），再做反预乘把颜色还原出来，倍数封顶 `UNPREMUL_CAP=4`——不封顶的话暗部噪声会被放大成一层白雾，放到浅色背景上很明显。
2. **出主图与底板**：主图按 `trim()` 的包围盒裁掉四周空白，缩到 1400 px；底板是 512 的圆角方（半径 88、底色 `#0D0F1A`），标志占 82% 宽居中。
3. **出编辑器图标**：整幅标志太宽，16 px 下只剩一条糊影，所以图标单独用 `ICON_CROP` 切**星芒核心**那块方图（原图坐标 `430,170,950,720`）。注意这个坐标是原图的，必须从**未裁剪**的图上切。

## 编辑器小图标

- `extensions/vscode-lx/icons/lx-dark.png`、`lx-light.png`
- `extensions/zed-lx/icons/lx-dark.png`、`lx-light.png`（由 `icon_themes/lx-icons.json` 引用）

两种主题都是 128×135、透明底：

- **深色主题**保留原图的青蓝紫渐变，在深底上最亮。
- **浅色主题**换成 `#2B1B84 → #0E7490`（深紫→深青）双色，按像素亮度在两色间插值——原图那种高亮青放在白底上几乎看不见。

## 配色

| 名称 | 值 | 用在哪 |
| --- | --- | --- |
| 青 | `#22D3EE` 一带 | 星轨头部、星芒中心（最亮处） |
| 蓝 | `#3B82F6` 一带 | 星轨中段 |
| 紫 | `#7C5CFF` 一带 | 星轨尾端、外圈 |
| 底板 | `#0D0F1A` | `logo-badge.png` 的圆角方形底 |
| 浅色主题 | `#2B1B84 → #0E7490` | `lx-light.png` 的双色 |

## 看效果

```sh
open assets/logo.png assets/logo-badge.png      # 直接看
python3 -c "from PIL import Image; Image.open('extensions/zed-lx/icons/lx-dark.png').resize((512,540)).save('/tmp/icon-big.png')"
```
