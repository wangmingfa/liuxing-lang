# lxui

`lxui` 是用流星语言实现的**纯 lx UI 框架**（对齐上游 cpui 的交互模型）：提供值树组件模型、布局求解、跨帧输入与事件派发、绘制/位图/PNG、文本栈、主题、图标、无障碍语义层，以及 `ui` DSL 的标签绑定层。它不直接打开系统窗口，也不依赖具体平台窗口 API。

## 架构分层

```text
ui`<column>...` —— packages/lxui/dsl.lx（标签 → 自由函数 → Widget）
        │
        ▼
Widget 值树（widget.lx / style.lx / theme.lx / id.lx）
        │
        ├─ layout.lx      布局求解（flex / stack / grid / 浮层 / 滚动 / 缩放）
        ├─ dispatch.lx    命中测试、事件派发、焦点、快捷键、选区（配合 event.lx / response.lx）
        ├─ paint.lx       把布局树和样式画到 Bitmap（含文本、图标、图片、阴影、透明/裁剪）
        └─ damage.lx      逐帧变化面积统计与增量重绘判定
        │
        ▼
Bitmaps / PNG / 无障碍树 / 重绘结果 —— 由上层（如 lxpf 窗口、Winc）取走
```

平台事件循环与窗口呈现由上层负责：例如 `packages/winc/app.lx` 通过 `lxpf` 读事件、调用 `lxui` 的布局/绘制，再把 `Bitmap` 交给 `lxpf::present::present_frame_rgba`。

## 模块一览

| 分组 | 模块 | 说明 |
| --- | --- | --- |
| 渲染核心 | `geom.lx`、`color.lx`、`bitmap.lx`、`path.lx`、`raster.lx`、`png.lx`、`bmp.lx`、`gif.lx`、`jpeg.lx`、`webp.lx`、`svg.lx`、`pdf.lx`、`office.lx` | 点/矩形、直线 alpha 颜色、预乘 RGBA8 位图、路径、抗锯齿光栅、PNG 编解码（含滤波/压缩/调色板/低位深/16 位等）、BMP/GIF/JPEG/WebP 图片解码（未压缩 BMP 8/24/32 位；GIF87a/89a 调色板/透明/隔行/LZW/多帧静态合成；JPEG Baseline SOF0 灰度/YCbCr 与常见采样；WebP VP8L 无损、VP8/VP8X 尺寸解析与全 VP8L 动画逐帧合成，有损 VP8 像素由预览层经平台 ImageIO 解码）、安全 SVG 子集栅格化（含 `<use>/<text>/clipPath/mask` 与图层滤镜）、PDF 矢量页栅格化（含嵌入图像 XObject、`W`/`W*` 裁剪路径、Type3 与 TrueType（FontFile2 简单/复合字形、Type0/CIDFontType2，含 /W 宽度与 /CIDToGIDMap 流）嵌入字形轮廓、ExtGState 软蒙版）、Office OOXML（docx/pptx/xlsx）与 ODF（odt/ods/odp）多页分页、注册字形与嵌入图片版式栅格化 |
| 框架骨架 | `style.lx`、`theme.lx`、`id.lx`、`widget.lx`、`layout.lx` | `Style` 链式配置、亮/暗主题与运行时主题、稳定 `Id`、`Widget`/`Content`/`TextSpan` 值树、flex/stack/grid/浮层/滚动布局 |
| 交互 | `event.lx`、`response.lx`、`dispatch.lx`、`selection.lx`、`sort.lx` | 事件与跨帧 `InputState`、`Response` 结果、命中测试/派发/键盘与快捷键/焦点/选区/表格排序 |
| 绘制与资源 | `paint.lx`、`damage.lx`、`icons.lx`、`font.lx`、`raster.lx` | 控件绘制与文本/图片/图标/阴影/选区、变化面积、图标几何表、文本测量与字形缓存；`Widget::on_paint` 自绘回调队列（`PaintCmd`/`painter_fill_rect`/`painter_draw_text`/`painter_draw_line`，按节点 rect/scale 回放） |
| 文本栈 | `text.lx`、`bidi.lx`、`linebreak.lx`、`shaping.lx`、`textlayout.lx` | 字素簇、UAX #9 双向重排、UAX #14 断行、HarfBuzz 可选 shaping、折行/对齐排版 |
| 无障碍与国际化 | `accessibility.lx`、`i18n.lx` | 无障碍语义树导出、CLDR 复数子集与消息表插值 |
| 控件状态机 | `submenu.lx`、`popups.lx`、`combobox.lx`、`calendar.lx`、`tree.lx`、`control_route.lx` | 语义状态层（子菜单/提示/组合框/日历/树）与控件级路由：`route_controls` 把跨帧状态接入 `dispatch` 并回写 `Widget` 视图字段，`paint_widget` 末尾绘制候选/子菜单/提示覆盖层（对照 cpui 集成测试） |
| DSL | `dsl.lx` | `ui` 模板标签到 lxui 构造函数的绑定（约 86 个标签，含 `<rich-spans>/<span>`；`<image>` 支持 `fit`/`sampling` 属性） |
| 测试工具 | `frame/`、`tools/` | 帧断言/快照辅助与对拍脚本 |
| 示例 | `examples/` | `hello`、`dsl`、`gallery`、`catalog`、`paint_demo`、`png_demo`、`svg_demo`、`webp_demo`、`pdf_demo`、`office_demo`、`stage8_*` 等 40 余个可运行示例 |

