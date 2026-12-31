# 流星语言 lxui 代码编辑器控件设计 v1

> 实现状态（2026-12-31）：阶段 1（公共度量/选区几何，`packages/lxui/code_editor.lx` + `metrics.lx` 委托）、阶段 2（受控组合式 `code_editor(props)` 视图、gutter/选区/高亮/引导线/caret/IME props、命中与像素回归 `code_editor_demo`）、阶段 3（Linc 编辑区绘制层切到 `lxui::code_editor`：`view/editor.lx` 只构造行/装饰/查找高亮 props，删除 `view/editor/find_paint.lx` 全局 canvas 回调，gutter/fold/action 命中与绘制共用 `lxui` 槽位几何）、阶段 4（`<code-editor>` DSL 标签、轻量有状态 `CodeEditorInteraction` 封装与滚动状态评估）与阶段 5（`code_editor` 可选内建纵/横向滚动条、`CodeEditorInteraction` 滚动条拖拽/轨道跳转/悬停与 `gallery_demo` 示例代码块接入）均已实现并合入 main。

> 本文件是**设计稿**，只回答「Linc 编辑器哪些能力收进 `lxui`、控件边界怎么切、宿主和控件各管什么状态、分几步迁移」，不改语法、不改语义、不动业务代码。
> 文中伪代码一律标 `text`，不参与 `lx check` 的编译校验；实现前以仓库当前代码为准。
> 背景：选区缝隙/重叠修复后，需要把 Linc 编辑器里已经验证过的通用能力沉淀进 `lxui`，避免 `Content::Text` 与 Linc 编辑器各写一套文本度量、选区和命中逻辑。

## 0. 结论摘要

1. **做，但不能把 `packages/linc/view/editor.lx` 原样搬进 `lxui`。** 该文件是 Linc 应用层视图总装，直接依赖 `Editor` / `Document` / 语法 tokenizer / 折叠 / 查找 / LSP inlay hints / 插件 decorations / Git 冲突与 inline blame / Linc 主题和滚动状态；原样搬入会让 `lxui` 反向依赖 Linc 的业务概念。
2. **推荐方案：在 `lxui` 新增 `code_editor` 模块，采用「受控视图控件 + 纯几何/交互助手」形态。**
   - `lxui` 管：编辑器度量、行布局、可见行视图构建、选区/插入符/当前行/行号栏/高亮层绘制、行内坐标与列/字节命中换算、选区圆角连接、滚动裁剪、渲染节点稳定性。
   - 宿主管：文档内容与编辑历史、语法高亮与 token 生成、折叠展开语义、LSP/插件/Git 装饰数据、鼠标/键盘/Vim 命令语义、最终选区与光标真值、滚动状态与滚动惯性、文件与多文档管理。
   - 第一版不把完整文档模型塞进 `lxui`，而是由宿主把**可见行窗口**和**选区/光标快照**交给控件；控件返回命中结果或纯函数计算结果，宿主再修改模型。这样 Linc 不用重写 `Document`/`Editor`/`keymap`/`vim`，其他应用也能复用渲染和几何。
3. **第一版控件用组合式 `Widget` 构建，不新增庞大的 `Content::CodeEditor` 枚举变体。** 继续复用 `rich-spans`、`boxed`、`container`、`scroll` 等 `lxui` 原生控件和 `ui` DSL；把 Linc 当前的「选区层在文本层下方、每行一个选区矩形、每行固定占位节点」策略固化到公共模块。
4. **核心约束必须保留：**
   - 连续选区按**行内整段**绘制成一个圆角/直角矩形，禁止按字素逐个叠半透明矩形；
   - 选区几何与文本绘制、命中映射必须共用同一套 mono 度量（字号、缩放、字距、`squeeze_between`、kerning、等宽 `+1px` 口径）；
   - 可见行节点数量保持稳定（每行固定占位，不因选区开始/结束增删节点），避免 Linc 曾出现的 `damage` 列表错位导致整块重绘；
   - 所有“全局画布回调”类依赖（如 Linc 的 `find_paint_*` 全局状态）改为通过控件输入数据传入，`lxui` 不做全局单例。
5. **迁移分四步：** 先抽纯几何/度量，再在 `lxui` 落地 `code_editor` 视图构建，再迁 Linc 的编辑区绘制（保持 Linc 事件处理先不动），最后逐步迁输入命中、查找高亮和可选 DSL 标签。每一步可独立提交、独立回归。

## 1. 现状：Linc 编辑器为什么好，以及它和 lxui 的差异

### 1.1 Linc 当前实现

Linc 的编辑区入口是 `packages/linc/view/editor.lx::build_editor_pane`，它不是单个控件，而是 `Editor` 状态下每帧拼出来的值树：

