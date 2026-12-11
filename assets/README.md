# Logo

流星（Liuxing）的标志：一条紫→青渐变的**涡旋尾迹**上压着一颗**四角星芒**——轨迹是运行，星芒是"划破边界"的那一下闪光。

| 文件 | 用途 |
| --- | --- |
| `logo.svg` | 主标志，256×256、透明底，README / 文档 / 幻灯片通用 |
| `logo-badge.svg` | 深色圆角底板版（应用图标、头像、社媒分享） |
| `logo-512.png` | 主标志的 512 px 位图，给不支持 SVG 的地方用 |
| `gen_logo.py` | 生成上面三个文件 + 编辑器小图标的脚本 |

## 改图只改脚本

所有坐标都是从 `PARAMS`（椭圆中心/半径/旋转/收尾宽度…）算出来的，**不要手改 SVG**——手改会被下一次生成覆盖。

```sh
python3 assets/gen_logo.py     # 在仓库根执行，一次重出全部文件
```

`PARAMS` 里几个关键量：`wmax` 尾迹最宽处、`grow` 出尾时向外甩的力度、`taper_in` 头部收细力度、`t0`/`t1` 起止角度。`STARS` 三行分别是主星芒和两颗小星点。

## 编辑器小图标

16–24 px 用另一组参数（更粗的环、更大的星、去掉小星点），由同一脚本生成：

- `extensions/vscode-lx/icons/lx-dark.svg`、`lx-light.svg`
- `extensions/zed-lx/icons/lx-dark.svg`、`lx-light.svg`（由 `icon_themes/lx-icons.json` 引用）

## 配色

| 名称 | 值 | 用在哪 |
| --- | --- | --- |
| 紫 | `#7C5CFF` | 尾迹起点（画面左上） |
| 蓝 | `#4C6FFF` | 尾迹中段 |
| 青 | `#22D3EE` | 尾迹末端（画面右下） |
| 星芒 | `#22D3EE` → `#5B7CFF` → `#A78BFA` | 主星与星点，比尾迹更亮，起分离作用 |
| 底板 | `#12142B` | `logo-badge.svg` 的圆角方形底 |

小图标另有一套低饱和/高对比配色（深色主题偏亮、浅色主题偏深），值见 `gen_logo.py` 里 `dark` / `light` 两组。

## 看效果

```sh
qlmanage -t -s 512 -o /tmp assets/logo.svg      # 出 /tmp/logo.svg.png
```

或直接双击 SVG，浏览器里看。