说明：`shaping.lx` 只做 FFI 声明与纯 lx 便利层，HarfBuzz 的 `[[ffi]]` 链接由调用方提供；lxui 自身保持纯 lx。平台字体光栅结果可以通过 `paint.lx` 的字形注册接口接入。

## 快速开始

在仓库根目录（先按需 `source env.sh`）：

```sh
# 最小布局示例
./target/debug/lx run packages/lxui/examples/hello/main.lx

# ui DSL 声明式界面示例
./target/debug/lx run packages/lxui/examples/dsl/main.lx

# 绘制 / PNG / 主题 / 图标 / 阶段 8 测试移植等示例
./target/debug/lx run packages/lxui/examples/paint_demo/main.lx
./target/debug/lx run packages/lxui/examples/gallery/main.lx

# lxui 回归
cargo test -p lx --test lxui
```

### `ui` DSL 用法

lx 没有 glob import，需要逐个 `use` 用到的标签函数：

```lx
use lxui::dsl::column
use lxui::dsl::heading
use lxui::dsl::text
use lxui::layout::layout_widget

let page = ui`<column gap="12">
  <heading size="20">Hello</heading>
  <text>Welcome to lxui.</text>
</column>`
let tree = layout_widget(&page[0], 320.0f32, 200.0f32)
```

属性名全小写映射同名自由函数，`kebab-case` 映射 `snake_case`；动态子节点可用 `...${vec}` spread（`<rich-spans>...${spans}</rich-spans>` 动态 spread 已由 GC 返回临时量保活修复支持）。

## 当前状态与边界

 - 已覆盖：值树/布局/事件派发/绘制/位图与 PNG/BMP/GIF/JPEG/SVG/PDF/Office/WebP 解码与栅格化/文本栈/主题/无障碍/图标/选区和阶段 8 多项 cpui 断言移植；详情见 `../../docs/design/流星语言lxui设计-v1.md`（§7.96–§7.101 为富预览批次；§7.104 为 painter 自绘与富预览边界收口；§7.105 收口文本输入 IME/撤销重做/自动高度/滚动、富文本独立粗体字重与内边距/交互态、截断墨迹挤压/窄省略号/kerning/RTL 字形镜像；§7.131 补齐富文本逐片段链接/标签交互；§7.132 补齐自绘控件 `.ime()` 组合/提交/候选锚点；§7.133 收口富文本斜体真实字形、光标形状、hover 渐入与禁用态链接；§7.134 把子菜单/提示/组合框/日历/树状态接入控件级 `paint`/`dispatch` 路由；§7.135 收口三点窄省略号与全角标点墨迹空白判定；§7.136 收口非 ASCII 斜体占位字形与统一 `disabled` 绘制/交互/无障碍语义）。
- 已知缺口：控件级路由已接入（组合框候选/日历/树/自包含子菜单/工具提示覆盖层）；顶栏多菜单条、树虚拟化长列表裁剪、IME 组合过滤、RichText 选区高亮等更细边界未做；完整列表在 `.agents/TASKS.md`。
- 平台窗口、输入法、系统剪贴板等由 `../lxpf/README.md` 负责；桌面编辑器落地见 `../winc/README.md`。

- PDF 字体：Type3、TrueType（含复合字形）、Type0/CIDFontType2（Identity-H、CIDToGIDMap、/W、/DW）、CFF Type1C 简单字体轮廓（`/FontFile3`，含 OTTO 包装与 CID-keyed / CIDFontType0）。