- 左侧行号栏：固定列宽 gutter，包含诊断标记、行号、折叠箭头、插件 action 图标，放在独立纵向滚动容器；
- 右侧编辑列：分层 stack
  - 缩进对齐线层；
  - 选区背景层：每个可见行固定一个 `boxed` 节点，未选中时为零尺寸透明占位；选中时用 `selection_line_span` 算出一行唯一的 `x0..x1`，画一个矩形并按相邻行是否覆盖决定四角圆角；
  - 查找高亮层：当前通过 `canvas` + 全局 `find_paint_*` 回调画命中；
  - 文本行层：每行一个 `rich-spans mono`，语法 token 转成 `TextSpan` 列表；语法 token 必须用 `SpanKind::Text`（只着色，不铺背景），不要用 `SpanKind::Code` 等行内装饰类型——它们会绘制 `theme.muted` 背景和内边距，盖住位于文本层下方的选区层并破坏等宽列对齐；
- 拖拽选区自动滚动：`CodeEditorInteraction::drag_autoscroll(dt)` 由宿主 tick 以秒为单位驱动；指针进入视口上下 28~72px 边缘带（上限为视口高度 1/4）时按越过深度线性放大到 960 px/s 滚动，并复用 `hit_position` 把活动端更新到新视口边缘行；`drag_autoscroll_active()` 供宿主决定是否以 16ms 间隔持续 tick；`release`/`blur` 后自动停止；gallery 在 `gallery_on_tick` 中接入，并用 `gallery_tick_last_ms` 换算并夹取 dt≤33ms；
  - 插入符：独立绝对定位 `boxed`。
- 文本度量在 `packages/linc/view/editor/metrics.lx`：`text_advance_width`、`col_at_x_in_line`、`selection_line_span` 都按 mono 口径累加 `grapheme_advance` 与 `squeeze_between`。
- 行高 `LINE_HEIGHT = 20`、字号 `EDITOR_FONT_SIZE = 13`，但当前 `text_advance_width` / `col_at_x_in_line` 把字号 13 和 `scale=1` 写死，公共化时必须改为显式参数。

因此 Linc 不会出现之前 `Content::Text` 的两个问题：

- 选区是每行**一次矩形填充**，不会因逐字素半透明叠加出现深色条纹，也不会在字距处留缝；
- 文本走 `rich-spans` / `paint_rich_text`，本来就有定制行高下的字形垂直补偿；而普通 `Content::Text` 之前缺少定制行高居中，后来已补。

### 1.2 lxui 的架构约束

- `Widget` 是值树，`Content` 是封闭枚举；新增一种通用控件可以走新 `Content` 变体，也可以先用现有 `rich-spans` / `container` / `boxed` 组合构建。
- 交互回调目前是 `fn()` 无参形式，回调无法携带任意上下文；大量业务状态由宿主每帧重建树时传入，或在 `dispatch` 中修改控件内容。
- `damage` 增量重绘依赖节点路径和内容稳定；Linc 的踩坑记录已证明跨行拖选时增删选区节点会把重绘退化成整块编辑区。
- `lxui` 已具备 `TextSpan`、mono 字距、`set_text_mono_metrics`、字形缓存、`squeeze_between`、圆角矩形、滚动条、canvas 等基础能力；缺的是把这些能力按“代码编辑器”语义组织起来的公共层。

## 2. 目标与非目标

### 2.1 目标

1. 给 `lxui` 提供可复用的代码编辑器视图控件 `lxui::code_editor`，首屏消费者是 Linc，同时可供 gallery、未来其他 IDE/日志/配置编辑器使用。
2. 统一以下逻辑，避免 `Content::Text`、`Textarea`、Linc 编辑器各维护一份：
   - 等宽文本前进宽度、字距、标点挤压与命中映射；
   - 选区按行合并、圆角连接、跨行选区；
   - 插入符、当前行背景、行号 gutter、行内装饰与高亮层；
   - 自定义行高下文本与选区/插入符的垂直居中；
   - 可见行窗口裁剪与物理/逻辑缩放换算。
3. 保持 Linc 现有功能和性能不倒退：多文档、折叠、LSP、插件装饰、Git 冲突/inline blame、查找高亮、Vim、IME、平滑滚动、拖选 FPS 和 damage 稳定性。
4. 控件 API 在 `scale=1.0/1.25/1.5/2.0` 下几何一致，不写死字号或 1x 像素。

### 2.2 非目标

- 不在 `lxui` 里实现文件读写、工作区、会话恢复、Git、终端、LSP 客户端、Vim 状态机、快捷键系统、插件系统。
- 不在第一版让 `lxui` 直接持有 Linc 的 `Document`/`Editor` 类型，也不强迫其他宿主采用 Linc 的文档结构。
- 不把 `lxui` 变成完整文本编辑器内核（撤销重做、多光标、语法解析器、增量解析都仍由宿主提供）。
- 不改 Linc 的交互行为和视觉风格；迁移以等价替换和像素/命中回归为准。

## 3. 方案比较

| 方案 | 做法 | 优点 | 问题 | 结论 |
| --- | --- | --- | --- | --- |
| A. 直接搬 `view/editor.lx` 进 `lxui` | 把 Linc 的 build_editor_pane 复制到 lxui，改 import | 快 | `lxui` 依赖 `Editor`/`Document`/syntax/find/plugin/git 等应用类型；其他场景无法用；后续 Linc 改动还要双向同步 | 否决 |
| B. 只抽选区/度量纯函数 | 把 `metrics.lx` 和选区矩形算法搬到 lxui，不提供控件 | 改动小，先消重复 | 仍然没有公共编辑器控件，绘制层/行号/高亮/滚动仍各写一套 | 作为第 1 阶段，不单独作为终态 |
| C. 受控 `code_editor` 视图 + 几何/交互助手 | lxui 提供 `CodeEditorProps` 组合式 Widget 与纯函数命中/选区/度量 API；宿主提供可见行与真值，控件负责绘制和几何 | 边界清晰、能覆盖 Linc、改动可灰度、不会把业务模型灌进 lxui | 第一版需要宿主仍保留部分事件胶水；需要设计清晰的 props | **推荐** |
| D. lxui 内建完整 `CodeEditorState` 文档模型 | lxui 自己存行、选区、光标、撤销栈，Linc 迁移到 lxui 模型 | 最像“开箱即用编辑器” | 与 Linc 现有 `Document`/session/vim/lsp/plugin 冲突大，等于重写编辑器内核；风险高 | 作为后续可选封装，不做 v1 基础 |

**推荐 C**：先把公共能力做成“宿主可控、控件负责渲染与几何”的组件，等稳定后再在 C 之上提供轻量有状态封装，不反过来绑定 Linc。

## 4. 总体设计

### 4.1 分层

```text
宿主（Linc / 示例 / 其他应用）
  ├─ 文档模型、编辑历史、语法高亮、折叠/装饰/LSP/插件数据
  ├─ 选区（anchor/cursor）、当前光标、滚动状态、查找命中
  ├─ 鼠标/键盘/Vim 语义与最终状态修改
  ▼ 生成 CodeEditorProps（可见行窗口 + 选区/光标快照 + 行装饰）
lxui::code_editor
  ├─ CodeEditorMetrics / CodeEditorColors
  ├─ geometry：text_advance_width、col_at_x、x_at_col、selection_line_span、
  │            visible row 映射、插入符/选区/命中矩形
  ├─ builder：code_editor(props) -> Widget（gutter + guides + selection + rows + highlights + caret）
  └─ optional interaction helper：pointer_drag / selection_span / hit result
  ▼ Widget 值树交给 lxui layout / dispatch / paint / damage
```

### 4.2 `lxui` 与宿主的职责边界

| 能力 | 归 `lxui::code_editor` | 归宿主 |
| --- | --- | --- |
| 文本行存储、UTF-8 字节/字符索引、编辑操作、撤销重做 | 否 | 是（Linc 的 `Document`/`buffer`） |
| 当前可见行列表的裁剪/折叠语义 | 提供可见行布局与滚动裁剪几何；不决定哪些文档行可见 | 是（根据折叠、滚动偏移决定可见行窗口并构造 `CodeLineView`） |
| 字体度量、mono 宽、字距、挤压/kerning | 是，按 `CodeEditorMetrics` 参数化 | 提供字号、行高、scale、mono 开关等配置 |
| 选区几何与绘制 | 是，按行合并成一个矩形、跨行圆角 | 提供 `anchor`/`cursor` 语义和最终选区 |
| 光标绘制、当前行背景、选区层下置 | 是 | 提供光标位置、是否显示、闪烁相位/焦点状态 |
| 语法高亮 token | 只消费 `TextSpan` 列表 | 是（tokenizer/增量解析） |
| 行号、诊断标记、折叠按钮、插件 action 槽 | 提供标准槽位布局、图标绘制、命中区域描述 | 提供每行数据、点击后的展开/折叠/插件命令语义 |
| 查找高亮、inlay hints、decorations、冲突标记 | 提供按行/范围绘制接口，接收高亮/span 列表 | 负责任何全局查找、LSP、Git/插件数据计算 |
| 鼠标命中坐标 → 行列 | 提供 `code_editor_hit_test` 纯函数/几何结果 | 根据 hit 结果执行点击、拖选、双击选词、三击选行、gutter/fold/action 动作 |
| 键盘输入、Vim、快捷键、中文 IME | 提供 IME 预编辑文本如何渲染的入口；不实现按键语义 | 是（Linc `keymap`/`vim`/`Document`） |
| 滚动条、滚轮惯性、滚动条拖拽 | 提供 `scroll_x`/`scroll_y` 裁剪与滚动条几何/绘制可选能力 | 第一版由宿主持有滚动状态并传入偏移；阶段 5 已提供可选内建滚动条（`show_scrollbar_v/h`），默认关闭以保持 Linc 现状 |
| 无障碍/复制文本 | 提供行文本/选区的可访问性文本和复制范围辅助 | 由宿主交付最终剪贴板/无障碍描述（可复用 lxui 字段） |

## 5. 数据接口设计

> 以下为伪代码，只用来固定字段语义；最终字段名以落地时仓库风格为准。所有长度默认是**逻辑像素**，绘制前按 `scale` 转物理像素；文本列以字符列（码点/字素列，宿主约定）表示，字节偏移由宿主或度量助手转换。

### 5.1 度量与配色

```text
CodeEditorMetrics {
    font_size: f32,        // 逻辑字号，例如 13.0
    line_height: f32,      // 逻辑行高，例如 20.0
    scale: f32,            // 1.0 / 1.25 / 1.5 / 2.0 ...
    mono: bool,            // 默认 true
    tab_width: usize,      // 仅用于列宽/缩进线，文本展开由宿主提供
}

CodeEditorColors {
    foreground: Color,
    muted_foreground: Color,
    selection: Color,       // 编辑区选区色，独立于 Theme.selection 可选覆盖
    current_line: Color,    // 当前行淡背景
    caret: Color,
    gutter_text: Color,
    gutter_current: Color,
    guide: Color,
    border: Color?,
}
```

- 度量必须保留 `mono` 的 `+1px` 字距口径（与 `paint_text_styled` 当前约定一致），但由 `CodeEditorMetrics` 统一计算 `effective_spacing`，避免 Linc 与 `Content::Text` 再次分叉。
- `scale` 只参与布局/绘制时换算；宿主的选区位置始终是逻辑行列，不把物理像素列写回模型。

### 5.2 可见行输入

```text
CodeLineView {
    line: usize,                  // 文档逻辑行号
    visible_row: usize,           // 视口内行序（0-based）
    text: str,                    // 该行纯文本（供宽度/命中/选区计算）
    spans: Vec<TextSpan>,         // 语法高亮渲染片段，覆盖整行
    gutter: CodeGutterRow?,       // 行号/诊断/折叠/action 槽数据
    current: bool,                // 是否当前行（用于当前行背景）
    selection: CodeRowSelection?, // 可选：宿主已算好的行选区覆盖；未提供则由控件按全局 selection 计算
    preedit: CodePreedit?,        // IME 预编辑文本/光标/是否在当前行
    inline_spans: Vec<TextSpan>,  // 行尾/行内附加装饰（inline blame 等，也可直接并入 spans）
    top_inset: f32,               // 预留：自定义行高/折叠占位
}
```

- 第一版由宿主传入**可见行窗口**（例如 Linc 的 `viewport_lines + extra` 行），控件不为全量文档建树；这与 Linc 当前按可见行生成值树一致，保证大文档性能。
- `line` 用于跨行选区圆角判断和命中回传；`visible_row` 决定绝对 top（`visible_row * line_height` 或按规则映射）。
- 折叠隐藏行由宿主不放入 `rows` 或放入空占位，选区跨行时宿主给 `selection` 与可见行上下文；控件只按相邻可见行决定圆角连接，不关心折叠语义。
- `spans` 为空时回退使用 `text` + `foreground`，降低简单使用成本。

### 5.3 选区与光标

```text
CodeSelection {
    anchor_line: usize,
    anchor_col: usize,
    cursor_line: usize,
    cursor_col: usize,
    active: bool,
}

CodeCaret {
    line: usize,
    col: usize,
    visible: bool,        // 宿主控制焦点/闪烁相位
}

CodeEditorProps {
    metrics: CodeEditorMetrics,
    colors: CodeEditorColors,
    width: f32,
    height: f32,
    scroll_x: f32,        // 逻辑像素横向滚动偏移（宿主真值，控件用于裁剪/定位）
    scroll_y: f32,        // 逻辑像素纵向滚动偏移
    rows: Vec<CodeLineView>,
    total_lines: usize,
    selection: CodeSelection?,
    caret: CodeCaret?,
    gutter: CodeEditorGutterConfig,     // 通用行号/图标槽配置
    highlights: Vec<CodeEditorHighlight>, // 查找命中/装饰范围，按行或全局行列范围
    guides: Vec<CodeEditorGuide>,        // 缩进导线（可选，宿主提供逻辑 x/区间）
    focused: bool,
}
```

- 控件绘制选区时使用 `selection` 全局行列计算每行 `CodeRowSelection`；若宿主已经提供 `row.selection`（例如自定义换行符号选区），优先使用宿主数据。
- 选区高亮必须实现为**每行一个矩形**（连续段合并后的 `x0..x1`），颜色取 `colors.selection`，先画在文本层下面。圆角规则与 Linc 当前一致：查询相邻可见行是否覆盖选区上下边缘，外露角采用 `selection_radius`，被相邻覆盖的角为 0。
- caret 绘制使用 `caret.line/col` 与同一套度量；垂直位置和文字基线共同按 `line_height` 居中。当前行背景由 `row.current` 或 `caret.line` 决定，绘制顺序：当前行背景 → 缩进线 → 选区 → 查找/高亮 → 文本行 → caret。
- 高亮范围接口统一为逻辑位置：

```text
CodeEditorHighlight {
    line: usize,
    start_col: usize,
    end_col: usize,
    background: Color,
    border: Color?,
    kind: u8,        // 0=普通命中 1=当前命中 2=装饰/冲突等，渲染样式由控件统一
}
```

- 未来若需要自定义 painter，可保留 `custom_highlights` 逃生口，但不接受全局函数回调读取隐藏状态；所有数据必须进入 props，保证 `damage` 可哈希、可重放。

### 5.4 行号栏与槽位

```text
CodeEditorGutterConfig {
    visible: bool,
    width: f32,          // 逻辑宽度；宿主可调用 measure_gutter_width 计算
    text_align_right: bool,
    show_line_numbers: bool,
    show_fold_slot: bool,
    show_action_slot: bool,
    pad_left: f32,
    pad_right: f32,
}

CodeGutterRow {
    line_number: str,
    diagnostic: u8,      // 0 无 / 1 error / 2 warning / 3 info
    fold: u8,            // 0 无 / 1 可折叠 / 2 已折叠
    action_icon: str?,   // 无 / 图标名（由宿主提供）
    action_hover: bool,
    fold_hover: bool,
}
```

- 槽位布局由 `lxui` 统一（一列诊断 + 线号右对齐 + 折叠图标槽 + action 槽），避免 Linc 自己算 `editor_gutter_width`、`fold_icon_left` 与命中区域。
- 控件提供 `code_editor_gutter_hit(props, x, y) -> CodeGutterHit`（包含 line、fold/action 区域），宿主执行折叠/插件命令。命中几何与绘制使用同一布局函数。

### 5.5 交互命中助手

```text
enum CodeEditorHitKind {
  Text,
  Gutter,
  Fold,
  Action,
  Empty,
}

CodeEditorHit {
  kind: CodeEditorHitKind,
  line: usize,
  col: usize,
  visible_row: usize,
  x_in_line: f32,
}
```

- `code_editor_hit_test(props, x, y) -> CodeEditorHit?`：先判断 gutter/fold/action，再算可见行、行列；对滚动偏移、裁剪区域、折叠行（宿主只传可见行）做统一处理。
- `col_at_x_in_line(metrics, text, x)` 与 `x_at_col(metrics, text, col)` 作为公共纯函数，Linc 的 `view/editor/input.lx` 可直接调用，删除 `metrics.lx` 里写死字号 13 的版本。
- 选区拖拽、双击选词、三击选行仍由宿主调用自己的 `Document` 语义方法；`lxui` 提供的是“命中哪个位置/哪一行/哪个槽位”的稳定几何，不替宿主决定语义。
- 如果后续提供有状态封装，可在 `code_editor` 上再包一层 `CodeEditorInteraction`：内部维护拖拽起点、点击计数、选区临时范围，产生语义动作回调；不改变本设计的宿主真值原则。

## 6. 渲染约定（必须满足）

1. **选区层在文本层之前绘制**：每行一个矩形（或合并后的连续段），不逐字素画，不重复叠加 alpha。
2. **几何共用度量**：绘制选区、绘制文本、`code_editor_hit_test` 全部调用同一组 `code_editor` 度量函数；等宽 `letter_spacing + 1`、`squeeze_between`、kerning、RTL 镜像口径一致。
3. **文本垂直居中**：`line_height` 与 `font_size` 不同时，文本行盒、选区矩形、caret 共享同一个行高基准；字形按 `(line_height - font_size) / 2` 居中（或使用统一字形度量助手），避免 Linc 代码块/编辑区的文字偏上。
4. **固定节点形状**：
   - 每个可见行至少保留固定数量的子节点（背景/选区占位、文本、可选 gutter），未选中时用零尺寸透明节点占位；
   - 拖选跨行时只改属性，不增删层级，避免 `damage` 列表错位导致整编辑区重绘；
   - 若实现为组合式 Widget，由 `code_editor` 自己保证节点顺序稳定，宿主无需感知。
5. **缩放一致**：`width/height/line_height/scroll_x/scroll_y` 是逻辑像素；绘制/命中在逻辑坐标计算后统一乘 `scale`，物理像素只用于裁剪和最终栅格。禁止在控件内部写死 `scale=1` 或固定字号常量。
6. **裁剪与滚动**：编辑列容器同时裁剪 gutter 之外区域、文本、选区、高亮和 caret；横向与纵向滚动偏移由 props 提供，控件不维护隐藏滚动状态。阶段 5 起控件提供可选内建滚动条绘制（`show_scrollbar_v/h`、`content_width`、`scrollbar_v_hot/h_hot`，复用 `lxui::scrollbar` 几何），`CodeEditorInteraction` 接入滚动条悬停/拖拽/轨道跳转；默认关闭，Linc 仍由宿主决定滚动条与滚动惯性。
7. **查找/装饰高亮不使用全局回调**：Linc 的 `find_paint_*` 全局函数改为把 `find.matches` 转成 `CodeEditorHighlight` 列表传入；控件内部按可见行裁剪绘制，不再通过 `canvas` 读全局变量。
8. **无障碍/复制**：每行 `rich-spans` 保留可访问文本；选区复制仍由宿主通过 `Document` 选区文本生成，控件不越权读写剪贴板。

## 7. 分阶段迁移计划

### 阶段 0：设计稿确认（本文件）

- 确认第 3 节方案 C、第 4 节职责边界、第 5 节字段接口和第 7 节迁移范围。
- 确认 P1–P4 拍板项（见第 8 节）后进入编码。

### 阶段 1：公共度量与选区几何进 `lxui`

- 新增 `packages/lxui/code_editor.lx`（或拆分 `code_editor/metrics.lx` + `code_editor/geometry.lx`，按体量决定）：
  - `CodeEditorMetrics`、`CodeLineView`、`CodeSelection`、`CodeEditorHit` 等公开结构；
  - `code_text_advance_width`、`code_col_at_x`、`code_x_at_col`、`code_selection_line_span`、`code_sel_span_covers`、`code_editor_hit_test`；
  - 以 `scale`、`font_size`、`line_height` 参数化，保留 mono 口径。
- Linc 先把 `view/editor/metrics.lx` 的实现改为薄包装/调用 `lxui::code_editor`，行为不变；用现有 `interaction_check` 和新增度量断言回归。
- 验收：行列命中、宽度、选区跨度在 scale 1/1.25/1.5/2、等宽/全角/挤压字符上与旧 Linc 一致。

### 阶段 2：`lxui` 落地 `code_editor(props)` 视图构建

- 在 `lxui::code_editor` 提供组合式 Widget 构建函数 `code_editor(props) -> Widget`：
  - 标准 gutter 列 + 编辑列 stack；
  - 当前行背景、缩进线、每行选区背景、文本行、高亮、caret；
  - 固定行节点占位策略，复用 `rich-spans` / `boxed` / `container`；
  - 所有颜色/度量/数据来自 props，不读取 Linc 或全局状态。
- 新增 `packages/lxui/examples/code_editor_demo`（或 gallery 一个专用页）做可复用示例与 `--verify`：
  - 选区整段均匀（无竖缝/无重叠加深）；
  - 跨行选区圆角；
  - 选区与文本垂直居中；
  - 行列点击/拖选命中；
  - scale 1/1.25/1.5/2 像素/命中；
  - IME preedit 渲染占位。
- 验收：demo `--verify` 通过；`lxui` 既有 227 文档块与 `lxui` Rust 测试不新增失败。

### 阶段 3：Linc 编辑区切换到 `lxui::code_editor`

- `packages/linc/view/editor.lx` 的绘制部分改为调用 `lxui::code_editor`：
  - Linc 继续构造 `CodeLineView`（tokenize、折叠省略、inlay hints、decorations、conflict、inline blame 等都在宿主完成，合并进 `spans`/`gutter`/`inline_spans`）；
  - selection/caret/current line 由 Linc `Document` 快照传入；
  - 查找命中由 `find.matches` 转成 `CodeEditorHighlight` props，移除 `view/editor/find_paint.lx` 的全局回调路径；
  - gutter 点击、fold 点击、插件 action 仍由 Linc `hit_test` 处理，但几何改用 `lxui::code_editor` 的 gutter hit helper。
- 保留 Linc `view/editor/input.lx` 的鼠标/Vim/keymap 语义，先只替换几何换算调用；删除 `view/editor/metrics.lx` 的重复实现。
- 回归：`interaction_check` 全过、选区拖选 FPS 不下降、跨行拖选不触发整块重绘、Linc 渲染截图与旧版比对（允许抗锯齿 1px 差）。
- 落地结果（2026-12-30）：`lxui::code_editor` 补齐 `caret_w`/`caret_h`/`caret_x_override` 宿主覆盖、gutter fold/action 语义色与 action hover 胶囊、透明当前行占位几何固定（避免选区拖选抖动触发大脏区）；Linc `build_editor_pane` 通过 `code_editor_props_new` 映射 `CodeLineView`/`CodeGutterRow`/`CodeEditorHighlight`/`CodeEditorGuide`，tokenize/折叠省略/inlay hints/decorations/conflict/inline blame/IME 预编辑仍在宿主拼好后传给 `lxui::code_editor`；删除 `find_paint.lx`；`view/editor/metrics.lx` 集中 `editor_gutter_config`/`editor_gutter_slots`，gutter/fold/action 命中统一走 lxui 槽位几何；`interaction_check`、`plugin_check`、`code_editor_demo` 与包检查全部通过。

### 阶段 4：收口与可选扩展（已完成）

- 为 `code_editor` 增加 `ui` DSL 标签 `<code-editor>`：`packages/lxui/dsl.lx::code_editor` 支持 `props="${p}"`（可再用正数 `w`/`h` 覆盖逻辑宽高与视图尺寸）、`metrics`/`colors`/`theme`（缺省 13pt/20 行高、暗色主题、480×180 的单空行空白编辑器）、通用定位/填充属性与 `style` 逃生舱；带 `props` 时与 `code_editor(props)` 渲染像素一致。同步修复 `style_attrs` 中布尔属性 `Some(false)` 落入无匹配分支的运行期 panic。
- 新增 `packages/lxui/code_editor_interaction.lx`（`CodeEditorInteraction` 轻量有状态封装）：持有文本行、选区/光标、焦点/拖拽与滚动偏移，提供 `press`/`drag_to`/`release`/`blur`、`insert_text`/`enter`/`tab`/`backspace`/`delete_forward`、`move_left/right/up/down/home/end`、`select_all`、`scroll_by`/`scroll_to`/`clamp_scroll`/`ensure_caret_visible`/`resize`、`build_props`；命中复用 `code_editor_hit_test` 与 gutter 槽位几何，`build_props` 只构造视口附近可见行窗口，`code_editor_interaction_widget` 输出受控 Widget。面向 gallery/简单示例，不接管 Linc 的 Vim/keymap/折叠/LSP/IME 语义。
- 滚动状态评估结论：**受控视图与 Linc 的滚动仍保持宿主持有偏移**（P5 不变），不改 Linc 平滑滚动、滚轮累积、滚动条拖拽与热重载状态；`CodeEditorInteraction` 为简单应用提供了一套可选的 lxui 侧滚动偏移/夹取/光标保持可见状态机。滚动条绘制与拖拽交互暂不迁入 `code_editor` 本体，待有第二个真实宿主需要内置滚动条时再以独立 props 扩展。
- 新增示例与回归 `packages/lxui/examples/code_editor_interaction_demo`（交互状态机 + `<code-editor>` 三种 DSL 用法 + 像素一致断言），`crates/lx/tests/lxui.rs::code_editor_interaction_demo_covers_stateful_editing_and_dsl` 接入定向测试。
- 踩坑记录见 `docs/pitfalls/lxui-code-editor-phase4-dsl-borrow-v1.md`（DSL 标签全 `?` 可选参数代码生成缺参、`style_attrs` 布尔 `Some(false)`、`&mut self` 借用与表达式读取冲突、示例包需 `lx.toml`/`lx.lock`）。
- 更新 `packages/lxui/README.md`、`docs/design/流星语言lxui设计-v1.md` §7.218、`PROGRESS.md` 与踩坑索引。

### 阶段 5：可选内建滚动条与 gallery 示例代码块接入（已完成）

- `code_editor.lx`：`CodeEditorProps` 新增 `content_width`、`show_scrollbar_v`、`show_scrollbar_h`、`scrollbar_v_hot`、`scrollbar_h_hot`（默认关闭、`content_width=0`），`CodeEditorColors` 增加 `scrollbar_thumb`/`scrollbar_thumb_hot`；新增 `CodeEditorScrollbars`、`code_editor_scrollbars(props)`（复用 `scrollbar_geom_vertical`/`scrollbar_geom_horizontal`，横向轨道只覆盖文本列）与 `code_editor_scrollbar_at`；`code_editor(props)` 按需在根容器末尾绘制滑块（常态 `SCROLLBAR_WIDTH`，hot 加宽，圆角胶囊），`code_editor_hit_test` 命中滚动条区域返回空文本命中。
- `code_editor_interaction.lx`：持有 `show_scrollbar_v/h`（默认 `true`）、`ScrollbarInteraction` 与 hot 轴；`hover(x,y)` 更新滑块悬停高亮；`press`/`drag_to`/`release` 优先走滚动条抓取/拖动/轨道跳转/释放，未命中时才进入文本选区逻辑；`build_props` 输出 `content_width`、显示开关与 hot 状态。
- `gallery_demo`：示例代码块由普通可选中文本改用 `CodeEditorInteraction` + `code_editor_interaction_widget`，最大视口高度 `CODE_EDITOR_MAX_H=220`，保留复制按钮/头部布局；鼠标悬停、拖选、滚动条拖拽与滚轮（优先滚动代码块，未发生偏移则回退主内容滚动）接入 `gallery_on_event`；主内容预估高度按代码块封顶高度修正；全局编辑器状态按 item id 同步，每次重绘重建控件树不重置滚动/选区。
- 回归：`code_editor_interaction_demo` 增加纵/横滚动条几何、hot 状态、滑块拖拽、轨道点击与关闭开关断言；`gallery_demo -- --verify` 改断言代码编辑器跨行拖选、滚轮偏移保持与单击不误选；`cargo test -p lx --test lxui code_editor` 3 passed、`gallery_demo` 2 passed。
- 踩坑记录见 `docs/pitfalls/lxui-code-editor-phase5-gallery-scroll-v1.md`。
- 后续修复（2026-12-31）：`build_props` 改为输出窗口内相对 `visible_row` 与 `scroll_y` 残余偏移（`scroll_y = absolute - first*lh`），绝对滚动量放 `CodeEditorProps.scrollbar_scroll_y` 仅供 `code_editor_scrollbars` 定位滑块，修复 Retina 下滚到底下方空白；gallery 代码编辑器度量透传 `ctx.scale`；代码块滚轮改为 `scroll_by(0, 0 - step)` 与主内容/侧栏同向；`code_editor_interaction_demo` 与 `gallery_demo -- --verify` 补窗口/残余偏移/滚动条绝对偏移/滚轮方向回归断言。

## 8. 需要拍板的点（默认推荐）

| 编号 | 选项 | 推荐 | 影响 |
| --- | --- | --- | --- |
| P1 | 控件形态：组合式 `Widget` 构建 vs 新 `Content::CodeEditor` 直接绘制 | **组合式构建** | 复用 `rich-spans`/布局/无障碍/damage；后续若性能需要再评估 Content 变体 |
| P2 | 文档窗口：宿主传可见行 vs lxui 持有全量文档 | **宿主传可见行** | 兼容折叠/虚拟化/大文档性能；lxui 不绑文档模型 |
| P3 | 选区/光标真值：宿主持有 + 控件计算几何 vs 控件持有状态 | **宿主持有** | Linc 现有 Document/keymap/vim/session 无需重写；控件可作为受控组件复用 |
| P4 | 查找/装饰高亮：props 列表 vs canvas 全局回调 | **props 列表** | 支持 `damage` 哈希与无全局状态复用；需要把 Linc `find_paint_*` 改造为数据转换 |
| P5 | 第一版滚动：宿主驱动偏移 vs 控件内置滚动状态机 | **宿主驱动偏移（lxui 提供几何/裁剪/可选内建滚动条）** | 不破坏 Linc 平滑滚动、滚轮累积和滚动条交互；简单宿主可开启阶段 5 内建滚动条与 `CodeEditorInteraction` |
| P6 | v1 是否包含 IME 预编辑文字渲染 | **包含 props 渲染，输入语义留宿主** | Linc IME 已有状态机，只需要公共渲染入口，避免重复画预编辑底色/下划线 |

## 9. 验收清单

- `code_editor` 选区回归：连续选区颜色逐列一致、无字距缝隙、无标点挤压重叠加深；跨行选区上下行圆角连接正确。
- 定制行高下：文本、选区、插入符在垂直方向居中，`scale` 变化不破坏。
- 命中回归：行号 gutter、fold、action、文本点击、拖选、全角/尖端挤压字符在 scale 1/1.25/1.5/2 下与旧 Linc 一致。
- 性能回归：跨行拖选不因节点结构变化导致整块重绘；Linc 编辑区 FPS/内存不低于迁移前基线。
- 兼容回归：Linc 现有 `interaction_check`、`linc` Rust 测试和 `lxui` 文档/集成测试通过；新增 `code_editor_demo --verify` 通过。

## 10. 风险与应对

- **Linc 现有视图逻辑耦合太深**：阶段 3 只切绘制层，Linc 事件/模型不动；用 props 适配器隔离，出问题可一键回退旧 `build_editor_pane`。
- **组合式 Widget 每帧重建成本**：延续 Linc 只构建可见行 + 固定节点策略；复用 token 缓存、span 合并，避免每帧重建全量行。
- **度量分叉**：所有命中/绘制/选区必须调用 `lxui::code_editor` 同一组函数；禁止 Linc 侧保留第二份 `CHAR_WIDTH`/`EDITOR_FONT_SIZE` 推导。
- **全局状态残留**：查找高亮、gutter action、decorations 都改为 props；如果短时间不能全迁，旧路径只作为 Linc 私有实现保留，不能反向进入 `lxui`。
- **API 过早固化**：第一阶段接口标记为实验性（模块内）并按实际 Linc 适配结果迭代；待 `code_editor_demo` 和 Linc 同时通过后再补 DSL 标签和公开文档。
