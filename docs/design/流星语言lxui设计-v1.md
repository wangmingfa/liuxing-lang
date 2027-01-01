# 流星语言 lxui 设计 v1（用 lx + `ui` DSL 复刻 cpui）

> 本文件是**设计稿**，只回答「cpui 怎么在 lx + DSL 上复刻、先定什么、哪些要拍板」，不改语法、不改语义、不动代码。
> 文中的 Liuxing 片段一律标 `text`，TOML 标 `toml`，分层图用 `mermaid`——它们都不参与 `lx check` 的编译校验（门禁会跳过没有 `lx` 围栏的文件）。cpui 的 Rust 原文以行内代码引用，不建 `rust` 围栏。`ui`...`` 前缀、命名参数、FFI 都还没实现，无法编译。
> 现状基线：lx 侧实测于 `main` HEAD `40bb404`；cpui 侧实测于 `github.com/DEEIX-AI/cpui` 的 `dev` 浅克隆（2026-12-16 抓取，仓库 230 commits，v0.3 系列）。文中的行数、条数、行号、错误码都是当次读数，实现前请重新核。
> 诉求来源（作者 2026-12-16）：**把 cpui 这个项目用 lx + DSL 的方式百分百复刻实现**，复刻工程定名 **`lxui`**（包结构见 §4.2）。本稿的第一件事就是把「百分百」拆成可验收的口径（§2），第二件事是把 lx 当前到底差多远逐条实测（§3）。

## 0. 结论摘要

1. **cpui 不是一个 widget 库，是六个工程叠起来的一栈**。实测规模：6 个 crate、**139,078 行 Rust、394 个文件、328 个 Cargo 依赖包、449 处 `unsafe`**；对外 API 面是 **108 个导出类型 + `Ui` 的 165 个方法 + `Style` 的 93 个链式方法 + 1,022 个 `pub fn`**。所以「百分百复刻」不可能是一张任务卡，必须按层切（§1、§7）。

2. **「百分百」要先定档**，否则验收无从判定。本稿把它拆成三档：**A API/语义等价**（同名同参同返回、示例与测试可移植）——可达；**B 视觉等价**（同一字体同一字号排版结果肉眼一致）——取决于文本栈走哪条路；**C 指标等价**（28MB 内存、800×600 帧 0.1ms、10 万行滚动 0.2ms/帧、稳定帧零分配、闲置零 CPU）——**以 lx 当前后端拿不到**。**2026-12-18 已拍板：P1=C（A+B+C 全部进验收）；文本栈走 FFI（P2=A）；数值与内存走无托管 f32 数据块（P5=C）。** C 档的配套语言能力（f32、无托管数据块、优化级别/SIMD、池化与事件循环）需在阶段 -1/1 前排入。

3. **最硬的一条语言阻塞：cpui 的骨架写法在 lx 里根本写不出来。** cpui 的 children 是 `pub fn children<R>(mut self, f: impl FnOnce(&mut Ui<'a>) -> R) -> R`（`ui/container.rs:1084`），而 lx 实测 **`&mut` 不能嵌进函数类型**：`fn visit(cb: fn(&mut Ui))` 直接报 **`LX0303`**。同理 `mut self` 接收者不存在（`parser.rs:769-806` 的 `param()` 只认 `self` / `&self` / `&mut self`），生命周期参数在**词法层**就没有（`struct E<'a>` → `LX0004` 字符字面量不合法）。

4. **因此复刻的取向必须换：值树，不是闭包树。** 这恰好是 DSL 的天然形状——`ui`...`` 本来就是嵌套字面量。cpui 用闭包是为了绕开 Rust 的所有权，lx 有 GC 托管句柄，直接写「父节点把子节点 `Vec<Widget>` 当实参收下去」反而更短。**这条不是妥协，是本稿与直觉方案最大的分歧点**（§4.4、§5.4）。

5. **trait 泛型分派也写不出来，必须落成封闭枚举。** lx 实测 **类型参数上不能调用方法**（`fn twice<T: W>(x: T) { x.measure() }` → `LX0246`），且 SPEC §4.3 第 4 条明确 `dyn Trait` 是保留位、D-05 定 v0 不做。cpui 的 `pub trait Widget` + `pub struct Element<'u, 'a, W: Widget>`（`ui/widget.rs:427`）整条泛型包装链在 lx 只能改成 **`enum Widget { ... }` 分派**——实测递归枚举 + `Vec<W>` 完全可用。**这与 DSL「标签集有限、展开期无类型信息」正好契合**（DSL 稿 §1.2），代价是第三方不能自定义 widget 类型，要靠 `custom` 逃生舱（P4、§5.9）。

6. **链式 builder 可以保留，但 `Style` 必须是 struct。** 按值 `self` + `let mut s = self; s.f = v; s` 的链式写法实测跑通；而 enum 变体载荷经 `match &mut s` 写回被借用检查拦住（`LX0214` 借用的数据不可修改 / `LX0228`），所以 cpui 里凡是「链上改字段」的类型在 lx 侧一律落 `struct` + `&mut self` 或按值 self，不能是带载荷的 enum（§3 第 5 行）。

7. **回调能存，但调用要先绑局部。** `(n.on_click)()` 实测报 **`LX0250`**（代码生成只支持直接函数调用），`let f = n.on_click; f()` 实测可用。更麻烦的是**写捕获的闭包是 `fn mut`，属 Unique，不可复制**——从 `&mut node` 里 move 出来调一次，节点上就空了。长期绑定（菜单项、快捷键、托盘）建议改用 **具名 `Action` + `match` 分派**（cpui 自己就有 `action::{Action, Keymap}`，同构可搬），每帧重建的一次性回调才用闭包（§5.5）。

8. **属性→实参的映射靠「形参声明」，不靠类型推断，也不需要 schema 表。** 展开期读得到整个 `Program` 的 `FnDecl`（命名参数稿 §12 已确认这点），所以 `gap="8"` 看目标形参写的是 `i64` 还是 `f64` 决定发整数还是浮点；`align="center"` 看形参类型名拼成 `Align::Center`；`value="self.name"` 看形参是 `&mut str` 就自动补 `&mut`。**值种类直接从形参声明取，零配置。**
   - **已回填 DSL 稿（2026-12-16）**：DSL 稿 §5.4 已改成同样的「按名匹配 + 按声明决定值形态」两步，并在 §10 新增 P10/P14；旧稿里「表只留标签别名与属性改名」这条 schema 表方案已撤销。
   - **前置**：本文 §5.2 的展开形状全部假设目标形参带 `~`（`gap~: i64`），这要求《命名参数与默认值设计 v1》先落地。DSL 稿 §10 P10/P14 选 A 后，该稿已是 DSL 的硬前置，本文的 `ui` 属于同一依赖链。

9. **但 `children` 现在落不了地**：lx 的 `[a, b]` 是**定长数组**（类型写作 `[W; 2]`），实测不能当 `Vec<W>` 传参；集合初始化字面量还挂在 TASKS 的 P2。所以 DSL 展开 v1 只能发 `Vec::new()` + 逐个 `push` 的序列，或等集合字面量落地——**这一条同时撞上 cpui 的「稳定帧零分配」约束**，需要配套的跨帧缓冲复用设计（P6、§6.5）。另外 DSL 稿 §5.4 的示例 `column(gap = 8, children = [text("a")])` 在当前编译器下**不合法**，要一并修订。

10. **平台层没有纯 lx 路线**。cpui 依赖 winit / harfrust / skrifa / zeno / accesskit / fluent-\* / zune-jpeg / image-webp / miniz_oxide / memmap2，lx **没有 FFI**（`keyword()` 全表无 `extern`；`main.rs:691/740/744/1011/1734` 把 `-std=c99 -O1 -pthread`、`-lm` 写死）。这些 crate 一个都调不到，而 HarfBuzz 级别的 OpenType shaping 自己写等于先重做一遍 harfrust。**唯一现实路线是先落地《FFI 设计 v1》的阶段 0–1（target 选择器 + 分层 flags + 标量 ABI），再绑系统能力**：CoreText / DirectWrite / HarfBuzz+Cairo 或纯 HarfBuzz、Cocoa / Win32 / X11+Wayland、AT-SPI / UIA / NSAccessibility（§6、P2）。

11. **纯计算的部分确实可以用 lx 写**，而且是这轮实测里最亮的一面：布局求解、样式级联、命中测试、damage 比较、路径光栅化、alpha 混合、PNG/位图合成，全都只要 `Vec<u8>`/`Vec<f64>` + 下标写 + 递归函数，实测都能跑（`Vec<u8>` 像素缓冲逐字节写入通过）。也就是说 **139k 行里约 60% 可以 lx 化，剩下 40%（渲染后端呈现 + 平台 + 字体引擎 + 无障碍 + i18n）必须走 FFI 或明确划出范围**（§1 归属列、§7）。

12. **顺手记一个真缺陷**：闭包尾表达式是 `println(...)` 这类 unit 内建调用时，codegen 会发 `return printf(...)` 进 void 函数，`cc` 报 `-Wreturn-mismatch` 编不过（`fn visit(cb: fn(&Ui))` + `visit((x) => println(x.n))` 复现）。复刻工程会大量踩到这个形状，建议单独立项（§3 缺陷 D-1）。

## 1. 复刻对象实测：规模、分层、API 面

### 1.1 代码规模与归属判定

| crate | 行数 | 文件 | `pub fn` | 角色 | 复刻归属 |
| --- | --- | --- | --- | --- | --- |
| `cpui` | 95,081 | 244 | 1,022 | 帧模型、布局、108 类 widget、输入、主题、窗口、无障碍 | **lx 可写**（除平台/文本引擎） |
| `cpui-render` | 29,087 | 87 | 168 | CPU 光栅化、字体、shaping、排版、PNG、呈现后端 | **一半 lx、一半 FFI** |
| `cpui-desktop` | 5,450 | 32 | — | 托盘、全局快捷键、单实例、剪贴板扩展 | **FFI** |
| `cpui-icons` | 3,697 | 4 | — | 内置图标几何（`lib.rs` 3,205 行几乎全是数据表） | **lx 可写**（数据表 + SVG 路径） |
| `cpui-notify` | 2,051 | 15 | — | 系统通知（freedesktop / toast / apple） | **FFI** |
| `cpui-test` | 1,849 | 6 | — | 测试 harness、element 断言、快照 | **lx 可写** |
| 合计 | **139,078** | **394** | — | — | — |

按目录粗分 `cpui` 内部体量：`style.rs` 2,388 行 / `ui/popup.rs` 2,148 / `context.rs` 2,113 / `ui.rs` 2,090 / `app/view.rs` 1,684 / `layout.rs` 1,360 / `ui/widget.rs` 1,271 / `ui/table.rs` 1,458 / `ui/calendar.rs` 1,201 / `ui/text_input.rs` 1,149（+`editor.rs` 944）/ `platform.rs` 1,002 / `i18n`+`fluent` 相关若干。**体量前 12 个文件合计 19,877 行**（占 `cpui` 本体近 21%），是复刻的主战场。

### 1.2 API 面（「百分百」要数的东西）

| 维度 | 实测值 | 出处 |
| --- | --- | --- |
| 导出类型（widget/结果/枚举） | 108 | `crates/cpui/src/lib.rs` 的 `pub use ui::{...}` |
| `impl Ui` 方法 | 165 | `ui.rs` + `ui/*.rs` 全量扫描 |
| 返回 `Element` 的 widget 入口 | 30 | 同上（`button`/`text`/`checkbox`/…） |
| `Style` 链式方法 | 93 | `style.rs` 两个 `impl Style` 块 |
| `Element` 通用配置方法 | 33 | `ui/widget.rs`（`impl Element`） |
| `Element` 类型专属方法 | 81（共 114） | 分布在 `ui/{text,button,feedback,canvas,menu,image,...}.rs` 11 个文件 |
| `Response` 结果方法 | 18 | `ui/widget.rs`（`clicked`/`hovered`/`changed`…） |
| 平台后端 | 5 | `platform/{apple,windows,linux,android,web}.rs` |
| 示例 | 10 | `crates/cpui/examples/*.rs` |
| 集成测试 | 72 | `crates/cpui/tests/integration/` |
| 文档（含 zh-CN 镜像） | 30 | `docs/**/*.md` |

### 1.3 cpui 的运行时契约（来自 `docs/design.md`，是复刻必须尊重的东西）

- **即时模式**：每帧重建整棵接口；widget 在写下它的地方返回交互结果。
- **一帧会重建到稳定为止**：输入/布局改变状态后，同帧内重建，显示不会晚一帧。
- **闲置零成本**：无输入、无动画、无 `request_repaint` 就不建帧。
- **damage 最小化**：每个节点的输出与上一帧比较，只重画差异区。
- **稳定帧零分配**：builder 活在栈上，文本写进复用缓冲。
- **身份 = 结构位置**（父 + 类型 + 同类序号），变动的列表要 `ui.key`。
- **六条 API 原则**，其中第 4 条「**Events are return values, not callbacks**」与本稿的 DSL 取向正面冲突，处理见 §5.5。
- 指标：800×600 空闲窗口 28MB、`hello` 产物 3MB、整帧 ≈0.1ms、10 万行列表滚动 ≈0.2ms/帧。

## 2. 「百分百」的三档口径（P1 已拍板 C）

| 档 | 定义 | 怎么验收 | lx 当前 |
| --- | --- | --- | --- |
| **A API/语义等价** | 108 个导出类型、165 个 `Ui` 方法、93 个 `Style` 方法都有 lx 等价物（形状可不同，语义一致）；10 个示例可移植、72 个集成测试移植后全绿 | 移植清单逐项打勾 + 对拍脚本 | ✅ 可达，纯工作量 |
| **B 视觉等价** | 同一文本、同一字号、同一主题下截图肉眼一致（允许 ±1px hinting 差） | 快照比对（cpui-test 的 `snapshot` 同构搬过来） | ⚠️ 取决于文本栈路线（P2） |
| **C 指标等价** | 28MB / 0.1ms 帧 / 0.2ms 滚动 / 稳定帧零分配 / 闲置零 CPU | 移植 `tools/cpui-bench` + `tests/zero_alloc.rs` | ❌ 当前后端达不到（f64、GC 每帧、`-O1`、无 SIMD、无内联控制） |

**判定办法（P1=C，2026-12-18 拍板）**：A 档逐项硬验收；B 档按「像素差 ≤1px 且 SSIM ≥ 阈值」放行；C 档五项指标全部进验收（`tools/cpui-bench` + `tests/zero_alloc.rs`）。C 档需依赖 P5=C 的无托管 f32 数据块及配套优化级别/SIMD/池化能力，这些作为阶段 -1/1 前置单列。

## 3. lx 现状：复刻所需能力逐条实测

探针都是 2026-12-16 在 `main` `40bb404` 上用 `./target/debug/lx run` 实跑的，编号见附录 B。

| # | cpui 需要的能力 | lx 实测结论 | 证据 | 复刻口径 |
| --- | --- | --- | --- | --- |
| 1 | 子节点闭包 `impl FnOnce(&mut Ui) -> R` | ❌ **`&mut` 不能进函数类型** → `LX0303` | 探针 P-03 | 改**值树**：children 作 `Vec<Widget>` 实参（§5.4） |
| 2 | `pub trait Widget` + `Element<'u,'a,W: Widget>` | ❌ 类型参数上不能调方法 → `LX0246`；无 `dyn Trait`（SPEC §4.3-4、D-05） | 探针 P-04 | 改**封闭 `enum Widget`**；实测递归枚举 + `Vec` 可用（P-05） |
| 3 | 生命周期参数（`Ui<'a>`） | ❌ 词法层无 `'a` → `LX0004` | 探针 P-06 | 用不带生命周期的引用字段（实测 `struct B { r: &i64 }` 可用，P-07）或改 id 索引 |
| 4 | `mut self` 接收者 | ❌ 只认 `self`/`&self`/`&mut self` | `parser.rs:769-806` | 按值 `self` + `let mut s = self` 返回 Self（实测链式可跑，P-01） |
| 5 | enum 变体字段链式改写 | ❌ `match &mut s` 写回被拦 → `LX0214` / `LX0228` | 探针 P-08 | `Style`/builder 一律 `struct`，不用 enum 载荷 |
| 6 | 节点存回调并调用 | ⚠️ `(n.cb)()` → `LX0250`；`let f = n.cb; f()` 可用 | 探针 P-09 | 展开器统一发「先绑后调」；另登记 codegen 小缺口 |
| 7 | 写捕获的闭包存进节点 | ⚠️ `fn mut` 是 Unique，不可复制，move 出即空 | SPEC §4.1 | 一次性回调用闭包；常驻绑定用**具名 Action**（§5.5） |
| 8 | `children = [a, b]` | ❌ `[..]` 是定长数组 `[W; 2]`，不能传 `Vec<W>` | 探针 P-02/P-10 | 展开成 `Vec::new()`+`push`；或等 TASKS 的「集合初始化字面量」 |
| 9 | 数组→切片形参 | ⚠️ 传 `&[i64]` 要显式 `&[1,2,3]` | 探针 P-11 | 展开器统一补 `&` |
| 10 | 属性可选/无序（命名参数 + 默认值） | ❌ 只有设计稿，`fn f(gap: i64 = 8)` → `LX1002` | 探针 P-12 | 依赖《命名参数与默认值设计 v1》阶段 0–2 落地（P10） |
| 11 | 库 API 的方法级可见性 | ⚠️ `impl` 方法不能写 `pub`（`fn_decl(false, …)`） | `parser.rs:1104` | 可见性粒度只能到类型；复刻包内部按模块边界控制 |
| 12 | ambient/全局帧状态 | ❌ 顶层 `let mut` 在函数体内不可写 → `LX0203` | 探针 P-13 | 帧状态只能沿形参传递（值树方案不受影响） |
| 13 | 几何用 `f32` | ⚠️ `f32` 是保留位，只有 `f64` | SPEC §4.1、README 限制 9 | 现状只有 `f64`；P5=C：先补 `f32` 基础 + 无托管 `f32` 数据块（见 §6.5） |
| 14 | 调 C（窗口/字体/呈现/无障碍） | ❌ 无 `extern`、无裸指针；构建 flag 写死 | `lexer.rs:251` 关键字表、`main.rs:691/740/744/1011/1734` | 依赖《FFI 设计 v1》阶段 0–1（P2） |
| 15 | 文本语义（字素簇/归一化/完整折叠） | ⚠️ 只有简单大小写与 `White_Space` 集 | README 限制 14 | 排版层要补；或 shaping 全交给系统引擎 |
| 16 | 多线程并行光栅化 | ✅ `spawn`/`task_group`/`spawn_blocking` 已落地，但借用与泛型参数不 `share` | 教程 19 | 像素缓冲要 `unsafe share struct` 包一层（§6.4） |
| 17 | 像素缓冲就地写 | ✅ `Vec<u8>` 下标写 + `Vec::filled(n, 0)` 实测通过 | 探针 P-14 | 光栅化可直接 lx 写 |
| 18 | 递归数据树 | ✅ `enum W { Text(str), Row(Vec<W>) }` 实测可建可遍历 | 探针 P-05 | 值树基座成立 |

**缺陷 D-1**（建议单独立项）：闭包尾表达式为 unit 内建（`println`）时，codegen 发出 `return printf(...)` 进 void 函数，`cc` 报 `-Wreturn-mismatch` 编译失败。复现：`fn visit(cb: fn(&Ui)) { let u = Ui { n: 3 }; cb(&u) }` + `visit((x: &Ui) => println(x.n))`（探针 P-15）。复刻里「回调体最后一句是副作用调用」是常态，必须修。

## 4. 总体架构

### 4.1 分层

```mermaid
flowchart TD
  A["L4 应用层：用户 .lx + ui`...` DSL"] --> B["L3 DSL 展开器（编译器内 dsl::expand）"]
  B --> C["L2 框架层 cpui.lx：值树 / Style / layout / context / damage / 108 类 widget"]
  C --> D["L1 渲染层 lxr.lx：几何 / 路径 / 光栅 / 合成 / 位图 / 排版求解"]
  D --> E["L0 系统绑定 extern \"c\"：窗口 · 输入 · 呈现 · 字体引擎 · 剪贴板 · 对话框 · 无障碍"]
  C --> F["L2.5 主题与图标：theme.lx / icons.lx（数据表）"]
```

- **L0 必须是薄层**：只暴露「拿一个 surface、收事件、送帧、解码字形/度量」四类原语，其余一律上移到 lx，避免平台代码扩散（cpui 自己也把平台差异关在 `platform/` 与 `present/`）。
- **L1/L2 是 lx 化的主体**，也是「百分百」真正能量化的部分。
- **L3 由 DSL 稿负责**，本稿只做它的实例化（cpui 这一套标签/属性/语义）。

### 4.2 lx 侧包结构（对齐 `lx.toml` 本地路径依赖，C13.6）

```toml
# 框架本体包（复刻项目对外名 = 业务侧 `use` 名，作者 2026-12-16 定）
[package] name = "lxui"
[deps]
lxr   = "packages/lxr"     # 渲染：几何/光栅/合成/位图（对上游 `cpui-render`）
lxpf  = "packages/lxpf"    # 平台原语（FFI 声明 + C shim，对上游 `cpui-desktop` / `cpui-notify`）
icons = "packages/icons"   # 图标几何表（对上游 `cpui-icons`）
frame = "packages/frame"   # 测试 harness（对上游 `cpui-test`）
```

> 命名口径：**`lxui` 就是上游 `cpui` 那个 crate 在 lx 侧的对应物**（对拍关系见 §1.1 的 crate 表，不再单独保留一个 `cpui` 包名），业务代码写 `use @lxui::{App, run, Options}`；示例工程（`hello` / `gallery` / `catalog`）另建入口包依赖 `lxui`，不参与对拍命名。本包内部的文件划分（`ui.rs` + `ui/*.rs`、`style.rs`、`layout.rs` …）仍与上游逐文件对齐，对拍靠文件名而不是包名。

**依赖是单层的**（依赖自己的 `lx.toml` 不读，README 限制 17），所以 `lxui` 不能依赖 `lxr` 又让 `lxr` 依赖 `lxpf`——**L0/L1/L2 要么并成两个包，要么由入口包统一拼合**，这是排期时要落地的一条硬约束（P9）。

**首批落地（2026-12-18）**：按 P9=A 合并成**一个**普通 lx 包，初期先放在本仓库 `packages/lxui/`（独立 lx 包，自带头 `lx.toml`，不塞进编译器内嵌的 `core/`；后续若要独立仓库整目录搬走即可）。当前文件布局：

| 文件 | 层 | 内容 |
| --- | --- | --- |
| `lx.toml` / `lib.lx` | 包 | 包名 `lxui`，版本 `0.1.0` |
| `geom.lx` | L1 | `Point` / `Size` / `Rect`（copy struct）与区间运算 |
| `color.lx` | L1 | `Color`（f32 直线 alpha）与预乘换算 |
| `bitmap.lx` | L1 | `Bitmap`（预乘 RGBA8 `Vec<u8>`）、像素读写、source-over、`composite`、`changed_rect` |
| `path.lx` | L1 | `Path` 与 `PathOp`（MoveTo/LineTo/QuadTo/CubicTo/Close）、矩形/圆角矩形/圆/椭圆 |
| `raster.lx` | L1 | 抗锯齿光栅：`fill_rect`、`fill_rounded_rect`、`fill_circle`、`stroke_line`、`fill_path`（非零环绕扫描线） |
| `png.lx` | L1 | RGBA8 PNG 编码（CRC32 / Adler32 / 自适应滤波 + dynamic/fixed Huffman DEFLATE，含 16 位输出）与 1–16 位解码，纯 lx |
| `style.lx` | L2 | `Style` 链式布局/外观配置（`Sizing`/`Direction`/`Align`/`BorderStyle`/`Edges`/`Corners`/`Shadow`/`Border`/`Gradient`/`Inset`、布局类型 `Place`/`Side`/`Pin`/`PairLayout` 与 `dup`、`gaps`/`main_gap`/`grid_cols`/`grid`/`item`/`focus_ring`/`dimmed`） |
| `theme.lx` | L2 | `Theme` 亮/暗色板与尺寸（`light`/`dark`/`is_dark`/`with_accent`/`with_font_size`） |
| `id.lx` | L2 | `Id` 稳定节点标识（`root`/`from_raw`/`with_u64`/`with_i64`/`with_u32`/`with_usize`/`with_str`/`eq`/`child`，FxHash 对齐 cpui） |
| `widget.lx` | L2 | `Content`（Box/Text/Rule/Check/Radio/Switch/Drawing/Image/Custom）与 `Widget` 值树（构造器 + `child`/`key`/`measure`/`float`/`pin`/`pinned`/`line_break`/`pair_list`/`pair_row`/`wrap_leaf`/`baseline`/`scroll`/`scroll_both`/`pan`/`yields`） |
| `layout.lx` | L2 | `LayoutTree` 与 flex/stack/grid 布局求解（fit/grow/place、wrap/span、绝对定位 inset、双栏列表、float/pin、滚动偏移与按块平移、基线对齐、`breaks` 行首换行、可收缩文本叶、`float_room`、`layout_widget`/`layout_widget_scaled` 入口） |
| `paint.lx` | L2 | 绘制通道（paint pass）：`paint_widget`/`render_widget` 按 `LayoutTree` 矩形把 Widget 值树画进 `Bitmap`（背景/圆角/渐变/边框/焦点环/阴影/裁剪/透明度/缩放/滚动 + Content 形状） |
| `font.lx` | L2 | 内置 8×8 ASCII 点阵字形表（0x20–0x7E）与文本度量（`glyph_rows`/`glyph_pixel`/`text_width`/`text_height`/`grapheme_advance`） |
| `textlayout.lx` | L2 | 文本排版：`layout_lines`（像素宽度贪心折行，UAX #14 断点优先、无断点硬切、换行/空段落）与 `line_visual_order`（UAX #9 L2 行内视觉顺序） |
| `icons.lx` | L2 | 图标几何表：326 个 24×24 视图框线性图标路径（cpui-icons 313 个 + 13 个兼容名，`icon_names`/`icon_count`/`find_icon`/`has_icon`/`icon_paths`/`paint_icon`），paint 的 `Content::Image` 按名描边 |
| `frame/assertions.lx` | 测试 | 测试 harness element 断言（`count_nodes`/`texts`/`has_text`/`count_key`/`count_kind`/`count_focusable`/`count_closable`/`count_clickable`/`max_depth`、`LayoutTree` 矩形查询） |
| `frame/snapshot.lx` | 测试 | 测试 harness 位图快照（`LXSNAP 1` RLE 文本编解码、逐像素 diff、文件读写与 `check_snapshot` 三态） |
| `examples/png_demo/` | 示例 | 离屏绘制 160×120 帧 → `encode` → PNG；仅示例用本地 `[[ffi]]` C shim 写二进制文件 |
| `examples/framework_demo/` | 示例 | `Theme`/`Style`/`Id`/`Widget` 值树 + 布局求解（含双栏/浮层/角标/滚动/基线/换行/收缩叶）→ 校验矩形/像素并输出 |
| `examples/frame_demo/` | 示例 | 测试 harness：element 断言（节点/文本/key/种类/交互标记/深度/布局矩形）+ 快照编解码/diff/文件三态 |
| `examples/textlayout_demo/` | 示例 | 文本排版：像素折行/硬切/换行空段落/bidi 视觉序/对齐与混排绘制 |
| `tools/lxui-parity/`（主仓） | 验收 | 与 cpui-render 同图对拍：`scene.rs` 参考场景、`check.py` ±1px 边界容差校验、`parity.sh` 一键运行（拆分后迁至主仓，避免 lxui 仓引入 Rust） |

阶段 1 的几何/颜色/位图/合成/抗锯齿光栅/路径填充/离屏 PNG 已可跑通，端到端回归见 `crates/lx/tests/lxui.rs`。**对拍基线（2026-12-18）**：`tools/lxui-parity/parity.sh` 用 cpui-render 画同一张 `png_demo` 160×120 帧并比较，19200 像素中 249 个差异（1.30%）、最大通道差 22、非边界像素 0 差异；差异全部落在圆角矩形、圆、圆头线段、三角形路径的抗锯齿边缘，矩形/半透明叠加/合成块及所有内部像素逐字节一致。**框架骨架第一批（2026-12-18）**：`style.lx`/`theme.lx`/`id.lx`/`widget.lx`/`layout.lx` 落地，覆盖 `Style` 链式配置、`Theme` 亮/暗色板、`Id` 稳定派生、`Content`/`Widget` 值树与 flex/stack/grid 布局求解（fit/grow/place、wrap/span、绝对定位 inset），演示与集成回归见 `examples/framework_demo/` 与 `crates/lx/tests/lxui.rs`。**布局求解收尾（2026-12-18，阶段 3 第二批）**：在 `style.lx`/`widget.lx`/`layout.lx` 补齐 `PairLayout` 双栏（按比例分栏 + min/max 约束回退堆叠）、浮层 `Place`（Below/Anchored/At/Center/Fill/Edge 与 `float_room`）、`Pin` 角标、滚动偏移与按块平移（`layout_widget_scaled`）、基线对齐、`breaks` 行首换行与 `wrap_leaf` 可收缩文本叶；`examples/framework_demo/` 与 `crates/lx/tests/lxui.rs` 覆盖输出对齐。**交互骨架（2026-12-18，阶段 3 第三批）**：新增 `event.lx`（`Event`/`Key`/`MouseButton` 与跨帧 `InputState`：指针、按键、hover 链、焦点、连击计数、滚轮/键盘边沿）、`response.lx`（对齐 cpui `Response` 的 18 个结果方法 + `mark_changed`）、`dispatch.lx`（`LayoutTree::hit_test` 命中测试、`dispatch` 帧内派发：`on_*` 一次性回调、点击/Enter 取焦、Tab 焦点循环、滚轮冒泡、`run_stable` 稳定帧重建 P13=A），`widget.lx` 补 `focusable`/`closable` 与 16 个 `on_*` 构建方法；`examples/framework_demo/` 追加 8 行交互输出、`crates/lx/tests/lxui.rs` 断言同步。**绘制通道（2026-12-21，阶段 3 第四批）**：新增 `paint.lx`（`paint_widget`/`render_widget`，覆盖背景/圆角/渐变/边框/焦点环/阴影/裁剪/透明度/缩放/滚动与 Content 形状），示例 `examples/paint_demo/` 与回归同步，见 §7.24。阶段 2 文本栈（字素簇/bidi/行排版/shaping/无障碍语义）、阶段 5 六组 widget 构造函数与示例验收、`lxpf` 平台 FFI 骨架、绘制通道与内置点阵字体文本绘制、阶段 8 第一批测试 harness（`lxui::frame` element 断言 + 位图快照，见 §7.26）、阶段 3 第六批文本排版接入绘制（`textlayout.lx`：UAX #14 像素断行 + bidi 重排 + 文本对齐，见 §7.27）、图标几何表起步集（`icons.lx` + paint 按名描边，见 §7.28）、`lxpf` macOS 真实现收尾（字体度量/字形信息/剪贴板/无障碍注册与焦点，见 §7.29）、`lxpf` 平台字体光栅化（CoreText → 8-bit alpha 位图，见 §7.30）、输入控件细化第一批（Slider/RangeSlider 真实绘制，见 §7.31）、输入控件细化第二批（Progress/Spinner/Skeleton 真实绘制，见 §7.32）、输入控件细化第三批（ColorPicker/DatePicker/DateRangePicker/Calendar 真实绘制，见 §7.33）、输入控件细化第四批（TextInput/Textarea/NumberInput/Select/Combobox/TimeInput 真实绘制，见 §7.34）、展示与按钮控件细化第五批（Button/Toggle/Badge/Alert/Kbd/Empty 真实绘制，见 §7.35）、浮层与菜单控件细化第六批（MenuItem/Submenu/MenuLabel/MenuSeparator/Toast/Tooltip 真实绘制，见 §7.36）、表单与容器控件细化第七批（SidebarItem/Field/Dialog/AlertDialog 真实绘制，见 §7.37）、数据组控件细化第八批（List/KeyedList/Table/TableColumn/Tree/TreeItem/Pagination/DescriptionList 真实绘制，见 §7.38）、浮层容器控件细化第九批（Popover/Sheet/Drawer/DropdownMenu/ContextMenu/MenuBar/Menu/HoverCard/FloatingPanel 真实绘制，见 §7.39）、布局与输入容器控件细化第十批（Resizable/AvailableWidth/Segmented/Steps/Breadcrumb/ToggleGroup/RadioGroup/Tabs/Collapsible/Accordion/Form 真实绘制，见 §7.40）、图标几何表扩充第十一批（42 个常用图标，总数 60，见 §7.41）、绘制通道细化第十二批（虚线/点线边框真实绘制，见 §7.42）、通用布局容器细化第十三批（Row/Column/Flow/Grid/Stack/Card/Scroll/Overlay 真实绘制，见 §7.43）、绘制通道细化第十四批（PNG 解码与 Image 控件按路径真实绘制，见 §7.44）、绘制通道细化第十五批（Image 适配模式 Fill/Contain/Cover/None，见 §7.45）、绘制通道细化第十六批（PNG 解码补强：16-bit/tRNS/Adam7/CRC，见 §7.46）、绘制通道细化第十七批（PNG 低位深 1/2/4-bit 打包解码，见 §7.47）、绘制通道细化第十八批（Image 双线性缩放 Nearest/Bilinear，见 §7.48）、绘制通道细化第十九批（PNG 编码补强：自适应行滤波 + fixed Huffman 压缩，见 §7.49）、绘制通道细化第二十批（PNG 编码 dynamic Huffman + 哈希链 LZ77，见 §7.50）、绘制通道细化第二十一批（Image 双三次缩放 Bicubic，见 §7.51）、绘制通道细化第二十二批（PNG 编码 LZ77 lazy matching，见 §7.52）、绘制通道细化第二十三批（Image 平铺 Tile 模式，见 §7.53）、绘制通道细化第二十四批（PNG 编码自动色彩类型 灰度/RGB/RGBA，见 §7.54）、绘制通道细化第二十五批（PNG 编码调色板类型 3，见 §7.55）、绘制通道细化第二十六批（PNG 编码低位深 1/2/4 位打包，见 §7.56）、绘制通道细化第二十七批（PNG 编码灰度+alpha 类型 4，见 §7.57）、绘制通道细化第二十八批（Image Lanczos-3 采样，见 §7.58）、绘制通道细化第二十九批（Image object-position 对齐与平铺偏移，见 §7.59）、绘制通道细化第三十批（Image 平铺镜像重复，见 §7.60）、绘制通道细化第三十一批（Image 面积平均降采样，见 §7.61）、绘制通道细化第三十二批（Image sRGB 线性空间插值，见 §7.62）、绘制通道细化第三十三批（Image 解码缓存，见 §7.63）、绘制通道细化第三十四批（PNG 编码多 IDAT 分块，见 §7.64）、绘制通道细化第三十五批（PNG 编码调色板量化，见 §7.65）、绘制通道细化第三十六批（Image mipmap 三线性采样，见 §7.66）、绘制通道细化第三十七批（PNG 编码代价搜索/最优 LZ77 解析，见 §7.67）、图标几何表扩充第三十八批（新增 40 个常用图标，总数 100，见 §7.68）、绘制通道细化第三十九批（PNG 编码 16 位输出，见 §7.69）、绘制通道细化第四十批（lxui 绘制接入平台字形光栅接口，见 §7.70）、图标几何表第四十一批（移植完整 cpui-icons 313 个 + 13 个兼容名共 326 个，见 §7.71）、文本自动测量与基线 + `box_shadow` 绘制口径对齐 cpui（见 §7.73）均已落地（见 §7.2–§7.73）；尚未做：`lxpf` Linux/Windows 平台实现与平台 API 绑定（阶段 0/6，已登记 `.agents/TASKS.md` 待认领，本机不做）、108 widget 简化实现细化（Slider/RangeSlider/Progress/Spinner/Skeleton/ColorPicker/DatePicker/DateRangePicker/Calendar/TextInput/Textarea/NumberInput/Select/Combobox/TimeInput/Button/Toggle/Badge/Alert/Kbd/Empty/MenuItem/Submenu/MenuLabel/MenuSeparator/Toast/Tooltip/SidebarItem/Field/Dialog/AlertDialog/List/KeyedList/Table/TableColumn/Tree/TreeItem/Pagination/DescriptionList/Popover/Sheet/Drawer/DropdownMenu/ContextMenu/MenuBar/Menu/HoverCard/FloatingPanel/Resizable/AvailableWidth/Segmented/Steps/Breadcrumb/ToggleGroup/RadioGroup/Tabs/Collapsible/Accordion/Form 已细化，见 §7.40；通用布局容器 row/column/flow/grid/stack/card/scroll/overlay 已细化，见 §7.43）、阶段 8 测试移植第一批（cpui `layout_model.rs` 可移植断言，见 §7.72）、文本自动测量/基线 + `box_shadow` 口径修复（见 §7.73）、阶段 8 测试移植第二批（theme token 派生/`with_radius`/`compact`/`text_scale` + icons 绘制边界，见 §7.74）已落地；尚未做：阶段 8 其余测试移植（缺口已回写 `.agents/TASKS.md` 待认领池）与视觉对拍。包自身保持纯 lx，平台 FFI 等后续按 P9 的合并包分层再引入。

### 4.3 帧模型映射

| cpui 概念 | 形态（Rust） | lx 复刻形态 | 说明 |
| --- | --- | --- | --- |
| `App` trait | `fn ui(&mut self, &mut Ui)` | `trait App { fn build(&mut self): Vec<Widget>; ... }` | 返回**值树**而非往 `Ui` 里画（§4.4） |
| `Ui<'a>` | 帧内构造器 + 状态 | 不需要：DSL 展开成纯函数调用 | 省掉生命周期是最大收益 |
| `Element<'u,'a,W>` | 泛型包装 + 33 通用 / 81 类型专属方法 | `Widget` 枚举 + 统一 `with_*` 配置函数 | 见 P4 |
| `Response` | `clicked()`/`hovered()`… | 事件派发后回调；或帧返回 `Vec<Event>` | 见 §5.5 |
| `Id` | 父 + 类型 + 同类序号 | 展开期静态算（标签序列即位置） | DSL 天然给出稳定序列 |
| `Content` enum（`element.rs`） | Box/Text/Rich/Input/… | 同名 `enum Content` | 实测递归枚举可用 |
| `Style` | 93 链式方法 | `struct Style` + 按值链式（实测可行） | 属性名 = 方法名 |
| `Theme` | named colors/sizes，亮暗 + 5 灰阶 | `struct Theme` + 常量表 | 可直接搬 |
| `Action`/`Keymap` | 具名动作 + 快捷键 | `enum`/`str` 键 + `match` | 替代常驻闭包 |

### 4.4 为什么是值树（这条决定后面所有设计）

1. 语言侧写不出闭包树（§3 第 1 行 `LX0303`）；
2. DSL 稿 §1.2 已证明**展开期没有类型信息**，「按期望类型决定 children 怎么解析」做不到，只能按语法约定发固定形状——值形状最简单；
3. MoonUI 实测教训 3（DSL 稿 §1.4）：**包裹式链会换掉树的身份**，children 必须作构造参数；
4. 值树让「帧间 diff / damage」变成对 `Vec<Widget>` 的结构比较，比 Rust 侧的节点重放更好测。

代价：cpui 的「一帧内就地拿结果」变成「帧后派发」，交互结果的书写位置从声明行移到回调里（§5.5 处理）。

## 5. DSL 设计：把 cpui 写成 `ui`...``

> 语法基座沿用《DSL 设计 v1》：**sigil 前缀**、`ui`...`` 内置转换器、`#[dsl(prefix=...)]` 扩展任意 DSL、错误定位复用 `content_start`、`lx fmt` 不受影响。本稿只补「cpui 作为目标框架」的映射规则与新增拍板点。

### 5.1 标签集

| 组 | 标签（示例） | 数量 |
| --- | --- | --- |
| 文本与展示 | `text` `heading` `title` `icon` `image` `avatar` `badge` `alert` `kbd` `skeleton` `spinner` `progress` `empty` `rich-text` | 14 |
| 输入与控件 | `button` `toggle` `toggle-group` `checkbox` `radio` `radio-group` `switch` `slider` `range-slider` `color-picker` `number-input` `text-input` `textarea` `select` `combobox` `date-picker` `date-range-picker` `calendar` `time-input` `tabs` `sidebar-item` `collapsible` `accordion` `form` `field` | 25 |
| 数据 | `list` `keyed-list` `table` `table-column` `tree` `tree-item` `pagination` `description-list` | 8 |
| 浮层与菜单 | `popover` `dialog` `alert-dialog` `sheet` `drawer` `dropdown-menu` `context-menu` `menu-bar` `menu` `menu-item` `submenu` `menu-label` `menu-separator` `toast` `tooltip` `hover-card` `floating-panel` | 17 |
| 布局 | `row` `column` `flow` `grid` `grid-cols` `stack` `container` `card` `resizable` `scroll` `overlay` `separator` `spacer` `available-width` `segmented` `steps` `breadcrumb` | 17 |
| 自绘 | `canvas` `painter` `custom` | 3 |

合计 **84 个标签**——这就是 v1 要覆盖的闭合集合，与 §5.9 的 `Widget` 枚举变体逐一对应（数量按上表分组相加）。

命名规则沿用 DSL 稿 §5.4：全小写 → 自由函数；`kebab-case` → `snake_case` 函数名（`range-slider` → `range_slider`）；首字母大写 → 类型构造。**`<form>` 这类既是容器又是入口的，统一按函数**。

### 5.2 属性 → 实参（核心规则）

展开器在展开期读目标 `FnDecl` 的 `Param`，按**声明类型**决定属性值怎么发：

| 形参声明 | 属性写法 | 展开 | 备注 |
| --- | --- | --- | --- |
| `gap~: i64` / `usize` / `i32` | `gap="8"` | `gap = 8` | 整数字面量按期望类型落地（SPEC §4.1-5） |
| `w~: f64` | `w="200"` / `w="12.5"` | `w = 200.0` | 当前无 `f32`；P5=C 后统一 `f32` + 无托管数据块 |
| `wrap~: bool` | `wrap="true"` / 空值属性 `wrap` | `wrap = true` | 空值即 `true`（HTML 习惯） |
| `align~: Align` | `align="center"` | `align = Align::Center` | 按变体名大小写不敏感匹配；不中 → `LX0347` |
| `variant~: ButtonVariant` | `variant="primary"` | `variant = ButtonVariant::Primary` | 同上 |
| `color~: Color` / `str` | `color="red"` / `color="#ff0000"` | `Color::RED` / `Color::from_hex("#ff0000")` | 命名色查 `Theme`；十六进制走构造（P7） |
| `length~: Length` | `w="fill"` / `w="min"` | `w = Length::Fill` | 长度类属性接受数字 + 关键字双形态 |
| `text~: str` | `text="hi"` / 文本子节点 | `text = "hi"` | 子节点是纯文本时即内容实参（P8） |
| `value~: &mut str` | `value="self.name"` | `value = &mut self.name` | 形参是 `&mut` 才补 `&mut`；写非可变位置报常规借用错 |
| `children~: Vec<Widget>` | 元素子节点 | `children = __c0`（§5.4） | 子节点数不固定，必须走 push 序列 |
| `on_click~: fn()` | `on_click="{ do_save }"` | `on_click = do_save` | `{...}` 是 lx 表达式内插 |

三条硬约束要写进手册：属性**无序**、**可省略**（省略 = 走形参默认值，所以命名参数稿必须落地）、**值只能是字面量 / `${expr}` / `{expr}` 三种形态**之一，不接受任意 lx 语法（否则 DSL 就变成第二套表达式语法）。

### 5.3 子节点展开：值序列

```text
// 源码
ui`<column gap="8" p="16">
     <text>${app.title}</text>
     <button primary on_click="{ app.on_add }">Add</button>
   </column>`

// 展开（伪 lx，等集合字面量落地后压成一行）
let __c0: Vec<Widget> = Vec::new()
__c0.push(text(content = app.title))                  // 文本子节点即内容实参
__c0.push(button("Add", variant = ButtonVariant::Primary, on_click = { app.on_add }))
column(gap = 8, p = 16, children = __c0)
```

要点：临时名走 codegen 已有的 `_tmp{block_id}` 套路（DSL 稿 §0.9），不与用户标识符撞；`push` 序列让**声明顺序 = 树内顺序**，直接决定 §5.7 的 id；若「集合初始化字面量」（TASKS P2）先落地，展开器可发 `[a, b]` 字面量，少一半语句。

### 5.4 事件：从「返回值」翻成「回调属性」

cpui 原则 4 是 `if ui.button("Save").clicked() { … }`。值树没有返回值通道，本稿给两条并存写法：

| 写法 | 形态 | 适用 |
| --- | --- | --- |
| **回调属性**（主推） | `<button on_click="{ () => { app.count = app.count + 1 } }">Click</button>` | 一次性动作；闭包每帧重建，`fn mut` move 出即调，符合即时模式 |
| **具名动作**（常驻） | `<button action="save" icon="disk">Save</button>` + `fn actions(a: Action) { match a.name { "save" => … } }` | 快捷键、菜单项、托盘；规避 `fn mut` 不可复制（§3 第 7 行） |

`on_*` 全集按 cpui 的 `Response` 字段与内容映射，属性名按 HTML 习惯取（`on_blur` ← `lost_focus`、`on_input` ← `changed`、`on_dblclick` ← `double_clicked`）：`on_click` `on_secondary_click` `on_middle_click` `on_dblclick` `on_hover` `on_focus` `on_blur` `on_change` `on_submit` `on_paste` `on_close` `on_drag_start` `on_drop` `on_sort`。属性值既给 `{闭包表达式}` 也给 `{函数名}`；未知 `on_*` → `LX0348`。

**代价要讲清**：值树 + 回调使「同帧内先点再改后面的 widget」这类 cpui 语义（一帧重建到稳定）需要框架侧显式实现——`build` 后跑事件派发，若状态变了就**重跑 `build` 直到稳定或上限 N 次**。这条要落成框架规则（P13），否则行为与 cpui 不一致。

### 5.5 条件、循环、片段

- 插值仍是 `${expr}` / `{expr}`，`${}` 里可写任意 lx 表达式（DSL 稿 P11=B）。
- **子节点位置的 `${}` 必须是 `Widget` 或 `Vec<Widget>`**：后者按序列 spread 进 children（`LX0349` 检查元素类型）。这样 `<for>`/`<if>` 这类指令标签在 v1 就不必新增——用 `${app.items.map(...)}` 即可。若作者希望保留 XML 风格的 `<for item="x" in="xs">`，本稿倾向**不做**（第二套控制流语法，且与「语义由前缀承载」冲突），P3 已拍板 A：不做。
- **单根约束**：DSL 稿 P4 定「恰好一个根元素」。`App::build` 返回 `Vec<Widget>` 时用户天然想写多根。选项：A 放松为「根可以是片段」；B 要求显式 `<stack>`/`<fragment>` 包裹。**推荐 A**（UI 场景比 XML 数据场景更需要片段；`Vec<Widget>` 作产物比 `Vec<XmlNode>` 自然），2026-12-18 已按推荐 A 定，并同步修订 DSL 稿 P4。

### 5.6 id / key

cpui 的 id = 父 + 类型 + 同类序号。展开期已知标签序列，所以：

- 静态标签：展开器直接把「第 k 个同类」编进构造调用（`button_n = 1`），零运行时成本。
- 插值产生的子树：`${expr}` 展开时包一层 `keyed(id = <expr-hash>, inner)`，对应 cpui 的 `Ui::key`；**列表项必须写 key**，否则 `LX0350` 告警（W 级），因为帧间 damage 与焦点会错乱。

### 5.7 样式：属性、命名样式与 CSS-ish 逃生舱

- 93 个 `Style` 方法即 93 个属性名，一一对应（`p` `px` `gap` `w` `min_w` `justify` `items` `bg` `rounded` `border` `shadow` `opacity` `flex_row` …）。
- 容器入口（`row` `column` `stack` `grid` `container` `card`）的形参表带全部布局类属性；控件入口的 `Element` 类属性（`w` `bg` `rounded` `tooltip` `disabled` …）由统一的 `style~: Style` 实参承载。
- 命名样式：`class="primary"` → 查 `Theme` 的命名样式表（cpui 的 theme 就是 named colors/sizes 集合）。**`class` 是运行时查表，不是编译期展开**——因为它依赖状态（亮/暗、密度），而展开期没有类型信息也读不到运行态。
- 不做 CSS 文件解析（那是 `css`...`` 前缀该干的事，属 L3 用户 DSL，列 §9 不做项）。

### 5.8 一个完整样例（counter）

```text
use @lxui::{App, run, Options}

copy struct Counter { count: i64, name: str }

impl App for Counter {
    fn build(&mut self): Vec<Widget> {
        ui`<column p="24" gap="12">
             <heading>${d`Clicked ${self.count} times`}</heading>
             <button primary on_click="{ () => { self.count = self.count + 1 } }">Click</button>
             <text-input value="self.name" placeholder="Name"/>
             <progress w="200">${self.count as f64 / 10.0}</progress>
           </column>`
    }
}

fn main(): Result<(), Error> { run(Options::new(), Counter { count: 0, name: "" }) }
```

注：`App::build` 的形状就是 §4.3 定的那个（返回**值树**，不接 `Ui`）；`self.count = self.count + 1` 写在闭包里 → 该闭包是 `fn mut`，`button` 每帧重建、move 出即调，符合语义（§3 第 7 行）；`value="self.name"` 展开成 `value = &mut self.name`，实测 `&mut 结构体字段` 作实参合法（探针 P-16）；`copy struct` 只是示例取值——实际带 `str` 字段的 `copy` 要过 §3 第 5 行那条字段可复制校验。

### 5.9 自定义 widget 与第三方扩展

封闭枚举（P4）意味着第三方不能加 `<my-widget>`。三条出口：

1. `<custom>` 标签 → `custom(content = ..., paint = ...)`，对应 cpui 的 `Ui::custom` / `custom_area`；
2. 用户用 `#[dsl(prefix = "myui")]` 注册自己的展开器，把标签映射到**自己 package 里的函数**（DSL 稿 §7）——不碰 cpui 的枚举；
3. 框架侧预留 `Widget::Ext(handle)` 变体，装运行时构造的节点（**只在需要时开**，会削弱穷尽性检查，见 P4）。

### 5.10 新增错误码（建议 LX0346–LX0359）

码段实况（2026-12-16 复核 `main`）：`LX0301`–`LX0332` 已被 FFI 与属性占用，`LX0336` 是 parser 语句分隔；`LX0333`–`LX0335`、`LX0337`–`LX0339` 虽空但**不再分配给本题**。DSL 稿已整体后移到 `LX0360`–`LX0369`，命名参数稿占 `LX0340`–`LX0345`。**本稿 346 起段仍然有效**：

| 码 | 触发 |
| --- | --- |
| `LX0346` | `ui` 标签的属性在目标形参表里不存在 |
| `LX0347` | 属性值无法映射到声明的枚举变体 |
| `LX0348` | 未知事件属性 `on_*` |
| `LX0349` | 子节点插值的类型不是 `Widget` / `Vec<Widget>` |
| `LX0350` | （W 级）列表插值缺 key |
| `LX0351` | 属性值不是字面量 / `${}` / `{}` 三形态之一 |
| `LX0352` | `value=` 之类的绑定目标不是可变位置 |
| `LX0353` | `class` 名在 `Theme` 里查不到（若延后到运行时则改报运行期消息） |
| `LX0354` | `ui` 前缀内出现 DOCTYPE/命名空间（沿用 DSL 稿 `LX0364` 口径） |

**落地状态（2026-12-19）**：`LX0346`–`LX0352` 已在通用 `ui` 转换器拆出（`crates/lx/src/dsl.rs`，口径见 DSL 稿 §8.2.1）：未知属性 `LX0346`、枚举值不匹配 `LX0347`、未知 `on_*` `LX0348`、子节点/`children` 类型不匹配 `LX0349`、属性值形态不匹配 `LX0351`、`&mut str` 绑定目标不是位置 `LX0352`。`LX0350`（列表插值缺 key，W 级）与 `LX0353`（`class` 在 `Theme` 里查不到）要等 lxui 运行时接线，暂不发射；`LX0354` **不再使用**——`ui` 的单冒号标签与 DOCTYPE/命名空间继续报 `LX0364`（本稿原表已注明「沿用」）。

## 6. 渲染层与平台层：只有一条现实路线

### 6.1 依赖 → 系统等价物 → 复刻策略

| cpui 依赖 | 用途 | 体量 | lx 复刻策略 |
| --- | --- | --- | --- |
| `winit` | 窗口、输入、事件循环 | 跨 5 平台 | **FFI**：Cocoa / Win32 / X11+Wayland，或先绑 `cpui-desktop` 需要的最小子集 |
| `harfrust` | OpenType shaping（GSUB/GPOS） | 数万行 | **FFI 绑 HarfBuzz**；自研列为不做项 |
| `skrifa` | 字体二进制读取 | 大 | **FFI 绑 CoreText/DirectWrite/FreeType**；sfnt 最小子集可 lx 写 |
| `zeno` / `unicode-bidi` | Bidi | 中 | 可 lx 写（算法封闭、纯计算）；或绑系统 |
| `unicode-segmentation` | 字素簇 | 小 | **lx 可写**（表 + 状态机），是文本正确性的最小刚需 |
| `accesskit` + `accesskit_winit` | 无障碍树 | 大 | **FFI** 三套（AT-SPI / UIA / NSAccessibility）；建议后置（P11） |
| `miniz_oxide` / `zune-jpeg` / `image-webp` | 图片解码 | 中 | PNG/DEFLATE **lx 可写**；JPEG/WebP 建议 **FFI** 或 v1 砍 |
| `memmap2` | 字体文件映射 | 小 | FFI（`mmap`/`MapViewOfFile`） |
| `fluent-*` + `unic-langid` | i18n | 中 | 表 + 插值 **lx 可写**（简化口径）；复数规则用 CLDR 子集（P12） |
| `softbuffer` | 呈现 | 小 | FFI（`IOSurface` / `ANativeWindow` / Wayland shm / DIB） |

### 6.2 能力表（允许 / 禁止）

| 能力 | v1 | 理由 |
| --- | --- | --- |
| lx 写布局、样式级联、命中、damage、alpha 混合、路径填充 | ✅ 允许 | 纯计算，实测原语够用 |
| lx 写 PNG 解码 + 位图缩放 | ✅ 允许 | DEFLATE 可实现，`Vec<u8>` 写入够用 |
| lx 自研 OpenType shaping | ❌ 禁止（划出范围） | 等于重做 harfrust；且无法保证 B 档视觉等价 |
| 直接调系统窗口/剪贴板/文件对话框/托盘 | ✅ 允许（经 FFI） | 唯一通路 |
| `Ptr<T>` 之外持有外部内存 | ❌ 禁止 | 外部内存不属托管堆，必须 `defer` 释放（FFI 稿既定护栏） |
| FFI 对象跨线程 `share` | ❌ 禁止（默认） | FFI 稿既定：指针默认不 share |
| 像素缓冲跨线程并行 | ⚠️ 需 `unsafe share struct` | 教程 19.1 唯一手写入口 |
| SIMD / 手写内联汇编加速 | ❌ v1 不做 | 后端只发 C99；P1=C 后作为 C 档配套另立设计（需要手写 C 内核时走 FFI） |

### 6.3 构建与跨平台（当前工程里根本没有）

复刻会**立刻**需要 FFI 稿 §6 的那套东西，不是将来：`.dylib`/`.framework`/`.lib` 链接、`-framework Cocoa`、`pkg-config`、MSVC 方言、`--target` 选择、参数进缓存键。现在 `main.rs` 五处写死 `-std=c99 -O1 -pthread` 与 `-lm`，任何平台后端一进来就崩。**顺序上必须「先构建配置，再 extern 声明」**（沿用 FFI 稿摘要 1）。

### 6.4 线程与 `share`

cpui 的「大重绘摊到多线程」在 lx 侧要求：`Bitmap` 这类像素缓冲是可跨线程的托管对象——`Vec<u8>` 不 share，得 `unsafe share struct Canvas { px: Vec<u8> }` + 作者保证不重叠写。区域划分（按行带切）是不重叠的天然方案，建议框架就按 **strip 并行**设计，避免锁。

### 6.5 零分配与帧预算（C 档欠的账）

lx 的 `Vec`/`str` 都走 GC 托管堆，每帧重建值树 = 每帧垃圾。可缓解但不等于达标：

- **跨帧复用**：把 children 的 `Vec` 池化（`Context` 持 `Vec<Vec<Widget>>` 空闲栈）；
- **避免 `str` 拼接**：文本一律走 `(Range<u32>)` 索引 + 共享大缓冲（cpui 的 `element.rs` 正是 `text: Range<u32>`，lx 可直接照搬）；
- **`f64` 替代 `f32`** 让几何体内存翻倍——是 C 档的主要差距之一；
- **`-O1` + 无内联控制**：光栅化内循环性能与 C 版不可比。

结论（2026-12-18 拍板 P1=C、P5=C）：上述池化、共享缓冲与无托管数据块都升级为**达标项**。需单开语言能力：补 `f32` 基础 +「无托管 `f32` 数据块」；另需把后端 `-O1` 改为可配 `-O2/-O3`、按需引入 SIMD 或经 FFI 调手写 C 内核、事件循环阻塞等待（闲置零 CPU）。这些在阶段 -1/1 前排期；语言侧设计见《流星语言 f32 与无托管数据块设计 v1》（`流星语言f32与无托管数据块设计-v1.md`）。

## 7. 分期落地（成本从低到高，每阶段都要能独立验收）

| 阶段 | 内容 | 前置 | 验证 | 量级 |
| --- | --- | --- | --- | --- |
| **-1 语言前置** | 修 D-1；P1–P14 已定（2026-12-18）；补 `LX0346+` 段占位；P5=C：`f32` 基础 + 无托管 `f32` 数据块设计（已出稿《流星语言 f32 与无托管数据块设计 v1》，待 P1–P8 拍板） | 本稿拍板 | 探针全部转绿或明确绕行；f32/无托管数据块设计稿定稿 | 中–大 |
| **0 FFI 地基** | FFI 稿阶段 0–1：target 选择器 + 分层 flags + 标量 ABI + `Ptr<T>` | 《FFI 设计 v1》 | C 侧 hello 窗口 + 送一帧纯色 | 大 |
| **1 渲染核心** | `lxr`：几何/路径/光栅/alpha/合成/`Vec<u8>` 位图；离屏出 PNG | 阶段 0（png 可选 FFI） | 与 cpui-render 同图对拍像素 | 大 |
| **2 文本** | 字素簇（lx 写）+ shaping（FFI）+ 行排版 + bidi | 阶段 0–1 | 样例段落逐行盒与 cpui 一致（B 档） | 大 |
| **3 框架骨架** | `Style`(93) / `Content` / 布局求解 / `Id` / damage / `Response` 派发 / 稳定帧重建规则 | 命名参数 + 集合展开 | 静态布局快照对拍、单测 | 大 |
| **4 DSL 内置映射** | `ui`...`` + §5.2 映射 + children 展开 + 错误码 | DSL 稿阶段 1–2（含其「前置 B：命名参数 + 参数默认值」，2026-12-16 拍板后为硬前置） | `<column><text>a</text></column>` 展开产物正确（命名形状 `column(gap = 8, children = kids)`）；负向报 `LX0346–0352`；缺属性走形参默认值不报错 | 中 |
| **5 widget 全量** | 108 个导出类型（落到 §5.1 的 84 个标签 + 配置/结果类型），按六组顺序推（布局→文本→输入→浮层→数据→自绘） | 阶段 3–4 | 每组一张对拍表；`gallery` 可跑 | **最大**（≈数万人时） |
| **6 平台外围** | 剪贴板 / 文件对话框 / 托盘 / 通知 / 全局快捷键 / 单实例 / 多窗口 | 阶段 0 | 桌面用例逐条手测 | 中–大 |
| **7 无障碍 + i18n + 图标** | AccessKit 等价、`t!` 等价、图标几何表移植 | 阶段 2、6 | 屏幕阅读器冒烟；`icons` 示例全量渲染 | 中 |
| **8 测试与验收** | 移植 `cpui-test` harness + 72 集成测试 + 10 示例 + `tools/cpui-bench` | 全部 | A 档清单 100%、B 档快照、C 档五项全部达标（P1=C） | 中 |

**关键路径**是阶段 0（FFI）与阶段 2（文本）；**工作量墙**是阶段 5。P1=C 已拍板，排期按完整 0–8 推进；做完 0–4 得到可用 UI DSL 前端仍可作为一个里程碑。

### 7.1 阶段 2 第一批落地（2026-12-19，字素簇）
- `packages/lxui/text.lx` 新增 `graphemes(str): Vec<str>` 与 `grapheme_count(str): usize`，按 UAX #29 扩展字素簇规则子集切分，纯 lx、不动 `core`。这与《Unicode 字符串设计 v1》§4.6 不冲突：core 保持码点级口径（`chars()`/`len_chars()`），字形簇由 lxui 包这一「第三方库」提供。
- 覆盖规则：GB3（CR×LF）、GB4/5（Control/CR/LF 断）、GB6–8（韩文 L/V/T）、GB9（×Extend/ZWJ）、GB9a（×SpacingMark）、GB9b（Prepend×）、GB11（ExtPict Extend* ZWJ × ExtPict）、GB12/13（RI 偶数配对）。旧 GB10（ExtendnumLet）在 UAX #29 2022 版已移除，不含。
- **属性表是子集，非完整 ~1400 条**：Extend 覆盖常见组合标记块 + 变体选择符 + emoji 修饰子；ExtPict 覆盖主流 emoji 块；SpacingMark/Prepend 仅少量常见码点。不处理 GB9c（Indic conjunct break）、不处理 emoji 标签序列细拆。要完整合规应换正式属性表 + 生成器，不靠手扩区间。
- 踩坑：`is_control` 最初把 U+200D（ZWJ）纳入 `200B..200F`，GB5 直接断开导致 emoji ZWJ 序列被拆成单码点；ZWJ 的 GCB 属性是 `ZWJ` 非 `Control`，已排除。回归锚点：`zwj_family=[5]`（👨‍👩‍👧 五码点一簇）、`zwj_extend=[4]`（ExtPict+Extend+ZWJ+ExtPict 一簇）。
- 示例 `packages/lxui/examples/text_demo/`（逐簇打印码点数，全 ASCII 便于断言）；回归 `crates/lx/tests/lxui.rs::text_demo_grapheme_clusters_match_uax29_subset`。
- 后续：阶段 2 剩余的字形 shaping（FFI HarfBuzz）、行排版、bidi 仍未做，本批只解决「按用户感知切字符」。

### 7.2 阶段 2 第二批落地（2026-12-19，bidi 双向文本）
- `packages/lxui/bidi.lx` 新增 `bidi_reorder(cps, base_level): Vec<i64>`（返回视觉顺序的码点下标）、`bidi_levels(cps, base_level): Vec<i32>`（resolved level，X9 移除为 -1）、`bidi_str(s, base_level): str`（便利 API）。纯 lx、不动 `core`，对齐 §6.1「`zeno`/`unicode-bidi` 可 lx 写（算法封闭、纯计算）」的路线。
- 覆盖 UAX #9（Revision 52 / Unicode 18.0）：X1–X10 显式格式（LRE/RLE/LRO/RLO/PDF + LRI/RLI/FSI/PDI）、W1–W7 弱类型、BD16+N0 括号对、N1–N2 中性、I1–I2 隐式 level、L1–L2 行内重排。方向属性表为区间表，覆盖全部 19 个 Bidi_Class 的常用区间；无归属码点按 ON（UAX #9 对标点/符号默认），字母列明确 L 区间。
- **边界（不虚标完整）**：auto 段落方向（P2/P3）不做，`base_level` 由调用方显式传 0/1；ES/ET/CS 数字分隔符按 W6 归 ON，不细分（官方 91622 例中 37 例涉及）；深层嵌套 isolate + 跨 isolating run sequence 的括号配对不覆盖（官方 12 例）；多层嵌套括号（3 层以上同层）不保证（随机 300 例中 2 例）。
- **对拍**：锚点取自 Unicode 官方 `BidiCharacterTest.txt`（18.0），覆盖 strong/arabic/digit/nsm/explicit/isolate/rtl 七类，逐行断言 levels 与视觉顺序；随机抽查 300 例通过 298（失败 2 例即上述多层嵌套括号）。属性表踩坑：默认必须从 ON 起（标点/符号），字母才列 L——最初默认 L 把 U+2680 骰子符号误判为 L，base=1 下 level 错升；`200B–200D` 是 BN 需移除。
- 示例 `packages/lxui/examples/bidi_demo/`（全 ASCII 输出）；回归 `crates/lx/tests/lxui.rs::bidi_demo_matches_unicode_official_anchors`。
- 后续：阶段 2 剩余的字形 shaping（FFI HarfBuzz）、行排版仍未做；本批解决「混合方向文本按视觉顺序摆放」。

### 7.3 阶段 5 第一批落地：布局组 widget 构造函数（2026-12-19）

`packages/lxui/widget.lx` 新增布局组 17 标签中的 16 个构造函数（`container` 已存在保留），按 §5.1 布局组顺序、§5.2 属性→实参规则、§5.3 子节点展开设计：

- **容器类**（带 `gap`/`p`/`children`，或 `cols`/`children`）：`row`（`Style::row()`）/ `column`（`Style::column()`）/ `flow`（`Style::row().flex_wrap()`）/ `grid`（`Style::grid_cols(cols)`）/ `grid_cols`（`Style::grid_cols(cols)`）/ `stack`（`Style::stack()`）/ `card`（column + `rounded` + `shadow`）。
- **滚动/浮层/特殊容器**（带 `children`）：`scroll`（column + `scroll_both(true)`）/ `overlay`（column + `absolute()`）/ `resizable` / `available_width`（column + `w_fill()`）/ `segmented`（row）/ `steps`（column）/ `breadcrumb`（row）。（2026-12-21 `resizable`/`available_width`/`segmented`/`steps`/`breadcrumb` 已改为专属 Content 变体并由 paint 真实绘制，见 §7.40。）
- **特殊类**：`separator`（`Content::Rule`）/ `spacer(w, h)`（`Content::Box` + `w`/`h`）。
- 形参表按 DSL 稿 §5.4 命名规则；命名参数 + 默认值由阶段 4 DSL 展开器承担（`column(gap = 8, p = 16, children = __c0)`），构造函数本身用位置参数。
- `scroll` 容器构造函数与阶段 3 的 `scroll_to`（设偏移）链式方法区分（lx 不支持重载）。
- `resizable`/`available_width`/`segmented`/`steps`/`breadcrumb` 原为简化实现（容器类 + 特定 Style 配置），2026-12-21 已改为专属 Content 变体并由 paint 真实绘制（见 §7.40）。
- 示例 `packages/lxui/examples/widget_demo/`（全 ASCII：direction/gap/wrap/columns/both_axes）；回归 `crates/lx/tests/lxui.rs::widget_demo_layout_group_constructors_print_expected_styles`（17 行断言）。
- 后续：阶段 5 剩余五组（文本 14 / 输入 25 / 浮层 17 / 数据 8 / 自绘 3）按六组顺序推进；阶段 4 DSL 内置映射待命名参数 + 默认值落地。

### 7.4 阶段 5 第二批落地：文本与展示组 widget 构造函数（2026-12-19）

`packages/lxui/widget.lx` 新增文本与展示组 14 标签中的 12 个构造函数（`text`/`image` 已存在保留），按 §5.1 分组顺序、§5.2 属性→实参规则设计：

- **文本类**（Content::Text）：`heading`/`title`（大字号、`w_fill` + `wrap`）/ `badge`（小号 + `bg` + 圆角）/ `alert`（按 level "info"/"warning"/"error" 映射背景色）/ `kbd`（键帽风格）/ `empty`（弱化色）。（2026-12-21 `badge`/`alert`/`kbd`/`empty` 已改为专属 Content 变体并由 paint 真实绘制，见 §7.35。）
- **图像类**（Content::Image）：`icon`（字形名或路径占位）/ `avatar`（圆形裁剪 `rounded(size/2)`）。
- **占位类**（Content::Drawing）：`color_picker`/`date_picker`/`date_range_picker`/`calendar`。（2026-12-21 已改为专属 Content 变体并由 paint 真实绘制，见 §7.33；`skeleton`/`spinner`/`progress` 见 §7.32。）
- `rich-text` 依赖行排版（阶段 2 剩余），本轮不实现。
- 示例 `packages/lxui/examples/text_widget_demo/`（全 ASCII：内容类型与关键参数）；回归 `crates/lx/tests/lxui.rs::text_widget_demo_display_group_constructors_print_expected_contents`（11 行断言）。
- 后续：阶段 5 剩余四组（输入 25 / 浮层 17 / 数据 8 / 自绘 3）；阶段 4 DSL 内置映射待命名参数 + 默认值落地。

### 7.5 阶段 5 第三批落地：输入与控件组 widget 构造函数（2026-12-19）

`packages/lxui/widget.lx` 新增输入与控件组 25 标签中的 23 个构造函数（`check`/`radio`/`switch` 已存在保留），按 §5.1 分组顺序、§5.2 属性→实参规则设计：

- **按钮/切换**（Content::Text）：`button`（按 variant "primary"/"secondary"/"danger" 映射背景色与前景色）/ `toggle`（on/off 样式）。（2026-12-21 已改为专属 Content 变体并由 paint 真实绘制，见 §7.35。）
- **选择类**（Content::Text 占位）：`checkbox`（复用 Check 变体）/ `radio_group`（容器）/ `select`/`combobox`/`number_input`/`text_input`/`textarea`/`time_input`（placeholder 文本）。（2026-12-21 已改为专属 Content 变体并由 paint 真实绘制，见 §7.34。）
- **滑块/颜色/日期**（Content::Drawing 占位）：`slider`/`range_slider`/`color_picker`/`date_picker`/`date_range_picker`/`calendar`（`slider`/`range_slider` 已于 §7.31 改为 `Content::Slider`/`Content::RangeSlider` 并由 paint 真实绘制）。
- **容器类**（Content::Box + children）：`toggle_group`/`tabs`/`collapsible`/`accordion`/`form`；`field` 与 `sidebar_item` 已于 2026-12-21 改为 `Content::Field`/`Content::SidebarItem` 并由 paint 真实绘制（见 §7.37）；`toggle_group`/`radio_group`/`tabs`/`collapsible`/`accordion`/`form` 已于 2026-12-21 改为专属 Content 变体并由 paint 真实绘制（见 §7.40）。
- 踩坑：`Style::row()`/`column()` 是关联函数非实例方法（`Style::default().row()` 报 LX0246，须 `Style::row()`）。
- 示例 `packages/lxui/examples/input_widget_demo/`（全 ASCII：内容类型与关键参数）；回归 `crates/lx/tests/lxui.rs::input_widget_demo_control_group_constructors_print_expected_contents`（23 行断言）。
- 后续：阶段 5 剩余三组（浮层 17 / 数据 8 / 自绘 3）；阶段 4 DSL 内置映射待命名参数 + 默认值落地。

### 7.6 阶段 5 第四批落地：浮层与菜单组 widget 构造函数（2026-12-19）

`packages/lxui/widget.lx` 新增浮层与菜单组 17 标签构造函数，按 §5.1 分组顺序、§5.2 属性→实参规则设计：

- **浮层类**（Content::Box + children，带阴影背景）：`popover`/`sheet`/`drawer`/`dropdown_menu`/`context_menu`/`menu`/`hover_card`/`floating_panel`；`dialog`/`alert_dialog` 已于 2026-12-21 改为 `Content::Dialog`/`Content::AlertDialog` 并由 paint 绘制标题（见 §7.37）；其余浮层容器已于 2026-12-21 改为专属 Content 变体并由 paint 绘制外框/手柄/边/标题栏（见 §7.39）。
- **菜单项类**（Content::Text）：`menu_item`/`submenu`/`menu_label`（label 文本）。（2026-12-21 已改为专属 Content 变体并由 paint 真实绘制，见 §7.36。）
- **分隔线**（Content::Rule）：`menu_separator`。
- **文本提示**（Content::Text）：`toast`（深色背景）/ `tooltip`（深色小号）。（2026-12-21 已改为专属 Content 变体并由 paint 真实绘制，见 §7.36。）
- **水平容器**（Content::Box + children）：`menu_bar`。（2026-12-21 已改为 `Content::MenuBar` 并由 paint 绘制底边 1px 分隔线，见 §7.39。）
- 示例 `packages/lxui/examples/overlay_widget_demo/`（全 ASCII：内容类型与关键参数）；回归 `crates/lx/tests/lxui.rs::overlay_widget_demo_menu_group_constructors_print_expected_contents`（17 行断言）。
- 后续：阶段 5 剩余两组（数据 8 / 自绘 3）；阶段 4 DSL 内置映射待命名参数 + 默认值落地。

### 7.7 阶段 5 第五批落地：数据组 widget 构造函数（2026-12-19）

`packages/lxui/widget.lx` 新增数据组 8 标签构造函数，按 §5.1 分组顺序、§5.2 属性→实参规则设计：

- **容器类**（Content::Box + children）：`list`/`keyed_list`/`table`/`table_column`/`tree`/`tree_item`/`description_list`（垂直容器，`Style::column()`）/ `pagination`（水平容器，`Style::row()`）。（2026-12-21 已改为专属 Content 变体并由 paint 真实绘制，见 §7.38。）
- `keyed_list` 按 key 复用子节点（key 由上层 Id 派生）；`tree`/`tree_item` 为嵌套容器，层级由 children 表达。
- 示例 `packages/lxui/examples/data_widget_demo/`（全 ASCII：子节点数与方向）；回归 `crates/lx/tests/lxui.rs::data_widget_demo_data_group_constructors_print_expected_contents`（8 行断言）。
- 后续：阶段 5 剩余一组（自绘 3）；阶段 4 DSL 内置映射待命名参数 + 默认值落地。

### 7.8 阶段 5 第六批落地：自定义绘制组 widget 构造函数（2026-12-19）

`packages/lxui/widget.lx` 新增自定义绘制组 3 标签中的 2 个构造函数（`custom` 已存在保留，带 Style 参数），按 §5.1 分组顺序、§5.2 属性→实参规则设计：

- **画布/绘制器**（Content::Drawing 尺寸占位）：`canvas`/`painter`（`w`/`h` 固定尺寸）。
- `custom` 为第三方自定义控件逃生舱（Content::Custom：key + revision + 固有尺寸），已存在。
- 示例 `packages/lxui/examples/custom_widget_demo/`（全 ASCII：内容类型与关键参数）；回归 `crates/lx/tests/lxui.rs::custom_widget_demo_self_draw_group_constructors_print_expected_contents`（3 行断言）。
- 后续：阶段 5 六组全部落地（布局 17 / 文本与展示 14 / 输入与控件 25 / 浮层与菜单 17 / 数据 8 / 自定义绘制 3）；阶段 4 DSL 内置映射待命名参数 + 默认值落地。

### 7.9 阶段 5 验收：gallery 示例（2026-12-19）

按 §10.2「示例移植」建 gallery 示例 `packages/lxui/examples/gallery/`：用六组 widget 构造函数搭真实 UI 树（布局 column/row/card/scroll、文本 heading/title/badge/empty、输入 button/toggle/text_input/select/slider、浮层 dialog/menu/toast、数据 list/table/tree、自绘 canvas/painter/custom），`layout_widget` 求解后打印节点数与根矩形。

- 踩坑：lx 无 `vec!` 宏，须 `Vec::new()` + `push`；`Widget::text` 需 4 参（带 Style）。
- 示例 `packages/lxui/examples/gallery/`（全 ASCII：节点数与根矩形）；回归 `crates/lx/tests/lxui.rs::gallery_demo_six_groups_widgets_layout_and_prints_expected_rects`（2 行断言：27 节点、根 320x480）。
- 后续：§10.2 其余九个示例（hello/catalog/list/canvas/icons/theme/windows/overlay/i18n）逐个移植；阶段 0 FFI 地基待落地。

### 7.10 阶段 5 验收：hello 示例（2026-12-19）

按 §10.2「示例移植」建 hello 示例 `packages/lxui/examples/hello/`：最小 UI 树——column 根 + heading + text，`layout_widget` 求解后打印节点数与根矩形。

- 示例 `packages/lxui/examples/hello/`（全 ASCII：节点数与根矩形）；回归 `crates/lx/tests/lxui.rs::hello_demo_minimal_ui_layouts_and_prints_expected_rects`（2 行断言：3 节点、根 320x200）。
- 后续：§10.2 其余八个示例（catalog/list/canvas/icons/theme/windows/overlay/i18n）逐个移植；阶段 0 FFI 地基待落地。

### 7.11 阶段 5 验收：catalog 示例（2026-12-19）

按 §10.2「示例移植」建 catalog 示例 `packages/lxui/examples/catalog/`：组件目录——用六组 widget 构造函数搭分类目录（布局/文本/输入/浮层/数据/自绘各一类），`layout_widget` 求解后打印节点数与根矩形。

- 踩坑：`section` 构造函数未实现（§5.1 导航行标签未落地），改用 `Widget::card` 作分类容器。
- 示例 `packages/lxui/examples/catalog/`（全 ASCII：节点数与根矩形）；回归 `crates/lx/tests/lxui.rs::catalog_demo_component_catalog_layouts_and_prints_expected_rects`（2 行断言：26 节点、根 320x480）。
- 后续：§10.2 其余七个示例（list/canvas/icons/theme/windows/overlay/i18n）逐个移植；阶段 0 FFI 地基待落地。

### 7.12 阶段 5 验收：list 示例（2026-12-19）

按 §10.2「示例移植」建 list 示例 `packages/lxui/examples/list/`：列表示例——用数据组 widget 构造函数搭列表/树/表格，`layout_widget` 求解后打印节点数与根矩形。

- 踩坑：`leaf` 向量被 move 两次（lx 值语义），须每个 item 用独立 leaf。
- 示例 `packages/lxui/examples/list/`（全 ASCII：节点数与根矩形）；回归 `crates/lx/tests/lxui.rs::list_demo_data_list_layouts_and_prints_expected_rects`（2 行断言：20 节点、根 320x480）。
- 后续：§10.2 其余六个示例（canvas/icons/theme/windows/overlay/i18n）逐个移植；阶段 0 FFI 地基待落地。

### 7.13 阶段 5 验收：canvas 示例（2026-12-19）

按 §10.2「示例移植」建 canvas 示例 `packages/lxui/examples/canvas/`：画布示例——用自绘组 widget 构造函数搭绘制区域（canvas/painter/custom），`layout_widget` 求解后打印节点数与根矩形。

- 示例 `packages/lxui/examples/canvas/`（全 ASCII：节点数与根矩形）；回归 `crates/lx/tests/lxui.rs::canvas_demo_self_draw_layouts_and_prints_expected_rects`（2 行断言：5 节点、根 320x480）。
- 后续：§10.2 其余五个示例（icons/theme/windows/overlay/i18n）逐个移植；阶段 0 FFI 地基待落地。

### 7.14 阶段 5 验收：icons 示例（2026-12-19）

按 §10.2「示例移植」建 icons 示例 `packages/lxui/examples/icons/`：图标示例——用图标相关 widget 构造函数搭图标网格（icon/avatar/badge），`layout_widget` 求解后打印节点数与根矩形。

- 示例 `packages/lxui/examples/icons/`（全 ASCII：节点数与根矩形；2026-12-21 扩展图标表查询/描边/回退断言，见 §7.28）；回归 `crates/lx/tests/lxui.rs::icons_demo_icon_grid_layouts_and_prints_expected_rects`（5 行断言）。

### 7.15 阶段 5 验收：theme 示例（2026-12-19）

按 §10.2「示例移植」建 theme 示例 `packages/lxui/examples/theme/`：主题示例——用带颜色的 widget 构造函数搭亮/暗色板布局（heading/button/badge/card），`layout_widget` 求解后打印节点数与根矩形。

- 示例 `packages/lxui/examples/theme/`（全 ASCII：节点数与根矩形）；回归 `crates/lx/tests/lxui.rs::theme_demo_light_dark_layouts_and_prints_expected_rects`（2 行断言：9 节点、根 320x200）。

### 7.16 阶段 5 验收：windows 示例（2026-12-19）

按 §10.2「示例移植」建 windows 示例 `packages/lxui/examples/windows/`：窗口示例——用浮层类 widget 构造函数搭对话框/抽屉/底部表单（dialog/alert_dialog/sheet/drawer），`layout_widget` 求解后打印节点数与根矩形。

- 示例 `packages/lxui/examples/windows/`（全 ASCII：节点数与根矩形）；回归 `crates/lx/tests/lxui.rs::windows_demo_dialogs_layouts_and_prints_expected_rects`（2 行断言：10 节点、根 320x240）。

### 7.17 阶段 5 验收：overlay 示例（2026-12-19）

按 §10.2「示例移植」建 overlay 示例 `packages/lxui/examples/overlay/`：浮层示例——用浮层类 widget 构造函数搭气泡/提示/悬停卡（popover/tooltip/hover_card），`layout_widget` 求解后打印节点数与根矩形。

- 示例 `packages/lxui/examples/overlay/`（全 ASCII：节点数与根矩形）；回归 `crates/lx/tests/lxui.rs::overlay_demo_floating_layouts_and_prints_expected_rects`（2 行断言：6 节点、根 320x160）。
- 后续：§10.2 仅剩 i18n 示例（依赖 P12 CLDR 复数规则子集，待落地）；阶段 0 FFI 地基待落地。

### 7.18 阶段 5 验收：i18n 示例 + i18n 模块落地（2026-12-20）

按 §9 P12=A（简化表 + 复数子集）新增 `packages/lxui/i18n.lx`（纯 lx，不动 core），并按 §10.2 建 i18n 示例 `packages/lxui/examples/i18n/`。这是 §10.2 十个示例的最后一个，至此十个示例全部跑通。

模块 API（对齐 cpui 的 `t!` 等价，取简化口径）：

- **语言标签**：`language_of(tag)` / `region_of(tag)`——BCP 47 只解析 language / region 两级，script / variant / extension 不解析。
- **复数规则**：`PluralCategory`（CLDR 六类 Zero/One/Two/Few/Many/Other）、`plural_category(locale, n)`、`plural_name(cat)`、`plural_key(locale, n)`。子集覆盖 zh/ja/ko/th/vi/id/ms（恒 other）、en 及多数日耳曼/罗曼语（1=one）、fr（0/1=one）、ru/uk/be、pl、cs/sk、ar（六类齐全）；其余语言走 other。数量取绝对值（CLDR），小数/大数未定义。
- **消息表 + 插值**：`Catalog`（`Map<str, str>`，key 为 `<locale>|<key>`，复数后缀 `.<category>`）——`new` / `add` / `add_plural` / `has` / `lookup`（精确 → 主语言 → fallback → 裸 key → 原样 key）/ `t` / `tn`；`interpolate(text, &Map)` 做 `{name}` 逐 key 替换；模块级 `t`/`tn` 别名。
- **边界**：不做 Fluent 完整语法（P12=B）、script 子标签、递归插值、复数浮点与大数。

踩坑：`match` 分支是表达式（`return match … { … }`），分支里不能写 `return`；`str::split` 返回惰性 `Iter<str>`（无 `len`/下标），要 `split_once` 或 `splitn`；`Map::insert` 返回 bool，作语句要 `let _ =` 接住。

- 示例 `packages/lxui/examples/i18n/`（全 ASCII：语言解析 / 复数类别 / 消息插值 / 节点数与根矩形）；回归 `crates/lx/tests/lxui.rs::i18n_demo_locale_plural_message_table_and_layouts`（22 行断言：5 节点、根 320x160）。
- 后续：§10.2 十个示例全部跑通；阶段 0 FFI 地基、无障碍（P11）、shaping 与行排版（阶段 2）仍未落地。

### 7.19 DSL 标签绑定层：`packages/lxui/dsl.lx`（2026-12-20）

阶段 5 的 78 个构造函数都是 `impl Widget` 里的**关联函数**（`Widget::column` 等），而 `ui` 前缀的标签按 DSL 稿 §5.4 只映射到**自由函数**（全小写 → 同名自由函数，kebab-case → snake_case）。为让 §5.2 规划的 `<column gap="8"><text>a</text></column>` 写法真正可用，新增 `packages/lxui/dsl.lx`：为 §5.1 的 84 个标签中的 83 个提供同名 `pub` 自由函数，逐个转发到 `Widget::xxx` 关联函数（`rich-text` 依赖行排版，仍不提供）。

- **签名口径**：每个函数形参带 `~` 默认值，缺属性走默认值（DSL 稿前置 B）；容器类末位 `children~: Vec<Widget> = Vec::new()` 承接元素子节点，文本类 `content~: str` 承接纯文本子节点；数值/布尔属性按形参声明类型字面量映射（如 `gap="12"` → f32、`checked` → true）。
- **用法**：lx 无 glob import，用户逐个 `use lxui::dsl::column` 等（一个 `use` 一个成员），再写 `ui\`<column …>\``；标签解析走 lx 的 `use` 候选，不 use 则报 `LX0365`。
- **踩坑**：包装函数必须 `pub`（否则跨模块 `use` 报 `LX0277`）；`dsl::*` glob 与 `use a, b` 多成员语法 lx 均不支持（`LX1001`/`LX0336`）；路径标签 `<lxui::column>` / `<dsl::column>` / `<@column>` 在依赖包上下文解析不到，须显式 `use` 到当前模块。
- 示例 `packages/lxui/examples/dsl/`（全 ASCII：六组标签 / 属性默认值 / 纯文本子节点 / `${expr}` 插值 / 多根 spread / layout 求解，12 节点、根 320x200）；回归 `crates/lx/tests/lxui.rs::dsl_demo_declarative_tags_bindings_and_layouts`（17 行断言）。
- 后续：阶段 0 FFI 地基、无障碍（P11）、shaping（阶段 2）仍未落地；行排版与 `rich-text` 已由 §7.20 补齐。

### 7.20 阶段 2 第三批落地：行排版 + `rich-text`（2026-12-20）
- `packages/lxui/linebreak.lx` 新增 UAX #14 行断行规则子集（`line_break_class`/`break_between`/`line_breaks`/`line_break_count`）与贪心装箱（`wrap_text`/`wrap_to_string`），纯 lx、不动 core。与 `text.lx`（UAX #29 字素簇）、`bidi.lx`（UAX #9）同属阶段 2 文本栈的包级函数。
- **规则子集**：LB4/5 强制断行、LB6 断行符前不断、LB7/9 WJ/CM 前不断、LB8 ZWSP 后断、LB12 GL 两侧不断、LB13 闭标点/NS 前不断、LB14 开括号后不断、LB18 空格后断（连续空格仅末位断）、LB15/XX×AL、LB19 QU 前不断、LB21 HY/BA/IN 前不断、LB23/25 字母数字与句读搭配不断、LB30 字母数字×OP、LB31 其余可断（含 CJK `ID ÷ ID`）。
- **宽度单位**：每字素簇 1（不测像素）。真实像素宽度依赖 shaping + 字体度量（阶段 2 剩余 FFI HarfBuzz）；接真实宽度时替换 `grapheme_width` 度量来源即可，断点规则与装箱算法不变。
- **对拍**：从 Unicode 官方 `LineBreakTest.txt`（18.0）导出 122 个高一致性类对真值（每类对 ≥95% 一致），`break_between` 全部对齐（122/122）；混合类对（如 `ID×ID` 259 断/60 不断）属未覆盖规则，见文件头边界。
- **边界（不虚标完整）**：属性表为区间子集非官方全表；不处理 LB12a 的 SP 例外、LB15/16/17 的 SP* 链、LB26/27 韩文音节细拆、LB32–35 的 Indic/Khmer/Thai 细节；不测像素宽度。
- `rich-text`（§5.1 第 84 个标签）随本批落地：`Widget::rich_text(content, size, color, max_chars)` 调用 `wrap_to_string` 预断行，结果以 `\n` 存入 `Content::Text`（不新增枚举变体，避免动既有测试）；`dsl.lx` 补 `rich_text` 自由函数，**84 标签至此全齐**。多样式 span 与像素宽度依赖 shaping，本轮先落断行能力。
- 示例 `packages/lxui/examples/linebreak_demo/`（全 ASCII：类归属 / 规则真值 / 断行数 / 装箱 / 富文本断行 / DSL 标签）；回归 `crates/lx/tests/lxui.rs::linebreak_demo_uax14_rules_and_rich_text_wrap`（29 行断言）。
- 后续：阶段 0 FFI 地基、无障碍（P11）、字形 shaping（FFI HarfBuzz，阶段 2 最后一块）仍未落地。

### 7.21 阶段 2 第四批落地：字形 shaping（FFI HarfBuzz，2026-12-20）
- `packages/lxui/shaping.lx` 新增 HarfBuzz FFI 薄封装 + 纯 lx 的 shaped-run 数据结构，按 P2=A（§6.1/§9）走 FFI，**不自研 OpenType shaping**（§8 明确不做）。这是阶段 2 文本栈最后一块；至此字素簇（§7.1）/ bidi（§7.2）/ 行排版（§7.20）/ shaping 四块齐。
- **FFI 边界**：一个 extern 声明 `lxui_hb_shape(text, font_path, direction) -> Vec<GlyphInfo>`；`str` 形参按 `borrow` 契约展开成 `(const char*, int64_t)`（教程 23.2）；C 侧按值返回 `{const void *data; int64_t len;}` 视图，编译器立即深拷贝成托管 `Vec`（FFI 阶段 10），再按阶段 15 的纯标量 struct 布局逐元素拷贝。`GlyphInfo { codepoint, cluster, x_advance, y_advance, x_offset, y_offset }` 全 32 位字段，对齐 `hb_glyph_info_t`/`hb_glyph_position_t` 核心子集。
- **构建配置**：示例 `lx.toml` 的 `[[ffi]]` 配 C 源 + `cflags`/`ldflags`（`-lharfbuzz` + brew 头文件路径），按 `cfg(os=macos, arch=…)` 分层。**不需要改 `main.rs`**：阶段 0 的 `build_spec_for` + `[[ffi]]` 合并基建（§6.3 规划）早已落地；设计稿 §6.3「main.rs 五处写死」是旧基线描述，已被实现覆盖。库包 `lxui/lx.toml` 保持纯 lx 无 FFI 依赖，只有 `use lxui::shaping` 并调用 `shape()` 的程序才需要链接 HarfBuzz。
- **C shim**（`examples/shaping_demo/ffi/shape.c`）：`fopen` 读字体 → `hb_blob_create`(READONLY + free) → `hb_face_create`/`hb_font_create` → `hb_buffer_add_utf8` → `hb_shape` → 摊平 glyph info/position 进静态缓冲，返回视图。字体缺失/分配失败返回空视图，lx 侧降级为 0 字形。单线程假设写进 shim 注释（UI 线程 shaping）。
- **纯 lx 便利层**（不碰 FFI，可独立测）：`shaped_width`（x_advance 之和，26.6 定点，是行排版像素宽度的度量来源）、`glyph_count`/`cluster_of`/`has_ligature`/`ligature_count`（cluster 跳号或共享 = GSUB 合字的可观测信号，无需知道字体私有 gid；整段合成单字形时无相邻对可判，用 `glyph_len < 码点数` 补充）、`all_advances_nonnegative`/`first_glyph`。`shape_ltr`/`shape_rtl` 用 UAX #9 level 口径（0/1，与 bidi.lx 一致）。
- **边界（不虚标完整）**：只做 shaping 的「绑引擎 + 取结果」，不内联任何 GSUB/GPOS 表解析；字形 ID 是字体私有值，示例只断言结构性事实不合数字；脚本固定 LATIN、语言固定 en（多样式 span / 多 script / 字体大小与 DPI 换算留后续）；静态缓冲上限 4096 字形（UI 文本够用，超出截断）；示例字体路径写死 macOS Arial，非 mac 或缺 brew 时回归测试跳过。
- 示例 `packages/lxui/examples/shaping_demo/`（用 Arial.ttf 对 fi/office/hello shaping + 缺字体降级，打印 chars/glyphs/合字/宽度/cluster 单调）；回归 `crates/lx/tests/lxui.rs::shaping_demo_harfbuzz_glyphs_and_ligatures`（探测字体与库，缺则跳过，有则断言合字与宽度结构）。
- 后续：阶段 0 FFI 地基的完整交付（target 选择器 CLI、交叉编译前缀）仍未落地；本批只把 shaping 的 FFI 通路打通并接上文本栈。

### 7.22 阶段 2 第五批：P11 无障碍语义层（纯 lx 先行，FFI 后置）

按 P11=A（阶段 7 排期，但纯 lx 语义树先行，同 shaping 模式）落地无障碍语义层——从 Widget 值树导出扁平 A11yNode 树，FFI 绑 AT-SPI / UIA / NSAccessibility 后置。

- **模块**（`packages/lxui/accessibility.lx`）：`A11yRole` 常量（`ROLE_TEXT`/`ROLE_BUTTON`/`ROLE_CHECKBOX`/`ROLE_RADIO`/`ROLE_SWITCH`/`ROLE_IMAGE`/`ROLE_GRAPHIC`/`ROLE_CONTAINER`/`ROLE_GROUP`/`ROLE_LINK`/`ROLE_CUSTOM`/`ROLE_HEADING`/`ROLE_NONE`）；`A11yState`（focusable/checked/disabled/expanded/hidden，从 Widget 现有字段推断）；`A11yNode`（role/label/description/states/children，扁平树，children 存索引）；`extract_accessibility(widget: &Widget) -> Vec<A11yNode>` 主入口。
- **角色推断**：从 `Content` 变体推断（Text→Text, Check→Checkbox, Radio→Radio, Switch→Switch, Image→Image, Drawing→Graphic, Box 有子节点→Container, Box 无子节点→None, Rule→None 装饰跳过, Custom→Custom）；`Widget::with_a11y_role(role)` 显式覆盖（按钮/toggle 等 Content::Text 需显式角色）。
- **标签提取**：`Content::Text { text }` → label；其余 → 空串。
- **状态推断**：`focusable`（Widget.focusable）、`checked`（Check.checked / Switch.on / Radio.on）。
- **装饰性跳过**：`ROLE_NONE` 且无子节点 → 跳过（不入树）；`ROLE_NONE` 有子节点 → 只递归子节点（装饰性容器不入树但子节点保留）。
- **Widget 改动**：`Widget` 加 `a11y_role: u32?` 字段（默认 None），`Widget::new` 补 `a11y_role: None`，`with_a11y_role` 链式 setter（`self` + `let mut w = self` 模式，同 `scroll_to`）。
- **边界（明确不做）**：平台 API 绑定（AT-SPI / UIA / NSAccessibility）、屏幕阅读器冒烟、实时焦点跟踪（focused 是静态推断非运行时事件）、ARIA live region、键盘导航树（只导出语义不导出导航顺序）。
- 示例 `packages/lxui/examples/accessibility_demo/`（文本/按钮/复选框/开关/容器/装饰跳过/嵌套/focusable）；回归 `crates/lx/tests/lxui.rs::accessibility_demo_role_inference_and_tree`。
- 踩坑：lx 无 `assert_eq!` 宏（demo 只用 println，由 Rust 测试验证）；lx `match` 分支不能 `return`（改纯表达式）；lx 不支持 `if let`（改 match）；lx `mut self` 参数不可用（改 `self` + `let mut w`）；lx 不能从 `&Vec` 迭代也不能从借用 move（改索引遍历 `for i in 0..n` + `&w.children[i]`）；lx `&mut Vec` 传函数后不能再调方法（改返回值模式 `extract_rec` 返回 `Vec<A11yNode>`）；`Vec::new()` 需类型标注；`*r` 解引用不适用于非引用（match `&u32?` 得 `r: &u32` 但 lx `*` 只作用于引用，改 match 直接取值）；children 只存直接子节点首节点索引（非全部后代）；`Content::Box` 有子节点 → `ROLE_CONTAINER`（非装饰跳过）。

### 7.23 平台 FFI 骨架（`lxpf` 包，L0 薄层接口面）

按用户拍板「全平台层骨架」落地——只写 FFI 声明 + C shim 骨架（函数签名 + TODO 注释），不实调平台 API。新增 `packages/lxpf/` 包（L0 平台原语，对上游 `cpui-desktop` / `cpui-notify`）。

- **包结构**：`lx.toml`（`[[ffi]]` source = `ffi/platform.c`，按 cfg(os) 分层 ldflags：macOS `-framework Cocoa/ApplicationServices/CoreText`、Linux `pkg-config cairo + -lX11`、Windows `user32.lib/gdi32.lib`）；`lib.lx`（模块说明）；`window.lx`/`input.lx`/`present.lx`/`font.lx`/`clipboard.lx`/`dialog.lx`/`a11y.lx`（七类 extern 声明）；`ffi/platform.c`（C shim 骨架）；`examples/platform_demo/`（冒烟 demo + lx.toml `[[ffi]]` 指向 `../../ffi/platform.c`）。
- **四类原语**（L0 薄层）：① 拿 surface（`window_create`/`window_destroy`/`window_width`/`window_height`，返回 `Ptr<()>` 不透明句柄）；② 收事件（`poll_event`/`event_key`/`event_mouse_x`/`event_mouse_y`，返回事件类型码/键码/坐标）；③ 送帧（`present_frame`/`clear_frame`，RGBA8 像素 `Ptr<u8>` 借用）；④ 解码字形/度量（`font_load`/`font_destroy`/`font_text_width`/`font_text_height`/`font_glyph_count`/`font_glyph_info`，`GlyphInfo` 纯标量 struct）。
- **外围三类**：剪贴板（`clipboard_read`/`clipboard_write`）、文件对话框（`file_dialog_open`/`file_dialog_save`）、无障碍（`a11y_register`/`a11y_focus`，`A11yNodeFfi` 纯标量 struct）。
- **C shim 骨架**：每个函数体 `(void)param; return NULL/0/-1;` + `TODO(macos/linux/windows)` 注释标明平台实现落点。`PlatformWindow`/`PlatformFont`/`PlatformGlyphInfo`/`PlatformA11yNode` C 侧 struct 定义。
- **后续**：macOS 真实现收尾（字体度量改用已加载字体、`font_glyph_info` 按值返回 ABI 修正与 CoreText 字形、剪贴板 UTI 往返、无障碍注册/焦点校验）见 §7.29；Linux/Windows 仍为 stub。
- **踩坑**：lx 跨文件模块按路径自动加载（不需要 `pub mod`）；lx 返回类型用 `:` 非 `->`；lx FFI 字符串形参用 `str` 非 `&str`（`borrow = ["name"]` 标注借用契约）；`Ptr<T>`/`Vec<T>` 形参需 `#[ffi(borrow = [...])]`；`extern fn` 需 `pub` 才能跨模块访问；`*u8` 不可用（改 `Ptr<u8>`）；`A11yNode` 含 `str`/`Vec` 不能跨 FFI 借用（改 `A11yNodeFfi` 纯标量 struct）；demo `lx.toml` 的 `[[ffi]] source` 相对 demo 目录（需 `../../ffi/platform.c`）；`nodes.len()` 返回 `usize` 需 `as i64` 转 `i64`。
- 示例 `packages/lxpf/examples/platform_demo/`（七类原语各调一遍，打印返回值）；回归 `crates/lx/tests/platform_ffi.rs::platform_ffi_skeleton_link_and_call`（验证 FFI 通路可编译可链接可调用，骨架返回 null/0/-1）。

### 7.24 阶段 3 第四批：绘制通道（paint pass，2026-12-21）

把 `Widget` 值树按 `LayoutTree` 的绝对矩形画进 `Bitmap`，补齐「布局 → 绘制」链路；纯 lx，不引入平台 FFI。

- **模块**（`packages/lxui/paint.lx`）：`paint_widget(bmp: &mut Bitmap, root: &Widget, tree: &LayoutTree, theme: &Theme, scale: f32)`（画到已有位图，布局与绘制分离）与 `render_widget(root: &Widget, width: f32, height: f32, background: Color, theme: &Theme, scale: f32): Bitmap`（内部 `layout_widget_scaled` + 填底色 + `paint_widget`，位图尺寸 `ceil(w*scale)×ceil(h*scale)`）。
- **遍历口径**：按 `LayoutTree.nodes` 前序与 Widget 值树同步走游标（同 `collect_marks`），节点矩形乘 `scale` 换算到物理像素；滚动偏移直接沿用 layout 已平移的 `rect`。
- **盒模型绘制顺序**：阴影（4 层扩散圆角矩形近似模糊，支持 `shadow_offset_x` 与 `spread`）→ 背景纯色 → 渐变（线性按角度投影、径向按中心到最远角，支持 `from`/`via`/`to`）→ 边框（圆角路径外顺内逆非零环绕）→ 内容（Content）→ 子节点 → 焦点环（`ring`，内缩后外顺内逆路径）。
- **裁剪与透明度**：`clip`（`overflow_hidden`）或 `opacity < 1.0` 时分配离屏层，先画本节点盒与内容、递归子节点，再 `Bitmap::composite` 合成回父位图（clip 层尺寸取节点矩形，opacity 层取子树包围盒；与位图求交裁剪，空则跳过整棵子树）。
- **Content 形状**：`Rule`（细线横条；高度大于厚度时按进度条画宽度比例填充）、`Check`（选中/半选 accent 填充 + accent_foreground 勾/横线，未选 surface + 边框按 hover 混 accent）、`Radio`（选中 accent 圆 + 内点，未选边框圆 + surface）、`Switch`（选中 accent 轨道 + 滑块，未选 muted 轨道 + 边框，滑块位置按 `thumb`）、`Image`/`Drawing`/`Custom`（muted 占位 + 边框，Image 画 X 占位线）、`Text`（占位块：按 `graphemes` 逐簇画圆角块，支持 `
`/`
`、`wrap` 在 rect 右边界折行、`line_clamp` 与底部裁剪；真实字形渲染待接 shaping）。
- **高 DPI**：所有逻辑矩形、圆角、边框/环宽、阴影偏移、文本步进均乘 `scale`；位图尺寸 `ceil(w*scale)`。
- **边界（明确不做）**：真实字体光栅化（本批文本仍为占位块，阶段 3 第五批已改内置 8×8 点阵字体，见 §7.25；平台字体 FFI 待接）、盒阴影高斯模糊（4 层近似）、渐变抖动/色带优化、图像解码（Image 仅占位；2026-12-21 已支持按路径解码 PNG 真实绘制，见 §7.44）、圆角单角混合半径的解析 SDF（非均匀圆角走路径填充）、子像素排版。
- **示例** `packages/lxui/examples/paint_demo/`（A–K：盒/圆角/边框/焦点环、阴影与 box_shadow、线性/径向渐变、Check/Radio/Switch 主题色、Rule/进度条、clip、组 opacity、scale=2、scroll_to、文本与 Image/Drawing/Custom 占位、`paint_widget` 直画）；回归 `crates/lx/tests/lxui.rs::paint_demo_renders_boxes_gradients_controls_clip_opacity_scale_scroll`。
- **踩坑**：lx `f32` 无 `sin`/`cos`（paint.lx 内自实现 `sin_f`/`cos_f` 泰勒展开 + 范围归约）；`Path` 实现 `MustClose`，未 `defer p.close()` 会报 W0101；`Style` 非 copy，链式 builder 会 move 字段，分步配置需新绑定或 `Style::dup()`；`scroll_to` 是 `Widget` 方法不是 `Style` 方法；示例目录需 `lx.toml` + `lx.lock` 才能 `use lxui::...`；`graphemes` 形参是 `str` 值；`Bitmap::composite` 的 opacity 为 0..1 直线 alpha。

### 7.25 阶段 3 第五批：文本绘制接入内置 8×8 点阵字体（2026-12-21）

把 `paint_text` 从占位色块升级为真实字形渲染；不引入平台 FFI，跨平台逐像素确定，平台字体光栅（CoreText/FreeType/DirectWrite）待 `lxpf` 字体 FFI 落地后替换取字形入口。

- **模块**（`packages/lxui/font.lx`）：内置 8×8 单色 ASCII 点阵字形表（0x20–0x7E，数据源 font8x8_basic，Daniel Hepper / Marcel Sondaar / IBM VGA，Public Domain），每个字形 8 行 × 8 列打包为 `u64`（第 r 行位于 bits [8r, 8r+8)，每行 bit0 为最左像素）。API：`GLYPH_W`/`GLYPH_H`、`has_glyph(c)`、`glyph_rows(c)`、`glyph_pixel(rows, gx, gy)`、`first_codepoint(g)`、`line_height(size, scale)`、`grapheme_advance(g, size, scale)`、`text_line_count(text)`、`text_width(text, size, scale)`、`text_height(text, size, scale)`。
- **度量口径**：ASCII 可打印字符每簇前进 `size*0.6*scale`（8 列压进 0.6em 宽）；非 ASCII 字素簇无点阵字形，前进 `size*1.0*scale`（全角宽度）；行高 `size*1.2*scale`；`\n` / `\r\n` 换行。
- **paint 接入**（`packages/lxui/paint.lx`）：`paint_text` 用 `font.lx` 的度量做换行/折行/`line_clamp`/底部裁剪；ASCII 字形经 `paint_glyph` 按 cell 尺寸缩放绘制，每输出像素 4×4 超采样求覆盖率后 `blend_pixel`（避免分数边界相邻像素块重复混合）；非 ASCII 字素回退为占位圆角块（宽 `adv*0.8`）。
- **边界（明确不做）**：平台字体光栅化与 TrueType/OpenType 轮廓（仅内置点阵 ASCII；非 ASCII 仍占位；`lxpf::font::font_rasterize` 已于 §7.30 落地，lxui paint 通过 `register_glyph` 接入平台字形已于 §7.70 支持）、字距调整/连字（等宽点阵无 kerning）、子像素定位、文本对齐属性与 bidi/行断行规则接入 paint（已于 §7.27 接入 `Style.text_align` 与 `textlayout.lx`）。
- **示例** `packages/lxui/examples/font_demo/`（A–G：字形表与位查询、度量、paint 渲染 'H' 逐像素、换行折行、`line_clamp`、非 ASCII 回退、scale=2）；回归 `crates/lx/tests/lxui.rs::font_demo_bitmap_glyphs_metrics_and_paint_text`。
- **踩坑**：font8x8 每行 bit0 为最左像素（`0x3F` 是左 6 列亮）；早期 `glyph_pixel` 误按 bit7 渲染导致字形水平镜像，已于 2026-12-23 修正并同步 `font_demo` 断言；`fill_rect` 对分数边界逐块混合会在相邻像素块共享像素上叠加两次覆盖率，改单次 `blend_pixel` + 超采样；`u64` 字面量带 `u64` 后缀可用，`match` 模式用 `0x41` 等十六进制；`glyph_rows` 返回 `u64` 与 `0u64` 比较；示例目录仍需 `lx.toml` + `lx.lock`。

### 7.26 阶段 8 第一批：测试 harness `lxui::frame`（element 断言 + 位图快照，2026-12-21）

对应上游 `cpui-test`（§1.1 crate 表、§10.3 测试移植）。**并入 `lxui` 包**（`packages/lxui/frame/`，模块键 `lxui::frame::*`）而非独立 `packages/frame`：frame API 吃 `lxui::Widget`/`Bitmap`，而 lx 的跨包类型身份按模块键区分，入口包若同时声明 `frame` 与 `lxui` 两个依赖会得到 `frame::lxui::widget::Widget` 与 `lxui::widget::Widget` 两份不兼容类型（实测 `LX0211`）。

- **element 断言**（`frame/assertions.lx`）：`content_kind` + `KIND_BOX`/`KIND_TEXT`/`KIND_RULE`/`KIND_CHECK`/`KIND_RADIO`/`KIND_SWITCH`/`KIND_DRAWING`/`KIND_IMAGE`/`KIND_CUSTOM`；`count_nodes`、`count_key`/`has_key`、`texts`/`count_text`/`has_text`（子串匹配）、`count_kind`、`count_focusable`/`count_closable`/`count_clickable`、`max_depth`（单节点为 1）；布局侧 `count_layout_nodes`/`node_rect`/`root_rect`。
- **位图快照**（`frame/snapshot.lx`）：确定性 RLE 文本编码 `LXSNAP 1`（头两行 `LXSNAP 1` + `<w> <h>`，第三行 `<count>x<rrggbbaa>,...`，预乘 RGBA8 行主序、小写十六进制）；`encode_snapshot`/`decode_snapshot`（格式不符给 `None`）；`diff_bitmaps` 返回 `SnapshotDiff { same, diff_pixels, total_pixels, max_channel_delta, first_x, first_y }`（尺寸不同按全图差异、`max_channel_delta=255`、首差坐标 -1）；`write_snapshot`/`read_snapshot`/`snapshot_matches`；`check_snapshot` 三态 `SnapshotCheck::Match`/`Missing`/`Mismatch { diff }`（坏文件按全图差异报告）。
- **边界（明确不做）**：快照文件存文本 RLE 不存 PNG（纯 ASCII、无二进制 I/O 依赖）；不做自动更新（`--update`）与目录式批量快照管理（由调用方用 `write_snapshot` 写基线）；不做像素容差阈值（`diff_bitmaps` 给原始差值，由测试自行判定）；element 断言暂不支持按路径/选择器定位（只给计数与存在性查询）。
- **示例** `packages/lxui/examples/frame_demo/`（10 节点树：节点/文本/key/种类/交互标记/深度/布局矩形断言 + 编码解码往返、坏输入拒绝、文件 Missing→写→Match→改 1 像素→Mismatch 三态）；回归 `crates/lx/tests/lxui.rs::frame_demo_element_assertions_and_snapshot`。
- **踩坑**：`match` 分支内不能直接 `return`（要包 `{ ... }` 块，且块内 `return` 合法）；`str::split` 返回惰性 `Iter<str>`，要 `.collect()` 成 `Vec<str>` 才能下标/取长度；`to_i64()` 返回 `i64?` 不是 `i64`；`match` 表达式直接赋给 `let` 且分支含提前 `return` 时 codegen 推不出类型，改成语句式 `match` 给外部 `let mut` 赋值；`lx check` 单给文件时包根是文件所在目录，检查包内子模块要经由入口包文件（如示例）走 `lx.toml` 依赖解析。

### 7.27 阶段 3 第六批：文本排版接入绘制（UAX #14 像素断行 + bidi 重排 + 文本对齐，2026-12-21）

把阶段 2 的 `linebreak.lx`（UAX #14 断点）与 `bidi.lx`（UAX #9 级别）接到绘制通道，并补文本水平对齐。

- **模块**（`packages/lxui/textlayout.lx`）：`TextLine { start: usize, end: usize, width: f32 }`（字素簇区间与物理像素宽）；`layout_lines(gs: &Vec<str>, size, scale, max_width, wrap): Vec<TextLine>`——`\n`/`\r\n` 强制换行、空段落产出一行宽 0 的空行、空文本返回空表；`wrap` 为真且 `max_width > 0` 时按 `grapheme_advance` 像素宽度贪心折行，优先在最近一个 `break_between(line_break_class(...), ...)` 合法断点切分，无合法断点（或断点就在行首）时硬切；`wrap` 为假只按显式换行切。`line_visual_order(gs, start, end): Vec<usize>`——行内字素簇视觉顺序，调 `bidi_levels(&cps, 0)`，纯 LTR 原样返回，含 RTL 时按 UAX #9 L2 从最高级别降到 1 逐级反转连续段。
- **样式**（`packages/lxui/style.lx`）：`Style` 新增 `pub text_align: Align`（默认 `Align::Start`），`dup()` 同步拷贝，链式 `text_align(a)`；`Align::Center` 居中、`Align::End` 右对齐，其余值按 `Start`。
- **paint 接入**（`packages/lxui/paint.lx`）：`paint_text` 改用 `layout_lines` 折行（取代原先逐字素贪心折行，原有 font_demo/paint_demo 输出不变），每行按 `line_visual_order` 重排后绘制；行起点按 `Style.text_align` 在内容矩形内对齐；`line_clamp` 与底部裁剪口径不变；非 ASCII 仍回退占位圆角块。
- **边界（明确不做）**：平台字体光栅化（仍内置 8×8 点阵 ASCII + 非 ASCII 占位块）；垂直对齐（只做水平对齐）；按段落基础方向推断（`line_visual_order` 固定 `base_level=0`，纯 RTL 段落按 L2 仍整行反转，但数字等弱类型级别未按段落 RTL 基线重算）；断行按字素宽累加而非 shaping 的 x_advance（shaping 宽度接入待平台字体 FFI）；行尾空格不悬挂（空格计入上一行宽度）。
- **示例** `packages/lxui/examples/textlayout_demo/`（A–G：UAX #14 断点折行与关闭折行、无断点硬切、显式换行/空段落/尾随换行/空文本、纯 LTR/纯 RTL/混排视觉顺序、Start/Center/End 对齐逐像素、bidi 混排绘制、折行绘制）；回归 `crates/lx/tests/lxui.rs::textlayout_demo_pixel_wrap_bidi_and_align`。
- **踩坑**：`line_visual_order` 里下标循环变量要与 `order.len()`（`usize`）同型，`let mut p = 0` 会推成 i32 报 LX0211；`Style` 加字段必须同步 `default()` 与 `dup()`；`Style` 字段名与链式方法同名（如 `text_align`）合法（同 `padding`/`gap`）；size 10 的 0.6em 字素 cell 宽 6 时点阵抗锯齿会产生部分覆盖灰像素（如 B 首行左缘 `128,128,128,255`），断言要按覆盖率取点。

### 7.28 阶段 2/6 图标：内置图标几何表 `lxui::icons` + paint 按名描边（2026-12-21）

按 §1.1「`cpui-icons` 数据表 lx 可写」与 §4.2 `icons.lx` 落地图标几何表起步集；完整 cpui-icons（3,205 行）数据源当前不可用，先内置 18 个常用线性图标，后续替换/扩充表数据即可。

- **模块**（`packages/lxui/icons.lx`）：`IconPath { points: Vec<f32>, closed: bool }`（24×24 视图框内扁平 x,y 对）；`icon_names(): Vec<str>`（固定顺序 18 个：`check`/`close`/`plus`/`minus`/`menu`/`search`/`home`/`user`/`settings`/`info`/`warning`/`error`/`chevron_left`/`chevron_right`/`chevron_up`/`chevron_down`/`arrow_left`/`arrow_right`）、`icon_count()`、`find_icon(name): i32`（找不到 -1）、`has_icon(name)`、`icon_paths(name): Vec<IconPath>?`（未知名字 `None`）、`paint_icon(bmp, rect, name, color): bool`（按 `min(w,h)/24` 等比缩放，线宽固定 2 个视图框单位，`stroke_line` 圆头描边；未知名字不画返回 false）。
- **paint 接入**（`packages/lxui/paint.lx`）：`Content::Image` 的 `src` 命中 `has_icon` 时用 `theme.foreground` 画图标（`Widget::icon("home", 24)` 直接生效），否则仍走 `paint_image`（`avatar("user.png")`、`image("a.png")` 等路径在 §7.44 起按路径读 PNG 解码绘制，读取/解码失败回退占位框）。
- **边界（明确不做）**：完整 cpui-icons 几何表移植（2026-12-22 第四十一批已从上游源码移植 313 个并保留 13 个兼容名，共 326 个，见 §7.71）；填充图标/多色图标（仅单色描边）；SVG 路径语法解析（表内直接存折线点）；图标缓存/图集（每次按路径描边）；旋转/镜像。
- **示例** `packages/lxui/examples/icons/` 扩展（表查询：数量/下标/存在性/路径数/未知名字；`paint_icon` 与 `render_widget` 逐像素；未知名字回退占位框）；回归 `crates/lx/tests/lxui.rs::icons_demo_icon_grid_layouts_and_prints_expected_rects` 扩到 5 行断言。
- **踩坑**：lx codegen 对 `&vec[i].field` 与 `&vec[i].field` 下标/字段嵌套访问推不出类型（LX0251「代码生成找不到字段 / 无法推断字段访问的类型」），改 `for p in paths` 按值迭代或把 `&Vec<f32>` 传进辅助函数；`match` 表达式直接赋给 `let` 再 `for p in paths` 也推不出类型，改成预声明 `let mut paths: Vec<IconPath>` + 语句式 `match` + `found` 标志；`paint_icon` 返回 `bool` 在 `match` 分支里当语句要写 `let _ = paint_icon(...)`，否则分支类型不一致（LX0211）；`Theme::light().foreground` 是 `#18181b` 不是纯黑；线段端点处 4×4 超采样覆盖率可能不是 100%，逐像素断言取线段中段而非顶点。

### 7.29 lxpf macOS 真实现收尾：字体字形信息 + 剪贴板往返 + 无障碍注册/焦点（2026-12-21）

在 §7.23 骨架与既有 macOS 实现（Cocoa/CoreText）上修掉 ABI/语义缺口，让 `platform_demo` 全量调用不再跳过或崩溃。

- **字体**（`packages/lxpf/ffi/platform.c`）：`lxpf_font_text_width`/`lxpf_font_text_height` 改用已加载的 `CTFont`（`kCTFontAttributeName` 属性字典 + 按 UTF-8 字节长度建 `CFString`，不再忽略 font 句柄走默认字体；高度 = ascent+descent，26.6 定点像素）；`lxpf_font_glyph_count` 按传入长度数 UTF-8 码点；`lxpf_font_glyph_info` 修正为与生成 C 一致的按值返回 ABI（`PlatformGlyphInfo lxpf_font_glyph_info(void*, const char*, int64_t, int64_t)`，此前误写成 `void(..., int64_t, PlatformGlyphInfo*)` 导致调用崩溃），用 CoreText `CTLineGetGlyphRuns`/`CTRunGetAdvances`/`CTRunGetStringIndices` 取字形推进与字符下标，`codepoint` = 该字形起始字符的 Unicode 码点、`cluster` = 输入 UTF-8 字节偏移、`x_advance` = 26.6 定点像素；`lxpf_font_load` 释放 descriptors 数组、`lxpf_font_destroy` 释放 `CTFont`。
- **剪贴板**：读写改用现代 UTI `public.utf8-plain-text`；写按 `text_len` 用 `initWithBytes:length:encoding:`（不依赖 NUL 终止），失败返回 -1；读返回 4096 字节静态缓冲（lx 侧 `lx_ffi_str_cstr` 立即深拷贝，调用方不 free；超长截断）。
- **文件对话框**：返回值从 `malloc` 拷贝改为 4096 字节静态缓冲（lx 侧 `lx_ffi_str_cstr` 立即深拷贝，调用方不 free，与剪贴板/路径同口径）。
- **无障碍**：`lxpf_a11y_register` 修正 ABI 为 `(nodes, len, count)`（此前缺 len 参数把 count 读错），macOS 侧拷入静态注册表（最多 256 节点，count 越界/超限返回 -1）；`lxpf_a11y_focus` 校验 `0 <= index < 已注册数量`，越界返回 -1（NSAccessibility 平台绑定仍后置）。
- **边界（明确不做）**：Linux（GTK/Cairo）与 Windows（Win32/DirectWrite）实现（仍 stub）；NSAccessibility / AT-SPI / UIA 平台绑定；字体光栅化（本批仍只给度量与字形信息，已于 §7.30 落地 `font_rasterize`）；`present_frame` 真实像素帧（demo 仍传 null 验证返回 -1）；文件对话框模态调用（demo 不触发）。
- **示例与回归**：`packages/lxpf/examples/platform_demo/main.lx` 补 `font_glyph_info`（g0='H' 码点 72/cluster 0、g4='o' 码点 111/cluster 4、推进 > 0）、`font_destroy=0`、剪贴板写入→读回一致、无障碍 2 节点注册与越界焦点 -1；`crates/lx/tests/platform_ffi.rs::platform_ffi_macos_impl` 断言同步。
- **踩坑**：lx FFI 的 `str` 形参（`borrow`）在生成的 C 原型里展开为 `(const char*, int64_t len)`，`Vec<T>` 形参展开为 `(T*, int64_t len)` 后再跟显式实参——C shim 签名必须逐个对上，否则编译期不报错、运行期崩溃或读错参数；C 侧返回 `const char*` 给 lx `str` 时生成代码走 `lx_ffi_str_cstr`（`strlen` 拷贝），C 侧静态缓冲即可、不必 malloc；`CFAttributedStringCreate` 要带 `kCTFontAttributeName` 属性字典才是用指定字体测量。

### 7.30 lxpf 平台字体光栅化：CoreText 文本 → 8-bit alpha 位图（2026-12-21）

在 §7.29 字体度量/字形信息之上补光栅化入口，让上层（后续 lxui paint 或离屏测试）能把文本画成真实字形覆盖位图；仍只在 `lxpf` 包内，`lxui` 保持纯 lx。

- **API**（`packages/lxpf/font.lx`）：`font_rasterize(font: Ptr<Font>, text: str, size: i32, out: &mut [u8], width: i32, height: i32): i32`。`size` 为 26.6 定点像素字号（`<= 0` 用字体加载时的 12pt）；`out` 为行主序、自上而下的 8-bit alpha 覆盖位图（每像素 0-255），长度须 `>= width * height`，函数先清零再绘制；基线放在 `(0, height - ascent)`，超出位图的部分裁剪。返回 0 成功，参数非法/缓冲过短/未实现平台返回 -1。
- **C shim**（`packages/lxpf/ffi/platform.c`）：lx 生成原型为 `(void*, const char*, int64_t, int32_t, uint8_t*, int64_t, int32_t, int32_t)`（`str` 展开 text+len，`&mut [u8]` 展开 ptr+len，再接显式实参）；macOS 用 `CTFontCreateCopyWithAttributes` 按字号派生字体（临时字体用完 `CFRelease`）、复用 `lxpf_make_line` 建行、`CGBitmapContextCreate(..., kCGImageAlphaOnly)` + `CGContextSetGrayFillColor(1.0, 1.0)` + `CGContextSetTextPosition(0, height - ascent)` + `CTLineDraw`；非 Apple 平台直接返回 -1。
- **边界（明确不做）**：字形级/逐字素光栅与字形缓存（每次整行重画）；子像素定位与 LCD 次像素抗锯齿（仅灰度 alpha 覆盖）；彩色/emoji 字形；`lxui::paint` 接入（仍走内置 8×8 点阵 ASCII，非 ASCII 占位）；Linux（FreeType）/Windows（DirectWrite）实现（仍 stub）。
- **示例与回归**：`packages/lxpf/examples/platform_demo/main.lx` 第 4 节补 `font_rasterize(font, "Hi", 32*64, &mut buf[..], 64, 48)`，统计有墨像素与峰值覆盖并打印 `raster=0 ink=346 peak=255`，再用 1 字节缓冲验证 `raster_bad=-1`；`crates/lx/tests/platform_ffi.rs::platform_ffi_macos_impl` 断言 `raster=0`、`0 < ink < 64*48`、`peak=255`、`raster_bad=-1`。
- **踩坑**：`&mut [u8]` 形参在生成 C 里是 `(uint8_t*, int64_t len)`，C 侧必须在显式 `width`/`height` 前多接一个 `out_len`；`kCGImageAlphaOnly` 位图上下文里填充色 alpha 决定覆盖值，必须 `CGContextSetGrayFillColor(ctx, 1.0, 1.0)` 否则全黑（全 0）；CGBitmapContext 内存第 0 行对应图像顶部，默认 CG 坐标系原点在左下，基线 `height - ascent` 即得到自上而下正立的字形；`CTFontCreateCopyWithAttributes` 返回新引用需释放，不能释放传入的 `font`。

### 7.31 输入控件细化第一批：`Slider`/`RangeSlider` 真实绘制（2026-12-21）

阶段 5 的 `slider`/`range_slider` 此前只是 `Content::Drawing` 占位且忽略 `value`/`max`；本批补专属 Content 变体与 paint 绘制，仍纯 lx。

- **Content**（`packages/lxui/widget.lx`）：新增 `Slider { value: f32, max: f32 }` 与 `RangeSlider { min: f32, max: f32 }`（范围滑块轨道域固定 0..100，`min`/`max` 为选中区间端点）；`intrinsic_size` 均为 `(0, 6)`；`Widget::slider`/`Widget::range_slider` 改用新变体（style 保留 `w`/`h(6)`/`rounded(3)`，去掉冗余 `bg`）。
- **paint**（`packages/lxui/paint.lx`）：`paint_slider` 画 `theme.muted` 圆角轨道 + 按 `clamp01(value/max)`（`max <= 0` 按 0）的 `theme.accent` 填充 + 填充末端的圆形滑块（`h/2` 半径 accent 外圈 + `h/2 - 1.5*scale` 的 accent_foreground 内芯）；`paint_range_slider` 画 muted 轨道 + `[min,max]` 区间 accent 填充 + 两端各一个滑块（越界钳制、`min > max` 自动交换）。
- **无障碍/断言**：`accessibility.lx` 新增 `ROLE_SLIDER = 12`，Slider/RangeSlider 推断为该角色；`frame/assertions.lx` 新增 `KIND_SLIDER = 9`/`KIND_RANGE_SLIDER = 10`（Content 十一个变体）。
- **边界（明确不做）**：交互拖动/键盘步进（仍由上层事件层接入）；`color_picker`/`date_picker`/`date_range_picker`/`calendar`/`spinner`/`skeleton` 仍为 Drawing 占位；滑块尺寸/样式定制（固定 6px 轨道、固定主题色）；方向（水平/垂直）。
- **示例与回归**：`packages/lxui/examples/paint_demo/main.lx` 追加 L 段（slider(50,100,80) 与 range_slider(25,75,80) 逐像素断言：填充 accent `37,99,235,255`、轨道 muted `244,244,245,255`、滑块中心白 `255,255,255,255`）；`examples/input_widget_demo/` 输出 `slider_kind=9`/`range_slider_kind=10`；`crates/lx/tests/lxui.rs` 两例断言同步。
- **踩坑**：`Content` 新增变体必须同步 `widget.lx` 的 `intrinsic_size`、`accessibility.lx` 的 `infer_role`、`frame/assertions.lx` 的 `content_kind` 与 `paint.lx` 的 `paint_content` 四处 match（都无通配臂，漏一处编译报错）；`Content::Slider` 不携带宽度，固有宽给 0 靠 `Style.w` 固定；滑块圆用外圈 accent + 内芯 accent_foreground 才能在 accent 填充和 muted 轨道上都可见。

### 7.32 输入控件细化第二批：`Progress`/`Spinner`/`Skeleton` 真实绘制（2026-12-21）

阶段 5 第二批的 `progress` 借用 `Content::Rule` 厚度画填充、`spinner`/`skeleton` 用 `Content::Drawing` 占位；本批补专属 Content 变体与 paint 绘制，仍纯 lx。

- **Content**（`packages/lxui/widget.lx`）：新增 `Progress { value: f32, max: f32 }`、`Spinner { size: f32, frame: u32 }`、`Skeleton { width: f32, height: f32, shimmer: f32 }`；`intrinsic_size` 分别为 `(0, 8)`、`(size, size)`、`(width, height)`；`Widget::progress`/`spinner`/`skeleton` 改用新变体（`progress` style 为 `w(w).h(8).rounded(4)`，去掉旧 bg），另加 `Widget::spinner_frame(size, frame)` 与 `Widget::skeleton_shimmer(w, h, shimmer)`。
- **paint**（`packages/lxui/paint.lx`）：`paint_progress` 画 `theme.muted` 圆角轨道 + 按 `clamp01(value/max)`（`max <= 0` 按 0）的 `theme.accent` 填充；`paint_spinner` 画 8 点环（固定 8 方向单位向量表 `ring_dir`，点半径 `max(side*0.12, 1*scale)`，环半径 `side/2 - 点半径`，`frame % 8` 高亮点 accent、其余 muted）；`paint_skeleton` 画 muted 圆角块（圆角 `min(4*scale, h/2)`），`shimmer > 0` 时在 `(width - 0.3*width) * clamp01(shimmer)` 处叠 30% 宽白色 0.55 alpha 高光带。
- **无障碍/断言**：`accessibility.lx` 新增 `ROLE_PROGRESS = 13`，Progress/Spinner 推断为该角色，Skeleton 为装饰性 `ROLE_NONE`；`frame/assertions.lx` 新增 `KIND_PROGRESS = 11`/`KIND_SPINNER = 12`/`KIND_SKELETON = 13`（Content 十四个变体）。
- **边界（明确不做）**：动画计时/帧推进（`frame`/`shimmer` 由调用方逐帧传入）；不确定进度（indeterminate）；多段进度/百分比文本；`color_picker`/`date_picker`/`date_range_picker`/`calendar` 仍为 Drawing 占位。
- **示例与回归**：`packages/lxui/examples/paint_demo/main.lx` 追加 L 段（progress(50,100,80) 填充 accent `37,99,235,255`/轨道 muted `244,244,245,255`；spinner_frame(20,2) 高亮点 accent/对侧点 muted；skeleton_shimmer(80,12,0.5) 底色 muted/高光 `250,250,251,255`），E 段进度像素随主题色更新（原 `38,115,230` → `37,99,235`），滑块段顺延为 M；`text_widget_demo` 输出 `skeleton_w=... kind=13`/`spinner_size=... kind=12`/`progress=70/100 kind=11`；`crates/lx/tests/lxui.rs` 两例断言同步。
- **踩坑**：`progress` 此前借 `Content::Rule` 的 `thickness` 当填充宽度，改专属变体后 `paint_rule` 语义不变（细线/进度条宽度分支仍保留给直接构造的 Rule）；`Content` 新变体同样要同步 `intrinsic_size`/`infer_role`/`content_kind`/`paint_content` 四处 match；`column` 布局默认不拉伸交叉轴，Spinner 的 `size` 与像素坐标才可精确断言；骨架高光经 alpha 合成在 muted 上得 `250,250,251,255`。

### 7.33 输入控件细化第三批：`ColorPicker`/`DatePicker`/`DateRangePicker`/`Calendar` 真实绘制（2026-12-21）

阶段 5 的 `color_picker`/`date_picker`/`date_range_picker`/`calendar` 此前都是 `Content::Drawing` 占位；本批补专属 Content 变体与 paint 绘制，仍纯 lx。

- **Content**（`packages/lxui/widget.lx`）：新增 `ColorPicker { color: Color }`、`DatePicker { day: i32 }`、`DateRangePicker { start: i32, end: i32 }`、`Calendar { selected: i32 }`；`intrinsic_size` 均为 `(0, 0)`；`Widget::color_picker`/`date_picker`/`date_range_picker`/`calendar` 改用新变体（style 保留 `w`/`h`/`rounded(6)`），另加 `Widget::color_picker_color(w, h, color)`、`date_picker_day(w, h, day)`、`date_range_picker_range(w, h, start, end)`、`calendar_selected(w, h, selected)`。
- **paint**（`packages/lxui/paint.lx`）：`paint_color_picker` 画 `color` 圆角色块 + `theme.border` 1px 边框；`paint_date_picker` 画 `theme.surface` 圆角框 + 边框 + 左侧日历图形（`paint_calendar_glyph`：1.5px 框 + 顶部横线 + 2×2 `muted_foreground` 点），`day > 0` 时右侧画 `theme.accent` 指示点；`paint_date_range_picker` 画日历图形 + 右侧 `theme.muted` 轨道 + 按 `clamp01(day/31)` 的 `theme.accent` 区间条与两端点（自动交换、越界钳制）；`paint_calendar` 画 `theme.surface` 圆角框 + 边框 + 6 行 × 7 列日期格（格边长 `min(cw, ch) * 0.55`，`selected` 1..42 行主序命中画 `theme.accent`，其余 `theme.muted`）；2026-12-31 补：1..31 格在格心绘制日期数字（`theme.foreground`，选中格用 `theme.accent_foreground`），字号 12pt 且仅当格宽 ≥ `12*scale + 6*scale` 时绘制以兼容迷你日历；32..42 为月末补位，未选中时不画空方块。
- **无障碍/断言**：`accessibility.lx` 新增 `ROLE_GRID = 14`（Calendar）、`ROLE_TEXTBOX = 15`（DatePicker/DateRangePicker），ColorPicker 推断为 `ROLE_GRAPHIC`；`frame/assertions.lx` 新增 `KIND_COLOR_PICKER = 14`/`KIND_DATE_PICKER = 15`/`KIND_DATE_RANGE_PICKER = 16`/`KIND_CALENDAR = 17`（Content 十八个变体）。
- **边界（明确不做）**：弹出面板/交互选择（仍由上层事件层接入）；色板/色相条、日期文本与月份标题、星期表头（依赖文本排版接入）；`select`/`combobox`/`time_input` 等其余 input 仍占位。（2026-12-21 已改为专属 Content 变体，见 §7.34。）
- **示例与回归**：`packages/lxui/examples/paint_demo/main.lx` 追加 N 段（color_picker_color(30,20,red) 色块 `200,40,60,255`/边框 `228,228,231,255`；date_picker_day(80,24,15) 日历图形点 `109,109,118,255`/横线抗锯齿 `214,214,219,255`/选中点 accent；date_range_picker_range(80,24,10,20) 区间条 accent/轨道 muted；calendar_selected(70,60,10) 选中格 accent/未选格 muted/间隙白）；`examples/input_widget_demo/` 输出 `color_picker_kind=14`/`date_picker_kind=15`/`date_range_picker_kind=16`/`calendar_kind=17`；`crates/lx/tests/lxui.rs` 两例断言同步。
- **踩坑**：`match &w.content` 的 Copy 字段绑定已是值，不能再解引用（`*color`/`*day` 会报 `LX0228`）；`stroke_box` 的 1.5px 线宽在整数像素中心经抗锯齿得到 `214,214,219,255` 而非 `border_strong` 原值，断言按实际合成结果写；色块圆角半径需 `min(6*scale, min(w,h)/2)` 否则窄控件圆角越界。

### 7.34 输入控件细化第四批：`TextInput`/`Textarea`/`NumberInput`/`Select`/`Combobox`/`TimeInput` 真实绘制（2026-12-21）

阶段 5 的文本类输入此前都用 `Content::Text` 画 placeholder 文本；本批补专属 Content 变体与 paint 绘制，仍纯 lx。

- **Content**（`packages/lxui/widget.lx`）：新增 `TextInput { text: str, placeholder: str }`、`Textarea { text, placeholder }`、`NumberInput { text, placeholder }`、`Select { text, placeholder }`、`Combobox { text, placeholder }`、`TimeInput { text, placeholder }`；`intrinsic_size` 单行 `(0, 32)`、Textarea `(0, 64)`；六个构造函数改用新变体（`Style::default().w_fill().rounded(6).h(32)`，textarea 用给定 `h`），另加 `text_input_value`/`textarea_value`/`number_input_value`/`select_value`/`combobox_value`/`time_input_value`。
- **paint**（`packages/lxui/paint.lx`）：`paint_input_box` 画 `theme.surface` 圆角框 + `theme.border` 1px 边框；`paint_input_text` 有值时以 `theme.foreground` 画文本，否则以 `theme.muted_foreground` 画 placeholder（14px，Textarea 折行）；NumberInput 右侧上下步进箭头、Select 右侧竖分隔线 + 下拉箭头、Combobox 右侧下拉箭头、TimeInput 右侧时钟图形（圆 + 时针/分针），图形均为 `theme.muted_foreground`。
- **无障碍/断言**：`accessibility.lx` 新增 `ROLE_COMBOBOX = 16`（Select/Combobox），TextInput/Textarea/NumberInput/TimeInput 推断为 `ROLE_TEXTBOX`；`frame/assertions.lx` 新增 `KIND_TEXT_INPUT = 18`/`KIND_TEXTAREA = 19`/`KIND_NUMBER_INPUT = 20`/`KIND_SELECT = 21`/`KIND_COMBOBOX = 22`/`KIND_TIME_INPUT = 23`（Content 二十四个变体）。
- **边界（明确不做）**：输入光标/选区/IME、滚动与焦点态（仍由上层事件层接入）；数据源下拉列表与弹出面板；文本类输入宽度由 `w_fill()` 撑满父容器，不提供固定宽度构造器。
- **示例与回归**：`packages/lxui/examples/paint_demo/main.lx` 追加 O 段（text_input_value("Ada","name") 边框 `228,228,231,255`/surface 白/文本 `24,24,27,255`；textarea 占位 `146,146,152,255`；number_input_value 步进箭头 `176,176,181,255`；select_value 分隔线 `242,242,243,255`/下拉箭头 `140,140,147,255`；combobox_value 下拉箭头 `140,140,147,255`；time_input_value 时钟 `119,119,127,255`/指针 `146,146,152,255`）；`examples/input_widget_demo/` 输出 `text_input_kind=18`/`textarea_kind=19`/`number_input_kind=20`/`select_kind=21`/`combobox_kind=22`/`time_input_kind=23`；`crates/lx/tests/lxui.rs` 两例断言同步。
- **踩坑**：六个构造函数原先把宽度留给固有尺寸（`Content::Text` 固有宽 0），在 `column` 里会得到 0 宽矩形导致 paint 什么都不画，必须加 `w_fill()` 撑满父容器；`paint_text` 的 14px 字形经覆盖率抗锯齿，占位/图标像素是混合色（`146,146,152,255` 等）而非 `muted_foreground` 原值，断言按实际合成结果写；`stroke_line` 端点像素同样会抗锯齿。

### 7.35 展示与按钮控件细化第五批：`Button`/`Toggle`/`Badge`/`Alert`/`Kbd`/`Empty` 真实绘制（2026-12-21）

阶段 5 的按钮与展示类控件此前用 `Content::Text` + 硬编码颜色；本批补专属 Content 变体与 paint 绘制，统一走主题色，仍纯 lx。

- **Content**（`packages/lxui/widget.lx`）：新增 `Button { label: str, variant: str }`、`Toggle { on: bool, label: str }`、`Badge { text: str, color: Color }`、`Alert { text: str, level: str }`、`Kbd { key: str }`、`Empty { text: str }`；`intrinsic_size` 分别为 `(0, 32)`/`(0, 32)`/`(0, 20)`/`(0, 36)`/`(0, 20)`/`(0, 20)`；六个构造函数改用新变体并统一 `w_fill()`（badge 胶囊高 20、alert 高 36、kbd/empty 高 20、button/toggle 高 32）。
- **paint**（`packages/lxui/paint.lx`）：`paint_button` 按 variant 取 `theme.accent`/`theme.danger`/`theme.muted` 圆角底，primary/danger 用白字、secondary 用 `theme.foreground` + `theme.border` 边框；`paint_toggle` 选中态 accent 底 + accent_foreground 字，未选中 muted 底 + border + foreground 字；`paint_badge` 胶囊底（`height/2` 圆角）+ 居中 12px 白字；`paint_alert` 按 level 取 accent/danger/警告橙圆角底 + 左对齐 14px 白字（折行）；`paint_kbd` muted 底 + border 圆角键帽 + 居中 12px foreground 字；`paint_empty` 居中 14px `muted_foreground` 文本（折行）。文字均按矩形高度垂直居中。
- **无障碍/断言**：`accessibility.lx` 新增 `ROLE_ALERT = 17`（Alert），Button/Toggle 推断为 `ROLE_BUTTON`（Toggle 的 `on` 映射 `checked`），Badge/Kbd/Empty 为 `ROLE_TEXT`，标签分别取 `label`/`text`/`key`；`frame/assertions.lx` 新增 `KIND_BUTTON = 24`/`KIND_TOGGLE = 25`/`KIND_BADGE = 26`/`KIND_ALERT = 27`/`KIND_KBD = 28`/`KIND_EMPTY = 29`（Content 三十个变体）。
- **边界（明确不做）**：hover/press/禁用态、图标前缀与加载态；按钮/徽标/键帽宽度由 `w_fill()` 撑满父容器，不提供固定宽度构造器；警告条多行折行受固定高度约束。
- **示例与回归**：`packages/lxui/examples/paint_demo/main.lx` 追加 P 段（button primary `37,99,235,255`/secondary `244,244,245,255` + 边框 `229,229,232,255`；toggle on/off 同色；badge 红底 `200,40,60,255`；alert error `220,38,38,255`；kbd muted 底 + border；empty 白底 + 425 个非白像素）；`examples/text_widget_demo/` 输出 `badge_kind=26`/`alert_kind=27`/`kbd_kind=28`/`empty_kind=29`，`examples/input_widget_demo/` 输出 `button_kind=24`/`toggle_kind=25`；`crates/lx/tests/lxui.rs` 三例断言同步。
- **踩坑**：`stroke_box` 在圆角边缘的 1px 边框经抗锯齿合成（x=10 处为 `229,229,232,255` 而非 `theme.border` 原值 `228,228,231,255`），断言按实际像素写；`paint_text` 的垂直居中需手动按 `(rect.height - size*scale)/2` 偏移文本矩形，否则贴顶；空状态文字居中断言用 `count_non` 统计非白像素（425）比点采样更稳。

### 7.36 浮层与菜单控件细化第六批：`MenuItem`/`Submenu`/`MenuLabel`/`MenuSeparator`/`Toast`/`Tooltip` 真实绘制（2026-12-21）

阶段 5 的菜单项与文本提示此前用 `Content::Text` + 硬编码颜色；本批补专属 Content 变体与 paint 绘制，统一走主题色，仍纯 lx。

- **Content**（`packages/lxui/widget.lx`）：新增 `MenuItem { label: str }`、`Submenu { label: str }`、`MenuLabel { label: str }`、`MenuSeparator`、`Toast { message: str }`、`Tooltip { text: str }`；`intrinsic_size` 分别为 `(0, 32)`/`(0, 32)`/`(0, 28)`/`(0, 1)`/`(0, 36)`/`(0, 24)`；六个构造函数改用新变体并统一 `w_fill()`（menu_item/submenu h32、menu_label h28、menu_separator h1、toast h36、tooltip h24）。
- **paint**（`packages/lxui/paint.lx`）：`paint_menu_item` 左对齐 14px `theme.foreground` 文本（左侧 padding 10），`submenu=true` 时右侧画 1.5px `theme.muted_foreground` 折线箭头；`paint_menu_label` 左对齐 12px `theme.muted_foreground` 文本；`paint_menu_separator` 画 1px `theme.border` 横线；`paint_toast` 深色圆角底（`rgba(0.2,0.2,0.22,1)`、圆角 8）+ 左对齐 14px 白色折行文本（padding 10）；`paint_tooltip` 深色圆角底（`rgba(0.15,0.15,0.18,1)`、圆角 6）+ 左对齐 12px 白色文本（padding 8）。文字均按矩形高度垂直居中。
- **无障碍/断言**：`accessibility.lx` 新增 `ROLE_MENUITEM = 18`（MenuItem/Submenu）与 `ROLE_STATUS = 19`（Toast），MenuLabel/Tooltip 为 `ROLE_TEXT`，MenuSeparator 为 `ROLE_NONE`（装饰性跳过），标签取 label/message/text；`frame/assertions.lx` 新增 `KIND_MENU_ITEM = 30`/`KIND_SUBMENU = 31`/`KIND_MENU_LABEL = 32`/`KIND_MENU_SEPARATOR = 33`/`KIND_TOAST = 34`/`KIND_TOOLTIP = 35`（Content 三十六个变体），`texts`/`count_text` 收集新变体文本。
- **边界（明确不做）**：hover/选中/禁用态、快捷键提示与图标槽；菜单容器（popover/dialog/menu 等）仍为带阴影背景的 Box 容器；toast/tooltip 宽度由 `w_fill()` 撑满父容器，不提供固定宽度构造器。
- **示例与回归**：`packages/lxui/examples/paint_demo/main.lx` 追加 Q 段（menu_item 白底 + 文本 `24,24,27,255`；submenu 箭头 `121,121,129,255`；menu_label 文本 `219,219,221,255`；menu_separator `228,228,231,255`；toast 底 `51,51,56,255` + 白字；tooltip 底 `38,38,46,255` + 白字）；`examples/overlay_widget_demo/` 输出 `menu_item_kind=30`/`submenu_kind=31`/`menu_label_kind=32`/`menu_separator_kind=33`/`toast_kind=34`/`tooltip_kind=35`；`crates/lx/tests/lxui.rs` 两例断言同步。
- **踩坑**：子菜单箭头位置按 `rect.right() - 12*scale` 计算（不是 `rect.x + rect.width` 之外的坐标），断言前先确认容器矩形 `x=10,width=80` 时的实际右边界 90；箭头与文字像素经抗锯齿，断言取实际合成色（`121,121,129,255`、`219,219,221,255`）；`MenuSeparator` 是单元变体（无字段），match 时写 `Content::MenuSeparator =>` 而非 `{ .. }`。

### 7.37 表单与容器控件细化第七批：`SidebarItem`/`Field`/`Dialog`/`AlertDialog` 真实绘制（2026-12-21）

阶段 5 的侧栏项、表单字段与对话框此前用 `Content::Text`/`Content::Box` 且丢弃 `label`/`title`；本批补专属 Content 变体与 paint 绘制，统一走主题色，仍纯 lx。

- **Content**（`packages/lxui/widget.lx`）：新增 `SidebarItem { label: str, active: bool }`、`Field { label: str }`、`Dialog { title: str }`、`AlertDialog { title: str }`；`intrinsic_size` 分别为 `(0, 32)`/`(0, 20)`/`(0, 48)`/`(0, 48)`；`sidebar_item` 改为未选中变体并新增 `sidebar_item_active`；`field` 改 `Content::Field` 且 `.w_fill().pt(20)`；`dialog`/`alert_dialog` 改 `Content::Dialog`/`Content::AlertDialog` 且 `.w_fill().pt(48)`（顶部 48px 标题区，子节点下移）。
- **paint**（`packages/lxui/paint.lx`）：`paint_sidebar_item` 选中态画 `theme.accent` 圆角行底（圆角 6）+ `accent_foreground` 文字，未选中透明底 + `theme.foreground` 文字，左 padding 10、14px 垂直居中；`paint_field` 在顶部 20px 标签带画左对齐 12px `theme.muted_foreground` 标签；`paint_dialog_title` 在 `rect.y + 20*scale` 处画左对齐 16px `theme.foreground` 标题（`Dialog`/`AlertDialog` 共用）。Field/Dialog/AlertDialog 的 paint 使用节点原始 `rect`（不是内缩后的 `content`），否则标签/标题会被 padding 再偏移并因宽度不足被裁掉。
- **无障碍/断言**：`accessibility.lx` 新增 `ROLE_DIALOG = 20`（Dialog/AlertDialog），SidebarItem 推断为 `ROLE_LINK`（`active` 映射 `checked`）、Field 为 `ROLE_GROUP`，标签分别取 label/title；`frame/assertions.lx` 新增 `KIND_SIDEBAR_ITEM = 36`/`KIND_FIELD = 37`/`KIND_DIALOG = 38`/`KIND_ALERT_DIALOG = 39`（Content 四十个变体），`texts`/`count_text` 收集新变体文本。
- **边界（明确不做）**：侧栏项 hover/图标槽/折叠态；字段必填星号/错误提示/帮助文本；对话框关闭按钮、遮罩、按钮栏与焦点陷阱；其余浮层容器（popover/sheet/drawer/menu 等）仍为 Box 容器。
- **示例与回归**：`packages/lxui/examples/paint_demo/main.lx` 追加 R 段（sidebar 未选中白底 + 选中 accent `37,99,235,255` + 文本 `24,24,27,255`；field 标签 `182,182,187,255` + 输入框边框 `228,228,231,255` + 占位文本 `109,109,118,255`；dialog 标题 `24,24,27,255` + 主按钮 `37,99,235,255`；alert_dialog 标题 + 次按钮 `244,244,245,255`）；`examples/input_widget_demo/` 输出 `sidebar_item_kind=36`/`sidebar_item_active=Home`/`field_label=Name`/`field_kind=37`，`examples/overlay_widget_demo/` 输出 `dialog_title=Confirm`/`dialog_kind=38`/`alert_dialog_title=Warn`/`alert_dialog_kind=39`；`crates/lx/tests/lxui.rs` 三例断言同步。
- **踩坑**：`paint_content` 传给各 arm 的 `content` 是内缩 padding 后的矩形，标签/标题类内容必须显式传原始 `rect`；`field`/`dialog`/`alert_dialog` 在 column 父容器中默认不拉伸，须 `w_fill()` 才会撑满父宽（否则宽度 0 画不出文字）；16px 标题在窄对话框里会超出内容宽（`paint_text` 不裁剪），演示用 140px 宽根容器避免溢出。

### 7.38 数据组控件细化第八批：`List`/`KeyedList`/`Table`/`TableColumn`/`Tree`/`TreeItem`/`Pagination`/`DescriptionList` 真实绘制（2026-12-21）

阶段 5 的数据组 8 个标签此前统一用 `Content::Box` 容器；本批补专属 Content 变体与 paint 绘制（行分隔、表格外框、列标题、树引导线/节点箭头、页码指示），仍纯 lx。

- **Content**（`packages/lxui/widget.lx`）：新增 `List { divided: bool }`、`KeyedList { divided: bool }`、`Table { bordered: bool }`、`TableColumn { title: str }`、`Tree`、`TreeItem { label: str, expanded: bool, depth: u32 }`、`Pagination { page: u32, total: u32 }`、`DescriptionList`；`intrinsic_size` 中 TableColumn（有标题）/TreeItem（有文字）为 `(0, 24)`，其余 `(0, 0)`。八个原构造函数改用新变体并统一 `w_fill()`（pagination 为 `Style::row().w_fill()`）；`list`/`keyed_list` 默认 `divided: true`、`table` 默认 `bordered: true`；新增 `list_plain`（不分隔）、`table_column_titled(title, children)`（`pt(24)`）、`tree_item_label(label, expanded, depth, children)`（`pt(24)`）、`pagination_pages(page, total, children)`。
- **paint**（`packages/lxui/paint.lx`）：`paint_data_separators` 在 List/KeyedList/Table/DescriptionList 的相邻子节点根节点顶边画 1px `theme.border` 横线（`paint_node` 在子节点之后调用，clip/opacity 图层路径同样调用）；`paint_table_frame` 用 `stroke_box` 画 1px `theme.border` 外框；`paint_table_column_title` 在顶部 24px 标题带画左对齐 12px `theme.muted_foreground` 标题（原始 `rect`）；`paint_tree_guide` 在 `rect.x + 8*scale` 画 1px `theme.border` 竖直引导线；`paint_tree_item` 按 `depth * 16 * scale` 缩进，展开画向下折线箭头、折叠画向右箭头（1.5px `theme.muted_foreground`），文字左对齐 14px `theme.foreground`；`paint_pagination` 在 `total > 0` 时右侧右对齐画 `page/total` 12px `theme.muted_foreground`。
- **无障碍/断言**：`accessibility.lx` 新增 `ROLE_TABLE = 21`（Table）、`ROLE_TREE = 22`（Tree）、`ROLE_TREEITEM = 23`（TreeItem）、`ROLE_LIST = 24`（List/KeyedList/DescriptionList）；TableColumn/Pagination 为 `ROLE_GROUP`；TreeItem 的 `expanded` 映射到 `A11yState.expanded`；标签取 TableColumn.title / TreeItem.label。`frame/assertions.lx` 新增 `KIND_LIST = 40`/`KIND_KEYED_LIST = 41`/`KIND_TABLE = 42`/`KIND_TABLE_COLUMN = 43`/`KIND_TREE = 44`/`KIND_TREE_ITEM = 45`/`KIND_PAGINATION = 46`/`KIND_DESCRIPTION_LIST = 47`（Content 四十八个变体），`texts`/`count_text` 收集 TableColumn/TreeItem 文本。
- **边界（明确不做）**：列表 hover/选中态与虚拟滚动；表格排序/列宽拖拽/斑马纹；树节点点击展开/折叠交互与多级缩进引导线；分页按钮生成与跳页；描述列表 label/value 对齐布局；`keyed_list` 的 key 复用仍由上层 Id 派生。
- **示例与回归**：`packages/lxui/examples/paint_demo/main.lx` 追加 S 段（list/keyed_list/table/description_list 行分隔 `242,242,243,255`、table 外框 `228,228,231,255`、table_column 标题 `109,109,118,255`、tree 引导线 `242,242,243,255` + 箭头 `176,176,181,255` + 文字 `197,197,198,255`、pagination 页码 `109,109,118,255`）；`examples/data_widget_demo/` 追加 8 个种类编码与 `table_column_title=Name`/`tree_item_label=Root`；`crates/lx/tests/lxui.rs` 两例断言同步。
- **踩坑**：数据容器在 column 父容器中默认不拉伸，必须 `w_fill()` 才会撑满父宽（否则宽度 0，分隔线/标题/引导线全画不出）；`stroke_line` 1px 横线落在整数 y 上会与像素格中心错位，得到 50% 混合的 `242,242,243,255`（`stroke_box` 外框是实心 `228,228,231,255`），断言须用实际合成值；`paint_data_separators` 需在子节点绘制之后调用，否则子节点背景会盖住分隔线。

### 7.39 浮层容器控件细化第九批：`Popover`/`Sheet`/`Drawer`/`DropdownMenu`/`ContextMenu`/`MenuBar`/`Menu`/`HoverCard`/`FloatingPanel` 真实绘制（2026-12-21）

阶段 5 的浮层容器此前统一用 `Content::Box` + 背景/阴影样式；本批补专属 Content 变体与 paint 绘制（外框、抓取柄、侧边强调边、菜单栏底边、标题栏），仍纯 lx。

- **Content**（`packages/lxui/widget.lx`）：新增 `Popover { arrow: bool }`、`Sheet`、`Drawer { side: str }`、`DropdownMenu`、`ContextMenu`、`MenuBar`、`Menu`、`HoverCard`、`FloatingPanel { title: str }`；`intrinsic_size` 均为 `(0, 0)`；九个原构造函数改用新变体，新增 `popover_arrow`（带箭头）、`drawer_side(side, children)`（"left"/"right"）、`floating_panel_title(title, children)`（`.pt(32)` 顶部标题带）；`menu_bar` 加 `.w_fill().h(32)`。
- **paint**（`packages/lxui/paint.lx`）：`paint_overlay_surface` 用 `stroke_box` 画 1px `theme.border` 圆角外框（Popover/DropdownMenu/ContextMenu/Menu/HoverCard/FloatingPanel 共用）；`paint_popover` 在 `arrow=true` 时底边居中画 4 行渐窄（8/6/4/2px）`theme.border_strong` 向下三角箭头；`paint_sheet` 顶部居中画 36×4 圆角抓取柄（`theme.border_strong`）；Drawer 在 `side=="left"` 左边、否则右边画 2px `theme.border_strong` 强调边（上下各缩进 8px 圆角）；`paint_menu_bar` 底边画 1px `theme.border` 横线；`paint_floating_panel` 在 `title` 非空时顶部 32px 标题带画左对齐 14px `theme.foreground` 标题 + 底部分隔线（`theme.border`）。容器绘制使用节点原始 `rect`（不是内缩 padding 后的 `content`）。
- **无障碍/断言**：`accessibility.lx` 新增 `ROLE_MENU = 25`（Menu/DropdownMenu/ContextMenu）与 `ROLE_MENUBAR = 26`（MenuBar）；Popover/Sheet/Drawer/HoverCard/FloatingPanel 为 `ROLE_GROUP`，FloatingPanel 标签取 title；`frame/assertions.lx` 新增 `KIND_POPOVER = 48`/`KIND_SHEET = 49`/`KIND_DRAWER = 50`/`KIND_DROPDOWN_MENU = 51`/`KIND_CONTEXT_MENU = 52`/`KIND_MENU_BAR = 53`/`KIND_MENU = 54`/`KIND_HOVER_CARD = 55`/`KIND_FLOATING_PANEL = 56`（Content 五十七个变体），`texts`/`count_text` 收集 FloatingPanel 标题。
- **边界（明确不做）**：hover/打开关闭动画与焦点陷阱、Popover 箭头定位方向（只画底边居中）、Sheet/Drawer 拖拽与遮罩、菜单项 hover/选中与键盘导航、FloatingPanel 关闭/拖拽按钮；容器内边距仍由各构造函数样式决定。
- **示例与回归**：`packages/lxui/examples/paint_demo/main.lx` 追加 T 段（popover 外框 `228,228,231,255` + 箭头 `196,196,204,255`；sheet 外框 + 抓取柄 `196,196,204,255`；drawer 左边 `196,196,204,255` + 上框；dropdown_menu/context_menu/menu/hover_card 外框 + 白底；menu_bar 底边 `228,228,231,255` + 白底；floating_panel 外框 + 分隔线 `228,228,231,255` + 标题 `24,24,27,255` + 白底）；`examples/overlay_widget_demo/` 输出九个容器 kind 编码、`drawer_side` 与 `floating_panel_title`；`crates/lx/tests/lxui.rs` 两例断言同步。
- **踩坑**：`paint_content` 的 `rect` 是节点原始矩形、`content` 才扣 padding，外框/标题栏必须用 `rect`；根容器中相邻浮层的阴影会盖到前一个兄弟的底边（如 popover 箭头、menu_bar 底边被下一个阴影压暗），`paint_demo` 把 popover 与 menu_bar 放进独立小根容器采样以拿到干净的 `theme` 原色；1px `fill_rect` 叠加圆角描边/阴影后颜色可能略偏离 token 原值，断言按实际像素写。

### 7.40 布局与输入容器控件细化第十批：`Resizable`/`AvailableWidth`/`Segmented`/`Steps`/`Breadcrumb`/`ToggleGroup`/`RadioGroup`/`Tabs`/`Collapsible`/`Accordion`/`Form` 真实绘制（2026-12-21）

阶段 5 的布局与输入容器此前统一用 `Content::Box` + 特定 Style 配置；本批补专属 Content 变体与 paint 绘制（调整柄、宽度边界、圆角外框、竖/横分隔线、面包屑箭头、步骤/单选引导线、标签页底边、折叠标题带），仍纯 lx。

- **Content**（`packages/lxui/widget.lx`）：新增 `Resizable`、`AvailableWidth`、`Segmented`、`Steps`、`Breadcrumb`、`ToggleGroup`、`RadioGroup`、`Tabs`、`Collapsible`、`Accordion`、`Form`；`intrinsic_size` 均为 `(0, 0)`。构造函数改用新变体并调整样式：`resizable` 为 `Style::column()`，`available_width` 为 `column().w_fill()`，`segmented` 为 `row().rounded(6)`，`steps` 为 `column().pl(20)`，`breadcrumb` 为 `row().gap(8)`，`toggle_group` 为 `row().rounded(6)`，`radio_group` 为 `column().pl(12)`，`tabs` 为 `column()`，`collapsible` 为 `column().pt(32)`，`accordion` 为 `column()`，`form` 为 `column().gap(12)`。
- **paint**（`packages/lxui/paint.lx`）：`paint_resizable_grip` 在右下角画三枚斜向 2×2 `theme.border_strong` 调整柄（宽高不足 12px 不画）；`paint_available_width_edges` 在左右两侧画 1px `theme.border` 竖线；`paint_steps_guide` 在 `rect.x + 8` 画 1px `theme.border` 竖直引导线；`paint_radio_group_guide` 在 `rect.x + 4` 画 1px `theme.border` 竖线；`paint_tabs_bottom` 在底边画 1px `theme.border` 横线；`paint_collapsible` 在顶部 32px 标题带左侧画向下折线箭头（1.5px `theme.muted_foreground`）并在标题带底部画 1px `theme.border` 分隔线；`paint_data_separators` 扩展为 `mode` 参数：Segmented/ToggleGroup 在相邻子节点间画 1px `theme.border` 竖分隔线，Breadcrumb 在相邻子节点间画 `>` 形箭头（1.5px `theme.muted_foreground`），Accordion 在相邻子节点顶边画 1px `theme.border` 横分隔线；Segmented/ToggleGroup/Accordion/Form 复用 `paint_overlay_surface` 画 1px `theme.border` 圆角外框。容器绘制使用节点原始 `rect`。
- **无障碍/断言**：`accessibility.lx` 新增 `ROLE_NAVIGATION = 27`（Breadcrumb）、`ROLE_TABLIST = 28`（Tabs）、`ROLE_FORM = 29`（Form）；Resizable/AvailableWidth/Segmented/Steps/ToggleGroup/RadioGroup/Collapsible/Accordion 为 `ROLE_GROUP`。`frame/assertions.lx` 新增 `KIND_RESIZABLE = 57`/`KIND_AVAILABLE_WIDTH = 58`/`KIND_SEGMENTED = 59`/`KIND_STEPS = 60`/`KIND_BREADCRUMB = 61`/`KIND_TOGGLE_GROUP = 62`/`KIND_RADIO_GROUP = 63`/`KIND_TABS = 64`/`KIND_COLLAPSIBLE = 65`/`KIND_ACCORDION = 66`/`KIND_FORM = 67`（Content 六十八个变体）。
- **边界（明确不做）**：拖拽调整大小与最小/最大尺寸约束；AvailableWidth 的实际可用宽度测量与溢出提示；Segmented/ToggleGroup 选中态与切换交互；Steps 的完成/当前/错误状态与编号圆点；Breadcrumb 省略与点击导航；RadioGroup 子项互斥与键盘方向键；Tabs 激活标签指示条与切换；Collapsible 折叠/展开交互与动画；Accordion 单项展开互斥；Form 校验与提交。
- **示例与回归**：`packages/lxui/examples/paint_demo/main.lx` 追加 U 段（resizable 调整柄 `196,196,204,255` + 白底；available_width 左右边界 `228,228,231,255` + 白底；segmented 外框 `228,228,231,255` + 分隔线 `242,242,243,255` + 白底；steps 引导线 `242,242,243,255` + 白底；breadcrumb 箭头 `176,176,181,255` + 白底；toggle_group 外框 + 分隔线；radio_group 边界 `228,228,231,255`；tabs 底边 `228,228,231,255`；collapsible 底部分隔线 `228,228,231,255`；accordion 外框 + 横分隔线 `242,242,243,255`；form 外框 `228,228,231,255`）；`examples/widget_demo/` 输出 `resizable_kind=57`..`breadcrumb_kind=61` 且 `breadcrumb_gap=8`，`examples/input_widget_demo/` 输出 `toggle_group_kind=62`..`form_kind=67`；`crates/lx/tests/lxui.rs` 三例断言同步。
- **踩坑**：1px `fill_rect`/`stroke_line` 经抗锯齿/描边合成后实际像素常为 `242,242,243,255`（而非 `theme.border` 的 `228,228,231,255`）或 `176,176,181,255`（而非 `theme.muted_foreground` 的 `109,109,118,255`），断言按实际像素写；分隔线/箭头需跟踪前一个子节点 `prev_right` 并在相邻子节点间隙居中绘制；`paint_data_separators` 仍在子节点绘制之后调用，否则子节点背景会盖住分隔线。

### 7.41 图标几何表扩充第十一批：42 个常用图标（总数 60，2026-12-21）

在 §7.28 的 18 个起步图标基础上扩充 42 个常用线性图标，覆盖方向、编辑、文件、状态、导航、媒体与设置等场景，仍保持 24×24 视图框、2 单位线宽 `stroke_line` 描边与固定名字顺序。

- **新增图标**（`packages/lxui/icons.lx`，下标 18..59）：`arrow_up`/`arrow_down`/`edit`/`trash`/`copy`/`save`/`download`/`upload`/`refresh`/`share`/`link`/`external_link`/`filter`/`more_horizontal`/`more_vertical`/`success`/`help`/`lock`/`unlock`/`eye`/`eye_off`/`star`/`heart`/`bookmark`/`bell`/`grid`/`list`/`folder`/`file`/`image`/`calendar`/`clock`/`mail`/`message`/`phone`/`camera`/`play`/`pause`/`sun`/`moon`/`globe`/`shield`；原 0..17 名字与下标保持不变。
- **辅助构造**：新增 `poly4`/`poly5`/`poly6`/`poly10`（开折线）、`rect_path`（闭合矩形）、`closed_path`（把开路径标记为闭合），避免逐图标手写 `Vec::push`。
- **拆分与回归**：`icon_paths` 新增 42 个分支拆成 `icon_paths_extra1`..`icon_paths_extra4` 四个辅助函数依次回退，避免单个 `if/else if` 链过长触发 lx codegen 栈溢出；`examples/icons/` 更新 `icon_count() == 60`、`arrow_up=18`/`shield=59` 断言并追加 `play` 图标描边逐像素断言（`paint_new=0,0,0,255|255,255,255,255`）；`crates/lx/tests/lxui.rs::icons_demo_icon_grid_layouts_and_prints_expected_rects` 同步 6 行输出。
- **边界（明确不做）**：完整 cpui-icons 几何表（当前 100 个常用图标，见 §7.68）；填充/多色图标；SVG 路径语法；图标缓存/图集；旋转/镜像。
- **踩坑**：单个 `icon_paths` 函数塞入 60 个 `else if` 分支会让 lx codegen 在 debug 下栈溢出（编译 `icons` 示例时 `thread '<unknown>' has overflowed its stack`），拆成 4 个辅助函数并串联回退即可；拆分时每个辅助函数首分支要写成 `if` 而非 `} else if`，且最后一个辅助函数的 `else` 才返回 `None`；图标是纯描边不填充，逐像素断言要取线段上的点（如 `play` 左边线 `(7,12)`）而非三角形内部。

### 7.42 绘制通道细化第十二批：虚线/点线边框真实绘制（2026-12-21）

`paint_box` 此前忽略 `Style.border_style`，虚线/点线边框一律按实线绘制；本批按 `BorderStyle` 真实分派，沿圆角矩形边界中线按弧长布段。

- **分派**（`packages/lxui/paint.lx`）：`paint_box` 的 `st.border` 分支按 `st.border_style` 分派——`Solid` 走原 `stroke_box`，`Dashed`/`Dotted` 走新增 `stroke_box_dashed`；样式由 `style.lx` 的 `border_dashed()`/`border_dotted()`/`border_solid()` 配置。
- **边界中线**：`border_midline(rect, corners, half)` 把矩形内缩 `half=width/2`，圆角半径同步收缩并钳制到 `min(mid.width, mid.height)/2`，顺时针采点（直线段端点 + 四角圆弧按约 1px 弧长步进采样，`append_arc_points` 用 `sin_f`/`cos_f`，`push_pt` 去重相邻重复点）。
- **按弧长布段**：`cum_lengths` 累计闭合折线弧长，`point_at` 线性插值取弧长位置；虚线周期 6 倍线宽（4 倍线宽实段 + 2 倍线宽间隔），每段 `dash_strip` 沿 `[s0, s1]` 取折线顶点，按前后段平均法线向两侧偏移 `half` 生成带宽多边形 `fill_path` 填充（`strip_offset` 以 `dot` 下限 0.25 防尖角翻转）；点线周期 2 倍线宽，从 `s=width` 起每隔周期在 `point_at` 处 `fill_circle` 画半径 `half` 的圆点。
- **边界（明确不做）**：虚线/点线端点圆头/方头与自定义 dash 数组（固定 4/2 比例）；点线非圆点形状；边框渐变/虚线动画；非均匀圆角（单角不同半径）按钳制后的统一半径处理；虚线比例随线宽缩放（线宽已乘 scale）。
- **示例** `packages/lxui/examples/paint_demo/` 追加 V 段（60×30 虚线/点线边框顶边与右边逐像素断言、圆角虚线边框弧段像素断言，输出 `border_styles=...`）；回归 `crates/lx/tests/lxui.rs::paint_demo_renders_boxes_gradients_controls_clip_opacity_scale_scroll` 同步 61 行。
- **踩坑**：`Style` 的圆角链式方法名是 `rounded(r)` 不是 `radius`；`Color::black()` 是关联函数不是常量；循环变量与 `usize` 长度比较/下标必须显式 `let mut i: usize = 0`，否则推成 i32 报 LX0211/LX0229；圆弧虚线段因抗锯齿覆盖不是纯黑（约 24/255 深灰），断言取具体灰度值或 `< 64`。

### 7.43 通用布局容器细化第十三批：Row/Column/Flow/Grid/Stack/Card/Scroll/Overlay（2026-12-21）

阶段 5 布局组的八个通用容器此前都复用 `Content::Box`，仅靠 `Style` 组合；本批给它们独立 `Content` 变体、语义角色与 frame kind，并给 Card/Grid/Scroll 补真实绘制。

- **Content 变体**（`packages/lxui/widget.lx`）：新增 `Row`/`Column`/`Flow`/`Grid { cols }`/`Stack`/`Card`/`Scroll { both }`/`Overlay`，`row`/`column`/`flow`/`grid`/`grid_cols`/`stack`/`card`/`scroll`/`overlay` 构造函数改用新变体（Style 配置不变）；`intrinsic_size` 均返回 `(0, 0)`。
- **paint**（`packages/lxui/paint.lx`）：`Card` 画圆角 `theme.surface` 底 + 1px `theme.border` 外框（`paint_card`）；`Grid` 在内容区列间按 `cols` 均分画 `cols-1` 条 1px `theme.border` 竖线（`paint_grid_guides`，线落在列边界右缘，整数列宽时逐像素对齐）；`Scroll` 在子节点之后画滚动条（`paint_scroll_overlay` → `paint_scrollbars`）：右侧 4px 圆角轨道（`theme.border`）+ 40% 轨长（最小 12px）`theme.border_strong` 滑块，滑块位置按 `scroll_y` 的 `o/(o+extent)` 比例在轨内滑动；`both` 为真或 `both_axes` 为真时底部再画同规格横滚动条（按 `scroll_x`）；`Row`/`Column`/`Flow`/`Stack`/`Overlay` 无额外装饰。
- **无障碍与 frame**（`packages/lxui/accessibility.lx`、`frame/assertions.lx`）：八个变体统一 `ROLE_GROUP`；新增 `KIND_ROW=68`/`KIND_COLUMN=69`/`KIND_FLOW=70`/`KIND_GRID=71`/`KIND_STACK=72`/`KIND_CARD=73`/`KIND_SCROLL=74`/`KIND_OVERLAY=75`。
- **边界（明确不做）**：滚动条拖动/悬停交互与自动隐藏（只画静态滑块）；滚动条长度按内容真实比例计算（paint 拿不到内容总长，按 40% 轨长近似）；网格行分隔线（只画列间竖线）；卡片标题/页脚槽位；Overlay 遮罩（只做容器语义）。
- **示例** `packages/lxui/examples/paint_demo/` 追加 W 段（Card 边框/底、Grid 列竖线、Scroll 竖/横滚动条与 `scroll_to` 后滑块位移逐像素断言，输出 `layout_widgets=...`）；`examples/widget_demo/` 追加八个 `*_kind` 输出；回归 `crates/lx/tests/lxui.rs::paint_demo_renders_boxes_gradients_controls_clip_opacity_scale_scroll` 与 `widget_demo_layout_group_constructors_print_expected_styles` 同步。
- **踩坑**：Grid 容器在 `layout` 中默认撑满父宽，列宽常为分数（如 100/3），竖线会抗锯齿成两列灰像素，逐像素断言要让父宽能被列数整除（90/3=30）；`Scroll` 容器按子节点固有尺寸收缩（40×40 子节点得到 40×40 容器），滚动条在右侧 8px 带内；滚动条画在子节点之后才不会被子节点盖住，因此放在 `paint_node` 的 `paint_scroll_overlay` 而非 `paint_content`。

### 7.44 绘制通道细化第十四批：PNG 解码与 Image 按路径真实绘制（2026-12-21）

`Content::Image` 此前只有图标名（`has_icon`）走真实描边，文件路径一律画占位框；本批给 `lxui::png` 补完整解码，并让 `paint_image` 按 `src` 路径读 PNG 真实绘制。

- **PNG 解码**（`packages/lxui/png.lx`）：新增 `pub fn decode(data: &[u8]): Bitmap?`，校验 8 字节签名后遍历 chunk（IHDR/PLTE/IDAT/IEND），要求 `bit_depth == 8 && interlace == 0`，支持 color_type 0（灰度）/2（RGB）/3（调色板 + PLTE）/4（灰度+alpha）/6（RGBA）；zlib 流由 `inflate_zlib` 解压（校验 CMF/FLG、`(cmf*256+flg)%31`、FDICT 拒绝、stored/fixed/dynamic 三种 DEFLATE 块、Adler-32），Huffman 解码走 `BitReader`/`build_huff`/`huff_decode`/`fixed_tables`/`read_dynamic_tables`/`inflate_block`；解压后按行反滤波（filter 0–4，含 Paeth 预测 `paeth`）；逐像素转预乘 RGBA8 写入 `Bitmap::new(width, height)`；解压后原始字节上限 64 MiB，不校验 chunk CRC。
- **paint 接入**（`packages/lxui/paint.lx`）：新增 `corner_radius_at`（按像素位置取四角半径，支持 `Corners` 非均匀圆角）、`paint_decoded_image`（最近邻缩放采样 + `rounded_coverage` 圆角裁剪 + `blend_pixel` source-over 合成）、`load_image(src: str): Bitmap?`（`read_file` → `to_bytes` → `decode`）；`paint_image` 签名改为 `(bmp, rect, corners, src, theme, scale)`，先 `load_image`，成功即 `paint_decoded_image` 并返回，失败保留原占位框（muted 底 + border 外框 + 两条对角线）。
- **边界（明确不做）**：非 8-bit 位深、Adam7 交错 PNG、16-bit 通道、灰度/RGB 的 tRNS 透明块、chunk CRC 校验（以上已于 §7.46 支持）、JPEG/WebP/SVG 等其它格式；图像缓存与解码结果复用（每次绘制重新读文件解码）；双线性/双三次缩放（仅最近邻）；`Content::Image` 的 `fit`/object-fit 模式与保留宽高比（拉伸填满 rect；2026-12-21 已支持 Fill/Contain/Cover/None，见 §7.45）；异步/后台解码。
- **示例** `packages/lxui/examples/paint_demo/` 新增三张 fixture（`fixture_rgba.png` 4×5 RGBA 覆盖 filter 0–4 与半透明/全透明像素、`fixture_gray.png` 2×2 灰度、`fixture_palette.png` 2×2 调色板），追加 X 段（解码像素断言、`encode` 后 `decode` 往返、坏数据返回 None、`Widget::image`/`Widget::avatar` 按路径真实绘制逐像素断言、缺失文件回退占位框，输出 `png_decode=...`、`image_paint=...` 两行）；回归 `crates/lx/tests/lxui.rs::paint_demo_renders_boxes_gradients_controls_clip_opacity_scale_scroll` 同步（测试通过 `lx run demo -- <三个 fixture 绝对路径>` 传参）。
- **踩坑**：`args()` 不含程序名（第一个用户参数是 `argv[0]`）；`lx run` 传给程序的参数必须写在 `--` 之后，否则被当成源文件尝试读取（二进制 PNG 会报 UTF-8 错误）；`match` arm 里不能写裸 `return`（LX1009），用 `?` 传播或把判断提到 `match` 前；`&mut br` 传给 `&mut BitReader` 形参要写 `&mut *br`（LX0201）；定长数组转切片写 `&[...][..]`；`usize` 与整数字面量比较需显式 `64usize * 1024usize * 1024usize`（LX0211）；`read_file` 是二进制安全的（`str` 带长度），但 `s.to_bytes()` 才能还原完整字节。

### 7.45 绘制通道细化第十五批：Image 适配模式 Fill/Contain/Cover/None（2026-12-21）

`Content::Image` 此前只能把解码后的位图拉伸填满 rect；本批新增 `ImageFit` 适配模式，按 CSS object-fit 口径处理宽高比与裁剪。

- **widget**（`packages/lxui/widget.lx`）：新增 `pub copy enum ImageFit { Fill, Contain, Cover, None }`；`Content::Image` 增加 `fit: ImageFit` 字段；`Widget::image(style, width, height, src)` 默认 `Fill`（保持旧行为），新增 `Widget::image_fit(style, width, height, src, fit)` 显式指定；`icon`/`avatar` 仍默认 `Fill`。
- **paint**（`packages/lxui/paint.lx`）：`paint_decoded_image` 增加 `fit`/`scale` 参数，先按模式求目标矩形与源窗口：`Fill` 拉伸填满 rect；`Contain` 取 `min(rect.w/img.w, rect.h/img.h)` 等比缩放并居中，留白处透明；`Cover` 取 `max(...)` 等比铺满，源窗口居中裁剪；`None` 按图像原始像素乘 `scale` 居中显示（超出 rect 裁剪）；绘制循环取 rect 与目标矩形交集，圆角裁剪仍按 `rect` 的 `Corners`，像素采样仍为最近邻；`paint_image` 透传 `fit`。
- **边界（明确不做）**：`object-position` 自定义对齐已于 §7.59 以 `align_x`/`align_y` 支持；双线性/双三次缩放（双线性已于 §7.48、双三次已于 §7.51 支持）；图像解码缓存（已于 §7.63 以 LRU 路径缓存支持）；平铺已于 §7.53 以 `ImageFit::Tile` 支持；`style` 上的全局 fit 配置（只在 `Content::Image` 上）；`icon`/`avatar` 的默认 fit 变更（保持 Fill 兼容旧像素断言）。
- **示例** `packages/lxui/examples/paint_demo/` X 段追加适配模式断言（Contain 左右留白与居中像素、Cover 顶部/底部源行与 Fill 对比、None 用 2×2 灰度图居中逐像素，输出 `image_fit=...`）；回归 `crates/lx/tests/lxui.rs::paint_demo_renders_boxes_gradients_controls_clip_opacity_scale_scroll` 同步。
- **踩坑**：`ImageFit` 需声明为 `copy enum`，否则 `match` 解构借用的 `Content` 时把 `fit` 移出会报 LX0217「不能从借用里移出值」；Cover 居中裁剪的源偏移可能落在半像素（如 4×5 图裁到 4×4 时 `sy0=0.5`），最近邻采样 `floor(sy0 + v*sh)` 在像素中心恰好跨整数边界，断言要避开 `0.5+0.5` 这类精确边界（取 y=11 而非 y=12）。

### 7.46 绘制通道细化第十六批：PNG 解码补强 16-bit/tRNS/Adam7/CRC（2026-12-21）

在 §7.44 的 8-bit 非交错解码之上补齐真实 PNG 常见形态，并开始校验 chunk CRC。

- **CRC 校验**（`packages/lxui/png.lx`）：`decode` 遍历 chunk 时用 `crc_range` 对「类型 + 数据」算 CRC-32，与 chunk 尾部 4 字节比对，不符直接返回 `None`（此前只校验 zlib Adler-32）。
- **16-bit 通道**：`bit_depth` 接受 8 或 16（调色板仍限 8 位）；`bps = bit_depth / 8`，`bpp = channels * bps`，反滤波按字节步长工作；`sample_at` 按大端取样本，`to8` 用 `(v*255+32767)/65535` 四舍五入降到 8 位。
- **tRNS 透明**：收集 `tRNS` chunk；颜色类型 0 用 2 字节灰度色键、2 用 6 字节 RGB 色键（按原始位深样本值比较，命中 alpha=0）、3 用调色板逐项 alpha（缺省 255）。
- **Adam7 隔行**：`interlace == 1` 时按 7 个 pass 的 `(x0, y0, dx, dy)` 计算各 pass 尺寸与总解压字节数（`interlaced_expected`），每个 pass 独立反滤波（`unfilter_pass` 带起始偏移）后按 `x0+px*dx`/`y0+py*dy` 散回最终位图（`decode_adam7`）；非隔行走 `decode_plain`。
- **边界（明确不做）**：1/2/4-bit 低位深与调色板低位深（2026-12-21 已支持，见 §7.47）、16-bit 调色板（非法）、sBIT/gAMA/iCCP 等色彩管理 chunk、APNG、JPEG/WebP/SVG 等其它格式、图像解码缓存（已于 §7.63 以 LRU 路径缓存支持）与双线性缩放。
- **示例** `packages/lxui/examples/paint_demo/` 新增四张 fixture（`fixture_rgba16.png` 2×2 16-bit RGBA、`fixture_trns_palette.png` 2×2 调色板 + tRNS alpha、`fixture_trns_rgb.png` 2×2 RGB + tRNS 色键、`fixture_adam7.png` 8×8 Adam7 隔行），X 段追加解码断言（含翻转 IHDR CRC 字节后返回 `None`，输出 `png_decode2=...`）；回归 `crates/lx/tests/lxui.rs::paint_demo_renders_boxes_gradients_controls_clip_opacity_scale_scroll` 同步（测试追加四个 fixture 参数）。
- **踩坑**：`decode_adam7` 需要改 `raw` 做逐 pass 反滤波，形参必须是 `&mut Vec<u8>`（传 `&raw` 会报 LX0204 不能通过共享引用修改）；`put_pixel` 接收局部 `Bitmap` 值传 `&mut bmp`，不要写 `&mut * bmp`（LX0228 `*` 只能作用于引用）；调色板下标越界用 `read_pixel` 返回 `a=-1` 哨兵，调用方检查后返回 `None`；16-bit 样本 `0x8000` 按四舍五入公式落到 127 而非 128（`(32768*255+32767)/65535 = 127`），断言前先用公式算一遍。

### 7.47 绘制通道细化第十七批：PNG 低位深 1/2/4-bit 打包解码（2026-12-21）

在 §7.46 的 8/16 位解码之上补齐 1/2/4-bit 低位深（灰度与调色板），样本按行内位打包读取。

- **位深校验**（`packages/lxui/png.lx`）：新增 `valid_depth(color_type, bits)`——灰度（0）接受 1/2/4/8/16，调色板（3）接受 1/2/4/8，RGB/灰度+alpha/RGBA（2/4/6）只接受 8/16；调色板仍要求 PLTE 至少 3 字节。
- **行宽与滤波步长**：新增 `row_len(width, channels, bits) = ceil(width*channels*bits/8)` 与 `filter_bpp(channels, bits) = max(1, ceil(channels*bits/8))`；`unfilter_pass`、`interlaced_expected`、`decode_plain`、`decode_adam7` 全部改按位深算行字节数，滤波字节步长按 PNG 规范至少 1（低位深行内多像素共享字节，滤波仍按整字节步进）。
- **打包样本读取**：`read_sample(raw, rs, x, ch, channels, bits)`——16 位按大端取两字节，8 位取单字节，1/2/4 位按 `bitoff = (x*channels + ch)*bits` 定位字节与高位起算的移位（`shift = 8 - bits - bitoff%8`）再掩码；`read_pixel` 签名改为 `(raw, rs, x, color_type, bits, channels, palette, trns)`，逐通道调 `read_sample`。
- **缩放到 8 位**：`to8(v, bits)` 对 16 位仍四舍五入 `(v*255+32767)/65535`；对低位深取 `maxv = (1<<bits)-1`，`(v*255 + maxv/2)/maxv`（1-bit → 0/255，2-bit → 0/85/170/255，4-bit → v*17）。
- **tRNS 兼容**：灰度低位深色键仍按 `trns_key` 的 16 位大端值与原始位深样本比较（如 1-bit 键 0/1）；调色板低位深样本值即调色板下标，`trns` 按下标取 alpha。
- **Adam7 低位深**：各 pass 的 `pw` 决定打包行宽（如 8×8 1-bit 的 pass 7 行宽 1 字节），`decode_adam7` 按 `row_len(pw, channels, bits)+1` 推进偏移并逐像素散回。
- **边界（明确不做）**：16-bit 调色板（非法）、sBIT/gAMA/iCCP 等色彩管理 chunk、APNG、JPEG/WebP/SVG 等其它格式、图像解码缓存（已于 §7.63 以 LRU 路径缓存支持）与双线性缩放。
- **示例** `packages/lxui/examples/paint_demo/` 新增三张 fixture（`fixture_gray4.png` 4×2 4-bit 灰度 + tRNS 色键 0、`fixture_palette2.png` 4×2 2-bit 调色板 + tRNS alpha、`fixture_gray1_adam7.png` 8×8 1-bit 灰度 Adam7 隔行），X 段追加逐像素断言并输出 `png_decode3=...` 与 `png_decode3b=...` 两行；回归 `crates/lx/tests/lxui.rs::paint_demo_renders_boxes_gradients_controls_clip_opacity_scale_scroll` 同步（测试追加三个 fixture 参数）。
- **踩坑**：单个模板字符串插值过多（本批 22 处 `${...}`）会让 `lx build` 代码生成栈溢出（`thread '<unknown>' has overflowed its stack`），拆成两行 `println` 即可绕开（已回写看板待修）；低位深调色板断言要按行内打包顺序核对下标（如 2-bit 行 `0xE4` 是 `[3,2,1,0]`，`(1,1)` 为下标 2 而非 1）；1-bit 灰度 `to8` 的 `maxv=1` 时 `(v*255+0)/1` 直接得到 0/255。

### 7.48 绘制通道细化第十八批：Image 双线性缩放 Nearest/Bilinear（2026-12-21）

`paint_decoded_image` 此前只做最近邻采样，放大时块状明显；本批新增采样模式枚举，默认仍最近邻（保持旧像素断言），可选双线性。

- **widget**（`packages/lxui/widget.lx`）：新增 `pub copy enum ImageScale { Nearest, Bilinear }`；`Content::Image` 增加 `sampling: ImageScale` 字段；`image`/`image_fit`/`icon`/`avatar` 默认 `Nearest`（旧行为不变），新增 `Widget::image_scaled(style, width, height, src, fit, sampling)` 显式指定适配与采样模式。
- **paint**（`packages/lxui/paint.lx`）：`paint_decoded_image`/`paint_image` 增加 `sampling` 参数；`Nearest` 保持原 `floor(sx0 + u*sw)` 取整；`Bilinear` 走新增 `bilinear_sample(img, fx, fy)`——先把目标像素中心映射到源像素中心坐标系 `fx = sx0 + u*sw - 0.5`、`fy = sy0 + v*sh - 0.5`，取 `floor` 得四邻域 `(x0/y0, x1/y1)` 并各自钳制到图像范围，按 `tx/ty` 做双线性加权；插值在预乘 RGBA 上做（`get_raw` 读预乘字节、`lerp_f` 逐通道），再按 `p/a` 反预乘成直线 alpha `Color` 交给 `blend_pixel`，透明邻域不会把颜色拉黑。
- **边界（明确不做）**：双三次已于 §7.51 以 `ImageScale::Bicubic` 支持；Lanczos-3 已于 §7.58 以 `ImageScale::Lanczos` 支持；mipmap 已于 §7.66 以 `ImageScale::Mipmap` 支持；降采样预过滤（降采样面积平均已于 §7.61 以 `ImageScale::Area` 支持）；sRGB 线性空间插值（按编码值直接插值；线性光插值已于 §7.62 以 `ImageScale::BilinearLinear` 支持）；`object-position` 自定义对齐已于 §7.59 支持；平铺模式。
- **示例** `packages/lxui/examples/paint_demo/` X 段追加采样模式断言：2×2 灰度图与 2×2 调色板图各画入 21×21 矩形（中心像素 `u=v=0.5` 时 `fx=fy=0.5` 恰为 50/50 加权），断言双线性中心像素与最近邻对比（灰度 `112,112,112,255` vs `64,64,64,255`；调色板含半透明/透明像素时白底合成 `191,255,191,255` vs `127,255,127,255`），输出 `image_scale=...`；回归 `crates/lx/tests/lxui.rs::paint_demo_renders_boxes_gradients_controls_clip_opacity_scale_scroll` 同步。
- **踩坑**：`render_widget` 最终位图是合成到指定背景色上的结果（本示例白底），半透明/透明源像素断言要按 source-over 合成后的值算（alpha 64 的纯绿叠白底得 `191,255,191,255`），不能直接写源像素的直线 alpha；要得到精确 50/50 插值权重，目标矩形宽高取奇数（21）使中心像素中心落在 `u=0.5`，偶数宽时中心落在像素边界上只能取到 `0.45/0.55` 这类近似权重。

### 7.49 绘制通道细化第十九批：PNG 编码补强（自适应行滤波 + fixed Huffman 压缩）（2026-12-21）

`png::encode` 此前固定 filter 0 + stored DEFLATE（文件比原始扫描线还大）；本批补自适应行滤波与 fixed Huffman + LZ77 压缩，输出仍是标准 PNG。

- **自适应行滤波**（`packages/lxui/png.lx`）：`make_raw_scanlines` 对每行 RGBA8 扫描线分别计算 filter 0（None）/1（Sub）/2（Up）/3（Average）/4（Paeth）候选，按「滤波后字节视为有符号 i8 的绝对值之和」选最小者，写入 filter 字节与滤波行；上一行保留未滤波原始字节供 Up/Average/Paeth 预测。
- **fixed Huffman + LZ77**（`packages/lxui/png.lx`）：新增 `BitWriter`/`bw_write`/`bw_flush`/`rev_bits`/`bw_fixed_lit`/`len_code`/`dist_code`/`hash3`/`deflate_fixed`/`zlib_fixed`；单个 BFINAL=1、BTYPE=01 的 fixed Huffman 块，Huffman 码按 MSB 优先写（`rev_bits` 反转后进 LSB 优先位流），长度/距离额外位按 LSB 优先写；LZ77 用 4096 槽哈希表记录 3 字节序列最近位置（单候选、窗口 32768、最短匹配 3、最长 258），匹配后补写跳过的位置哈希；`encode` 改调 `zlib_fixed`。
- **边界（明确不做）**：dynamic Huffman 块与哈希链 LZ77 已于 §7.50 支持；最优解析（lazy matching 已于 §7.52 支持；代价搜索/最优 LZ77 解析已于 §7.67 支持）；PNG 其它色彩类型/位深编码（8 位灰度/RGB/RGBA 自动选择已于 §7.54 支持，调色板类型 3 已于 §7.55 支持，低位深 1/2/4 位打包已于 §7.56 支持，灰度+alpha 类型 4 已于 §7.57 支持）；多 IDAT 分块（已于 §7.64 支持，每块上限 8192 字节）与调色板量化（已于 §7.65 支持）；编码器参数配置。
- **示例** `packages/lxui/examples/paint_demo/` X 段追加 32×16 双色半透明棋盘位图编码断言（`decode` 往返像素正确且编码后长度 `< 400`，原扫描线 2064 字节，输出 `png_encode=...`）；回归 `crates/lx/tests/lxui.rs::paint_demo_renders_boxes_gradients_controls_clip_opacity_scale_scroll` 同步。
- **踩坑**：DEFLATE 的 Huffman 码在字节内按 MSB 优先排列，而位流按 LSB 优先装填，`bw_fixed_lit` 必须先 `rev_bits` 再 `bw_write`，否则解压会得到乱码；长度/距离额外位是普通整数，不能反转。用 Python `zlib.decompress` 与 CRC 校验交叉验证编码输出（32×16 棋盘 PNG 207 字节、IDAT 150 字节、filter 选到 1/2/3，200×100 纯色 PNG 834 字节 vs 原始 80100 字节）；`png_demo` 160×120 帧编码体积从 76993 字节降到 2365 字节，回归期望同步。

### 7.50 绘制通道细化第二十批：PNG 编码 dynamic Huffman + 哈希链 LZ77（2026-12-21）

在 §7.49 的 fixed Huffman 编码之上补 dynamic Huffman 块与更深 LZ77 搜索，并按体积在 fixed/dynamic 间自动选择。

- **LZ77**（`packages/lxui/png.lx`）：新增 `tokenize` 与 `Token`，哈希表改为每位置 `prev` 链（4096 槽头表 + 每位置前驱），每链最多 8 候选、窗口 32768、匹配 3–258；匹配后把跳过位置一并插入哈希链，literal 也插入。
- **dynamic Huffman**：新增 `build_lengths`（O(n²) 建树 + 最大深度超限时频次折半重建，lit/len 限 15 位、dist 限 7 位、code-length 限 7 位；单符号时补一个长度 1 的哑符号保证完整树）、`build_codes`（规范码字）、`bw_code`、`rle_lengths`（0 用 17/18、非零重复用 16）、`deflate_dynamic`（统计 lit/len 与 dist 频次 → 码长 → 码长序列 RLE → 19 符号码长树 → HLIT/HDIST/HCLEN 头与数据）；dist 树无匹配时设 `distlens[0]=1`，HLIT/HDIST 裁掉尾部零；`zlib_best` 同时生成 fixed 与 dynamic 块取较短者，`encode` 改调 `zlib_best`。
- **边界（明确不做）**：代价搜索/最优 LZ77 解析（lazy matching 已于 §7.52 支持；全局最优解析已于 §7.67 支持）；PNG 其它色彩类型/位深编码（8 位灰度/RGB/RGBA 自动选择已于 §7.54 支持，调色板类型 3 已于 §7.55 支持，低位深 1/2/4 位打包已于 §7.56 支持，灰度+alpha 类型 4 已于 §7.57 支持）；多 IDAT 分块（已于 §7.64 支持，每块上限 8192 字节）与调色板量化（已于 §7.65 支持）；编码器参数配置。
- **示例** `packages/lxui/examples/paint_demo/` X 段压缩断言收紧为 `comp_png.len() < 200`（32×16 棋盘 207 → 169 字节，IDAT 112 字节）；`png_demo` 160×120 帧 2365 → 1766 字节，回归 `crates/lx/tests/lxui.rs` 同步。
- **踩坑**：`build_lengths` 的树节点数组按 `2*n` 预分配，叶子按符号顺序记录 `leaf_node` 才能回溯深度；`active.remove` 要先删大下标再删小下标；`build_codes` 的 `bl_count`/`next_code` 循环变量用 `u32` 与 `maxbits` 对齐（否则 LX0211）；单符号树需补哑符号，否则 `build_huff` 虽接受不完整码但 canonical 码字会退化。用 Python `zlib.decompress` + CRC 交叉验证：32×16 棋盘 169 字节、200×100 纯色 344 字节（raw 80100）、64×64 渐变 211 字节（raw 16448）、48×32 伪随机 3483 字节（raw 6176）、1×1 回退 fixed 70 字节，均解压成功。

### 7.51 绘制通道细化第二十一批：Image 双三次缩放 Bicubic（2026-12-21）

在 §7.48 的 Nearest/Bilinear 之上补 Catmull-Rom 双三次采样。

- **widget**（`packages/lxui/widget.lx`）：`ImageScale` 新增 `Bicubic` 变体（Nearest 仍为默认）。
- **paint**（`packages/lxui/paint.lx`）：新增 `cubic_w(t)`（Catmull-Rom 核：`d<=1` 时 `1.5d³-2.5d²+1`，`1<d<2` 时 `-0.5d³+2.5d²-4d+2`，否则 0）与 `bicubic_sample(img, fx, fy)`——对 `floor(fx)/floor(fy)` 周围 4×4 邻域按 `cubic_w(tx-offset)*cubic_w(ty-offset)` 加权，坐标钳制到图像范围，在预乘 RGBA 上累加，`pa<=0.0001` 返回透明，否则按 `p/a` 反预乘并 clamp 到 0..1；`paint_decoded_image` 的 `match sampling` 增加 `Bicubic` 分支，与 Bilinear 同样用目标像素中心映射 `sx0+u*sw-0.5`、`sy0+v*sh-0.5`。
- **边界（明确不做）**：Lanczos-3 已于 §7.58 以 `ImageScale::Lanczos` 支持；mipmap 已于 §7.66 以 `ImageScale::Mipmap` 支持；降采样面积平均已于 §7.61 以 `ImageScale::Area` 支持；sRGB 线性空间插值（已于 §7.62 以 `ImageScale::BilinearLinear` 支持）；`object-position` 自定义对齐已于 §7.59 支持；平铺模式。
- **示例** `packages/lxui/examples/paint_demo/` X 段追加三组 Bicubic 断言（2×2 灰度中心 `112,112,112,255` 与双线性一致；4×5 RGBA 中心 `194,166,116,255` 对比双线性 `197,170,124,255`；2×2 调色板中心 `215,255,215,255` 对比双线性 `191,255,191,255`），输出 `image_bicubic=...`；回归 `crates/lx/tests/lxui.rs` 同步。
- **踩坑**：Catmull-Rom 有负权重，边缘坐标钳制后权重和可能偏离 1，累加前后都要 clamp（`a=clamp01(pa)`、`r/g/b=clamp01(pr/a)`）否则 `as u8` 溢出/回绕；2×2 图中心处四个核权重为 `[-0.0625,0.5625,0.5625,-0.0625]`，钳制后与双线性等价，区分 Bicubic 要用 ≥4 邻域的 fixture。

### 7.52 绘制通道细化第二十二批：PNG 编码 LZ77 lazy matching（2026-12-21）

在 §7.50 的哈希链 LZ77 之上补 lazy matching：当前位置找到匹配后先看下一位置是否有更长匹配，有则当前位置发字面量、把匹配让给下一位置。

- **png**（`packages/lxui/png.lx`）：把原 `tokenize` 内的候选搜索抽成 `find_match(raw, pos, head, prev, n): i64`（返回 `len * 65536 + dist`，无匹配 len=0）；`tokenize` 在 `best_len >= 3` 时先把当前位置插入哈希链，再对 `pos + 1` 调 `find_match`，若下一位置匹配更长（`len2 > best_len`）则输出当前位置字面量并 `pos += 1`（下一轮重新评估），否则输出当前匹配并把 `pos..pos+best_len` 全部插入哈希链；无匹配分支不变。
- **边界（明确不做）**：代价搜索/最优 LZ77 解析（lazy matching 仅一步前瞻，已于 §7.52 支持；全局最优解析已于 §7.67 支持）；PNG 其它色彩类型/位深编码（8 位灰度/RGB/RGBA 自动选择已于 §7.54 支持，调色板类型 3 已于 §7.55 支持，低位深 1/2/4 位打包已于 §7.56 支持，灰度+alpha 类型 4 已于 §7.57 支持）；多 IDAT 分块（已于 §7.64 支持，每块上限 8192 字节）与调色板量化（已于 §7.65 支持）；编码器参数配置。
- **体积**：`png_demo` 160×120 帧 1766 → 1704 字节；同脚本对比 main（贪心）与 lazy：64×64 渐变 182 → 168 字节、200×100 纯色 343 → 327 字节、32×16 棋盘 114 → 114、48×32 伪随机 5513 → 5513（无更长前瞻匹配时与原贪心一致）。用 Python `zlib.decompress` + CRC 交叉验证四张输出均解压成功。
- **踩坑**：lazy 前瞻前必须先把当前位置插入哈希链，否则 `pos+1` 的匹配看不到 `pos`（距离 1 的重叠匹配会丢）；决定发匹配后只需补插 `pos+1..pos+best_len-1`，`pos` 已在链上不能重复插入（否则 `prev` 成环）；`find_match` 用 `i64` 打包 `len*65536+dist` 返回，避免 lx 多返回值/元组的额外开销。

### 7.53 绘制通道细化第二十三批：Image 平铺 Tile 模式（2026-12-21）

在 §7.45 的 Fill/Contain/Cover/None 之上补 `ImageFit::Tile`：按图像原始像素尺寸（乘绘制倍率）从矩形左上角平铺重复，超出矩形裁剪。

- **widget**（`packages/lxui/widget.lx`）：`ImageFit` 新增 `Tile` 变体（默认仍为 `Fill`）。
- **paint**（`packages/lxui/paint.lx`）：`paint_decoded_image` 的 `match fit` 增加 `Tile` 分支（`dest = *rect`），并以 `tiled` 标志在采样循环里把 `u/v` 改为 `(px-dest.x)/(iw*scale)`、`(py-dest.y)/(ih*scale)` 的小数部分（`t - t.floor()`），再交给现有 Nearest/Bilinear/Bicubic 采样；圆角裁剪与 rect 交集逻辑不变。
- **边界（明确不做）**：平铺对齐偏移已于 §7.59 支持；平铺镜像重复已于 §7.60 以 `ImageFit::TileMirror` 支持；`object-position` 自定义对齐已于 §7.59 支持；双线性/双三次/Lanczos 缩放已在 §7.48/§7.51/§7.58 支持；mipmap（已于 §7.66 以 `ImageScale::Mipmap` 支持）/sRGB 线性插值（已于 §7.62 以 `ImageScale::BilinearLinear` 支持）/图像解码缓存（已于 §7.63 以 LRU 路径缓存支持）（降采样面积平均已于 §7.61 以 `ImageScale::Area` 支持）。
- **示例** `packages/lxui/examples/paint_demo/` X 段追加 4×5 RGBA 图在 20×20 矩形内平铺的逐像素断言（`(10,10)` 与 `(14,10)` 回到源 `(0,0)`、`(11,10)` 为源 `(1,0)`、`(10,15)` 回到源 `(0,0)`、`(10,16)` 为源 `(0,1)`、`(13,14)` 与 `(29,29)` 为源 `(3,4)`、矩形外 `(9,10)`/`(30,10)` 为白底），输出 `image_tile=...`；回归 `crates/lx/tests/lxui.rs` 同步。
- **踩坑**：Tile 分支必须让 `dest = *rect` 且 `sw/sh` 保持 `iw/ih`，否则现有 `u=(px-dest.x)/dest.width` 会把整张图拉伸进矩形；小数部分用 `t - t.floor()`（lx 无 `fract` 方法），`px = x + 0.5` 在整数倍偏移处 `tu` 恰为 `1 + 0.5/iw`，取小数后仍落在源 `(0,0)`，断言才能按整数偏移算。

### 7.54 绘制通道细化第二十四批：PNG 编码自动色彩类型 灰度/RGB/RGBA（2026-12-21）

在 §7.49–§7.52 的编码管线之上按像素内容自动选择 8 位 PNG 色彩类型，并保留 RGBA 回退比较。

- **png**（`packages/lxui/png.lx`）：新增 `choose_color_type(bitmap)` 扫描预乘像素——任一像素 `a != 255` 返回 6（RGBA）；全不透明且存在 `r != g || g != b` 返回 2（RGB）；否则返回 0（灰度）；`make_raw_scanlines(bitmap, ct)` 按 `ch = 1/3/4` 生成行数据与行滤波（`stride = w * ch`、左/左上邻域步长 `ch`），灰度只写 `r`、RGB 写 `r,g,b`、RGBA 写 `r,g,b,a`；`encode` 先按 `choose_color_type` 编码，若结果非 6 再与 RGBA 编码比较 IDAT 长度，RGBA 更短则回退 6（避免压缩后反而变大）。
- **边界（明确不做）**：16 位通道编码；调色板类型 3 已于 §7.55 支持；灰度+alpha（类型 4）编码已于 §7.57 支持；低位深 1/2/4 位编码已于 §7.56 支持；多 IDAT 分块（已于 §7.64 支持，每块上限 8192 字节）与调色板量化（已于 §7.65 支持）；编码器参数配置。
- **体积与验证**：2×2 纯灰 71 字节（ct=0，raw 6）、2×2 纯彩 76 字节（ct=2，raw 14）；64×64 灰度渐变 168 → 106 字节（raw 16448 → 4160）；200×100 纯色 327 → 324 字节（ct=2，raw 80100 → 60100）；32×16 棋盘因 RGBA 压缩更短回退 ct=6 仍 114 字节；`png_demo` 160×120 帧回退 ct=6 保持 1704 字节。Python `zlib.decompress` + CRC 交叉验证五张输出均解压成功，`decode` 往返像素一致。
- **示例** `packages/lxui/examples/paint_demo/` X 段追加 `png_color=...` 断言（2×2 灰 → 0、2×2 彩 → 2、含 alpha 棋盘 → 6，并解码校验像素）；回归 `crates/lx/tests/lxui.rs` 同步。
- **踩坑**：仅按「不透明/灰度」选类型会让某些图压缩后反而更大（`png_demo` 帧 RGB 1728 > RGBA 1704、32×16 棋盘同理），必须与 RGBA 编码比较 IDAT 长度再回退；行滤波的左/左上邻域步长要用通道数 `ch` 而不是写死 4，否则灰度/RGB 行滤波会错位。

### 7.55 绘制通道细化第二十五批：PNG 编码调色板类型 3（2026-12-21）

在 §7.49–§7.54 的编码管线之上补 8 位调色板（类型 3）编码与 PLTE/tRNS 写出，按体积与既有候选比较。

- **png**（`packages/lxui/png.lx`）：新增 `pixel_key(bitmap, i): u32`（直线 RGBA 键 `r<<24|g<<16|b<<8|a`，`a == 0` 归一到 0）、`collect_palette(bitmap): Vec<u32>?`（按首次出现顺序收集唯一颜色，超过 256 返回 `None`）、`palette_index(pal, k): u8`（线性查表）、`make_indexed_scanlines(bitmap, pal)`（每像素 1 字节索引，逐行自适应滤波 0–4，邻域步长 1）；`encode` 在 RGBA 回退比较之后计算调色板候选：`rawp`/`idatp`，`last_alpha` 为最后一个 `a != 255` 的调色板下标，`extra = 12 + pal.len()*3`，若 `last_alpha >= 0` 再 `+ 12 + (last_alpha + 1) as usize`，仅当 `idatp.len() + extra < idat.len()` 时切到 `ct = 3` 并填 `plte`（每色 3 字节 RGB）与 `trns`（`0..=last_alpha` 的 alpha 字节，全不透明为空）；IHDR 之后 `ct == 3` 先写 `PLTE`，`trns` 非空再写 `tRNS`，然后 `IDAT`。解码侧 `read_pixel` 已支持类型 3 的 `palette`/`trns`，往返一致。
- **边界（明确不做）**：16 位通道编码；灰度+alpha（类型 4）编码已于 §7.57 支持；低位深 1/2/4 位编码已于 §7.56 支持；多 IDAT 分块（已于 §7.64 支持，每块上限 8192 字节）与调色板量化（已于 §7.65 支持；颜色 >256 直接放弃调色板）；代价搜索/最优 LZ77 解析；编码器参数配置。
- **体积与验证**：`png_demo` 160×120 帧 1704 → 971 字节（IHDR ct=3、PLTE 46 色 138 字节、IDAT 764 字节、无 tRNS）；200×100 纯色 324 → 113 字节（ct=3，1 色）；16×16 两色含半透明棋盘 103 字节（ct=3、PLTE 2 色、tRNS `[128]`）；32×16 三色半透明棋盘仍回退 ct=6 145 字节（调色板额外开销 > IDAT 节省）；64×64 灰度渐变仍 ct=0 106 字节。Python `zlib.decompress` + CRC 交叉验证五张输出均解压成功，`decode` 往返像素一致。
- **示例** `packages/lxui/examples/paint_demo/` X 段追加 `png_palette=...` 断言（16×16 双色半透明棋盘 ct=3、偏移 55 为 `tRNS` 类型字节 `116`、解码像素 `10,20,30,128`/`200,40,60,255`），`comp_png` 断言 ct 改为 3；`png_demo` 帧断言 ct=3 与 chunk 序列 `IHDR/PLTE/IDAT/IEND`；回归 `crates/lx/tests/lxui.rs` 同步（`png_bytes=971`）。
- **踩坑**：`last_alpha + 1` 是 `i32`，与 `usize` 相加报 LX0211，必须 `(last_alpha + 1) as usize`；`PLTE`/`tRNS` 的额外开销要按 chunk 头尾各 12 字节计入比较，否则小图会选到反而更大的调色板；`tRNS` 只写到最后一个非不透明色（尾部全不透明省略），解码侧按缺失项默认 255；全透明像素的 `pixel_key` 归一到 0，避免不同 RGB 的透明像素撑爆调色板。

### 7.56 绘制通道细化第二十六批：PNG 编码低位深 1/2/4 位打包（2026-12-21）

在 §7.54/§7.55 的自适应色彩类型之上，对灰度（类型 0）与调色板（类型 3）按内容打包 1/2/4 位样本。

- **png**（`packages/lxui/png.lx`）：新增 `pack_row(vals, bits)`（MSB 优先打包、行尾补零到整字节）、`filter_packed(rows, stride)`（对已打包行做自适应滤波 0–4，邻域步长 1，替代原 `make_indexed_scanlines` 内联滤波）；`make_indexed_scanlines(bitmap, pal, bits)` 按 `bits` 打包索引，`gray_bits(bitmap)` 按所有灰度值能否被 255/85/17 整除选 1/2/4/8 位，`make_gray_scanlines(bitmap, bits)` 以 `r >> (8-bits)` 打包；`encode` 新增 `bits` 写入 IHDR：灰度候选在 `ct0 == 0` 且 `gray_bits < 8` 时与当前 IDAT 比较，调色板候选按调色板大小取 `pb = 1/2/4/8` 并同时生成 8 位调色板候选，取较短者再与当前 IDAT 加 `PLTE`/`tRNS` 开销比较。
- **边界（明确不做）**：16 位通道编码；灰度+alpha（类型 4）编码已于 §7.57 支持；多 IDAT 分块（已于 §7.64 支持，每块上限 8192 字节）与调色板量化（已于 §7.65 支持；颜色 >256 直接放弃调色板）；代价搜索/最优 LZ77 解析；编码器参数配置。
- **体积与验证**：5×2 灰度 1 位 69 字节（raw 4）；4×2 灰度 2 位 69 字节（raw 4）；4×2 灰度 4 位 71 字节（raw 6）；32×32 双色伪随机 1 位调色板 126 字节（ct=3、bd=1）；16×16 四色 2 位调色板 105 字节（ct=3、bd=2）；16×16 双色半透明棋盘 1 位调色板压缩后 19 字节大于 8 位调色板 15 字节，回退 8 位调色板 103 字节；16×16 十六色 4 位调色板候选不敌 RGB 150 字节；`png_demo` 帧与 200×100 纯色维持 971/113 字节。Python `zlib.decompress` + CRC 交叉验证全部输出解压成功，`decode` 往返像素一致。
- **示例** `packages/lxui/examples/paint_demo/` X 段追加 `png_bitdepth=...` 断言（灰度 1/2/4 位、调色板 1/2 位与解码像素）；回归 `crates/lx/tests/lxui.rs` 同步。
- **踩坑**：低位深打包后行滤波的 stride 是 `ceil(w*bits/8)` 而不是像素数，邻域步长固定 1（PNG 规范 bpp=1）；`unpremul_u8` 返回 `u8`，与 `0` 的 if 分支需 `as i32` 对齐（否则 LX0211）；`stride` 是 `usize`，循环变量比较要 `as i32`；打包后不一定比 8 位更小（16×16 双色棋盘 1 位 raw 48 压缩 19 字节，8 位 raw 272 压缩 15 字节），调色板必须在「最小深度」与 8 位之间取较短者。

### 7.57 绘制通道细化第二十七批：PNG 编码灰度+alpha 类型 4（2026-12-21）

在 §7.54/§7.56 的自适应色彩类型之上补灰度+alpha（类型 4，每像素 2 字节 `r,a`）编码候选。

- **png**（`packages/lxui/png.lx`）：新增 `is_gray(bitmap)`（按直线 `r==g==b` 判定，全透明像素视为灰度）；`make_raw_scanlines` 支持 `ct=4`（`ch=2`，写 `r,a`，全透明像素按 `ch` 补零）；`encode` 在 RGBA 回退比较后，若 `ct0 == 6` 且 `is_gray` 则生成类型 4 候选并与当前 IDAT 长度比较，更短则切 `ct=4`。
- **边界（明确不做）**：16 位通道编码；多 IDAT 分块（已于 §7.64 支持，每块上限 8192 字节）与调色板量化（已于 §7.65 支持；颜色 >256 直接放弃调色板）；代价搜索/最优 LZ77 解析；编码器参数配置。
- **体积与验证**：64×64 灰度+alpha 渐变 1591 字节（ct=4、raw 8256）；16×16 双色半透明灰棋盘 91 字节（ct=4、raw 528）；`png_demo` 帧与既有用例体积不变。Python `zlib.decompress` + CRC 交叉验证两张输出均解压成功，`decode` 往返像素一致。
- **示例** `packages/lxui/examples/paint_demo/` X 段追加 `png_grayalpha=...` 断言（16×16 双色半透明灰棋盘 ct=4、bd=8 与解码像素）；回归 `crates/lx/tests/lxui.rs` 同步。
- **踩坑**：`make_raw_scanlines` 的 `a == 0` 分支原先固定写 4 个零字节，类型 4 下会撑破 `stride`，必须按通道数 `ch` 补零；`is_gray` 必须先反预乘再比较 RGB，否则半透明灰在预乘存储里三通道相等但反预乘后可能不同（反之亦然）。

### 7.58 绘制通道细化第二十八批：Image Lanczos-3 采样（2026-12-21）

在 §7.48/§7.51 的 Nearest/Bilinear/Bicubic 之上补 Lanczos-3 采样。

- **widget**（`packages/lxui/widget.lx`）：`ImageScale` 新增 `Lanczos`。
- **paint**（`packages/lxui/paint.lx`）：新增 `sinc_f`（`sin_f` 复用，`x==0` 返回 1）、`lanczos_w`（`|d|<3` 时 `sinc(d)*sinc(d/3)`，否则 0）、`lanczos_sample`（6×6 邻域加权，权重和归一化后按预乘 RGBA 累加再反预乘，`ws <= 0` 返回透明）；`paint_decoded_image` 增加 Lanczos 分支。
- **边界（明确不做）**：mipmap 已于 §7.66 以 `ImageScale::Mipmap` 支持；降采样面积平均已于 §7.61 以 `ImageScale::Area` 支持；sRGB 线性空间插值（已于 §7.62 以 `ImageScale::BilinearLinear` 支持）；`object-position` 自定义对齐与平铺对齐偏移已于 §7.59 支持；平铺镜像重复已于 §7.60 支持；图像解码缓存（已于 §7.63 以 LRU 路径缓存支持）。
- **验证**：21×21 灰度/RGBA/调色板三组图在 41×41 画布中心像素 `112,112,112,255` / `190,162,108,255` / `234,255,234,255`（双三次对照 `112,112,112,255` / `194,166,116,255` / `215,255,215,255`）；`paint_demo` X 段追加 `image_lanczos=...` 断言，`crates/lx/tests/lxui.rs` 同步。
- **踩坑**：`sin_f` 是纯 lx 泰勒展开，参数先经 `wrap_angle` 归约到 `[-pi, pi]`，`sinc_f` 传 `PI_F * x` 时 `|x|<=3` 对应 `|px|<=3π`，归约循环能正确收敛；权重和必须归一化（边缘 clamp 会重复采样同一像素，不归一化会放大 1.5–2 倍）；`ws` 为负（极端振铃）时直接返回透明，避免反预乘除负权重。

### 7.59 绘制通道细化第二十九批：Image object-position 对齐与平铺偏移（2026-12-21）

在 §7.45/§7.53 的 `ImageFit` 之上补 CSS `object-position` 口径的二维对齐（`align_x`/`align_y`：0 左/上、0.5 居中、1 右/下）。

- **widget**（`packages/lxui/widget.lx`）：`Content::Image` 增加 `align_x`/`align_y` 字段；新增 `Widget::image_aligned(style, width, height, src, fit, sampling, align_x, align_y)`；`image`/`image_fit`/`image_scaled`/`icon`/`avatar` 默认 `0.5/0.5`，其中 `image_fit`/`image_scaled` 在 `ImageFit::Tile` 下默认 `0.0/0.0`（保持旧平铺左上角起点）。
- **paint**（`packages/lxui/paint.lx`）：`paint_decoded_image`/`paint_image` 增加 `ax`/`ay` 参数；Contain 与 None 的目标矩形改为 `rect.x + (rect.width - dw) * ax`、`rect.y + (rect.height - dh) * ay`；Cover 的源窗口偏移改为 `(iw - sw) * ax`、`(ih - sh) * ay`；Tile 的平铺坐标加 `ax`/`ay` 偏移（`tu = (px - dest.x)/(iw*scale) + ax` 后取小数）；Fill 不受影响。
- **边界（明确不做）**：mipmap 已于 §7.66 以 `ImageScale::Mipmap` 支持；降采样面积平均已于 §7.61 以 `ImageScale::Area` 支持；sRGB 线性空间插值（已于 §7.62 以 `ImageScale::BilinearLinear` 支持）；平铺镜像重复已于 §7.60 支持；图像解码缓存（已于 §7.63 以 LRU 路径缓存支持）。
- **示例** `packages/lxui/examples/paint_demo/` X 段追加对齐断言（Contain 左对齐 `(10,12)` 命中源 `(0,0)`、右侧留白 `(26,12)` 为白底；Cover 顶对齐 `(10,10)` 命中源 `(0,0)`、底对齐命中源 `(0,1)`；Tile 偏移 `(10,10)`/`(12,10)` 分别命中源 `(2,0)`/`(0,0)`），输出 `image_align=...`；回归 `crates/lx/tests/lxui.rs` 同步。
- **踩坑**：`Tile` 的 `u/v` 是归一化小数后再乘 `sw/sh`（`iw/ih`），因此 `ax=0.5` 在 `(10,10)` 得到 `u=0.625`、`sx=floor(0.625*4)=2`（源 `(2,0)`）而不是 `0`，断言要按 `floor((frac+ax)*iw)` 算；`ImageFit::Tile` 默认对齐必须是 `0.0` 而不是 `0.5`，否则旧 `image_tile` 断言整体偏移半张图；`Content::Image` 新增字段后 `widget.lx` 的 `destructure` 与 `paint.lx` 的分派都要同步解构（`accessibility`/`frame` 用 `..` 不受影响）。

### 7.60 绘制通道细化第三十批：Image 平铺镜像重复（2026-12-21）

在 §7.53/§7.59 的 `ImageFit::Tile` 之上补镜像平铺（相邻平铺块按奇偶列/行翻转，避免接缝）。

- **widget**（`packages/lxui/widget.lx`）：`ImageFit` 新增 `TileMirror`；`image_fit`/`image_scaled` 对 `TileMirror` 同样默认 `align_x/align_y = 0.0/0.0`（左上角起点）。
- **paint**（`packages/lxui/paint.lx`）：`paint_decoded_image` 的 `match fit` 增加 `TileMirror`（`dest = *rect`），`tiled` 与 `mirrored` 标志同时为真；平铺坐标取小数后，若 `tu.floor()` 为奇数则 `u = 1 - u`，`tv.floor()` 为奇数则 `v = 1 - v`。
- **边界（明确不做）**：mipmap 已于 §7.66 以 `ImageScale::Mipmap` 支持；降采样面积平均已于 §7.61 以 `ImageScale::Area` 支持；sRGB 线性空间插值（已于 §7.62 以 `ImageScale::BilinearLinear` 支持）；图像解码缓存（已于 §7.63 以 LRU 路径缓存支持）。
- **示例** `packages/lxui/examples/paint_demo/` X 段追加 4×5 RGBA 图在 20×20 矩形内镜像平铺断言（`(10,10)` 源 `(0,0)`、`(14,10)` 奇列翻转命中源 `(3,0)`、`(15,10)` 命中源 `(2,0)`、`(18,10)` 偶列回到源 `(0,0)`、`(10,15)` 奇行翻转命中源 `(0,4)`、`(10,16)` 命中源 `(0,3)`），输出 `image_tilemirror=...`；回归 `crates/lx/tests/lxui.rs` 同步。
- **踩坑**：镜像必须在归一化小数 `u/v` 上做 `1 - frac`（再乘 `sw/sh`），不能对源像素坐标取反（源坐标是 `floor(u*iw)`，翻转后应落在 `iw-1 - floor((1-u)*iw)` 的镜像位置）；`tu.floor() as i32` 在 `tu >= 0` 时安全，`(i32) % 2 != 0` 判断奇偶；`tiled`/`mirrored` 两个 `match fit` 都要加 `TileMirror` 分支，漏掉一个会退化成普通平铺或 `Fill`。

### 7.61 绘制通道细化第三十一批：Image 面积平均降采样（2026-12-21）

在 §7.48/§7.51/§7.58 的插值采样之上补降采样预过滤（box/area average）：缩小场景按目标像素对应的源矩形覆盖面积加权平均，避免最近邻/双线性缩小的锯齿与摩尔纹。

- **widget**（`packages/lxui/widget.lx`）：`ImageScale` 新增 `Area`。
- **paint**（`packages/lxui/paint.lx`）：新增 `area_sample(img, cx, cy, kx, ky)`——以 `(cx, cy)` 为中心、源像素覆盖宽高 `(max(kx,1), max(ky,1))` 的源矩形，按各源像素与矩形的重叠面积加权，预乘 RGBA 累加后反预乘并 clamp；`paint_decoded_image` 增加 `ImageScale::Area` 分支，非平铺 `kx = sw/dest.width`、`ky = sh/dest.height`，平铺 `kx = sw/(iw*scale)`、`ky = sh/(ih*scale)`。
- **边界（明确不做）**：mipmap 链已于 §7.66 以 `ImageScale::Mipmap` 支持；图像解码缓存（已于 §7.63 以 LRU 路径缓存支持）。
- **验证**：4×5 RGBA 图缩到 3×3，`paint_demo` X 段追加 `image_area=87,42,22,255|33,90,96,255|132,138,93,255|155,100,73,255|119,129,101,255|184,191,159,255` 断言（前两行 2×3 采样点），`crates/lx/tests/lxui.rs` 同步。
- **踩坑**：`kx/ky < 1`（放大）时覆盖宽高必须夹到 `1`，否则面积小于一个源像素会漏权重；平铺模式 `dest.width` 是整块矩形宽而非单块平铺宽，`kx` 必须用 `iw*scale` 归一化，否则平铺缩小会按整块矩形误算；重叠面积加权以像素中心坐标系 `[i, i+1]` 计算，与 `bilinear_sample` 的 `-0.5` 中心偏移口径一致（`cx = sx0 + u*sw` 已对应像素边界坐标）。

### 7.62 绘制通道细化第三十二批：Image sRGB 线性空间插值（2026-12-21）

在 §7.48 编码空间双线性之上补 sRGB 线性光插值（`ImageScale::BilinearLinear`）：先把预乘 sRGB 像素解码到线性光再加权，最后编码回 sRGB，暗部/高光过渡更自然。

- **widget**（`packages/lxui/widget.lx`）：`ImageScale` 新增 `BilinearLinear`。
- **paint**（`packages/lxui/paint.lx`）：新增 `ln_f`（归一化 [1,2) + atanh 级数）、`exp_f`（范围归约 + 12 次泰勒）、`pow_f`、`srgb_to_linear`/`linear_to_srgb`（sRGB 分段传递函数）、`premul_linear`（预乘 sRGB → 预乘线性光）、`bilinear_linear_sample`（四邻域线性光加权、反预乘后再编码）；`paint_decoded_image` 增加 `BilinearLinear` 分支。
- **边界（明确不做）**：mipmap 链已于 §7.66 以 `ImageScale::Mipmap` 支持；图像解码缓存（已于 §7.63 以 LRU 路径缓存支持）。
- **验证**：4×5 RGBA 图放大到 21×21，中心像素线性光插值 `209,175,124,255` 对照编码空间双线性 `197,170,124,255`；`paint_demo` X 段追加 `image_linear=...` 断言，`crates/lx/tests/lxui.rs` 同步。
- **踩坑**：线性光插值必须先把预乘 sRGB 反预乘成直通色再解码（`srgb_to_linear(r/a)*a`），不能直接 `srgb_to_linear(r)`——预乘后的编码值不是线性光，直接解码会偏暗；lx 无内建 `powf/ln/exp`，用纯 lx 级数实现；`pow_f` 对 `x<=0` 返回 0 避免 `ln(0)` 死循环；`exp_f` 的 `k` 用 `floor` 后循环乘/除 2，负指数也能正确缩放。

### 7.63 绘制通道细化第三十三批：Image 解码缓存（2026-12-21）

在 §7.44 的 `load_image`（每次 `read_file` + `decode`）之上加进程内解码缓存，同一路径跨帧/跨控件复用已解码位图。

- **paint**（`packages/lxui/paint.lx`）：新增 `ImageCacheEntry { path, bmp }`、全局 `image_cache: Vec<ImageCacheEntry>`（上限 16 条，满时 `remove(0)` FIFO 淘汰）与命中计数；`load_image` 先按路径查缓存，命中返回 `clone_bitmap` 副本，未命中解码后写入缓存；公开 `clear_image_cache()`、`image_cache_len()`、`image_cache_hits()`。
- **边界（明确不做）**：mipmap 链已于 §7.66 以 `ImageScale::Mipmap` 支持；按文件 mtime/大小自动失效（文件变更后需手动 `clear_image_cache()`）；线程安全（`let mut` 全局归属初始化线程）。
- **验证**：`paint_demo` 末尾清空缓存后同一路径渲染两次，`image_cache_len() == 1`、命中数增量 1、两次像素一致（`10,20,30,255`），输出 `image_cache=1|1|10,20,30,255`，清空后长度回到 0；`crates/lx/tests/lxui.rs` 同步。
- **踩坑**：lx 顶层 `let mut` 可存 `Vec<非 Copy>`，但不能按值移出（LX0374），缓存命中必须克隆（手写 `clone_bitmap` 逐字节拷贝）；全局变量与同名函数冲突（`use` 导入会解析到变量而非函数），全局计数改名 `image_cache_hit_total`；`Vec::remove` 返回 `Option`，作为语句要 `let _ = ...` 消费，否则报 `if` 分支类型不匹配；循环下标与 `len()` 比较必须 `usize`（LX0211）。

### 7.64 绘制通道细化第三十四批：PNG 编码多 IDAT 分块（2026-12-21）

在 §7.49–§7.52 的 DEFLATE 压缩之上，把编码后的 zlib 流按固定上限拆成多个 IDAT chunk（PNG 规范允许任意多个连续 IDAT，解码端拼接即可）。

- **png**（`packages/lxui/png.lx`）：新增 `IDAT_CHUNK_MAX = 8192`；`encode` 把 `idat` 按 8192 字节切片逐块 `push_chunk("IDAT", ...)`，空流仍写一个空 IDAT；解码端原本就累加所有 IDAT，无需改动。
- **边界（明确不做）**：代价搜索/最优 LZ77 解析已于 §7.67 支持；16 位编码已于 §7.69 支持；调色板量化已于 §7.65 支持。
- **验证**：64×64 伪随机 RGBA 图（LCG 生成）编码后 IDAT 数 ≥ 2、总长 > 8192，解码往返首尾像素一致（`5,57,28,255` / `40,180,192,255`），`paint_demo` 末尾追加 `png_idat=true|true|5,57,28,255|40,180,192,255` 断言，`crates/lx/tests/lxui.rs` 同步。
- **踩坑**：`idat.len() == 0` 要单独写一个空 IDAT（PNG 解码器要求至少一个 IDAT），否则 `while off < len` 一个 chunk 都不发；切片 `&idat[off..end]` 的 `off/end` 必须是 `usize`；IDAT 分块不影响 zlib 流本身，adler32 与 CRC 仍按各自块计算，解码端 `decode` 已按 chunk 逐个拼接 idat。

### 7.65 绘制通道细化第三十五批：PNG 编码调色板量化（2026-12-21）

在 §7.55 的调色板类型 3 之上补中位切分量化：颜色数超过上限时先归并为 `max_colors` 个代表色再写调色板 PNG。

- **png**（`packages/lxui/png.lx`）：新增 `use @color::Color`、`color_channel(k, ch)`（取 RGBA 键的 8 位通道）、`make_key(r, g, b, a)`、`pub fn encode_quantized(bitmap: &Bitmap, max_colors: i32): Vec<u8>`。唯一色 ≤ `max_colors` 直接 `encode`；否则按首次出现收集唯一色，中位切分（每轮取通道范围最大的盒，按该通道排序后对半切，直到盒数达到 `max_colors` 或无法再切），每盒取均值色作调色板，逐像素按 RGBA 四通道平方距离找最近色重写位图，最后强制走调色板编码（`encode_impl(&out, true)`，IHDR `ct=3`）。`encode` 拆为 `encode`（`force_palette=false`）与 `encode_impl(bitmap, force_palette)`，调色板候选在 `force_palette` 时无条件胜出。
- **边界（明确不做）**：代价搜索/最优 LZ77 解析已于 §7.67 支持；16 位编码已于 §7.69 支持；抖动（dithering）与感知色差（仅 RGBA 欧氏距离）；编码器参数配置。
- **验证**：32×32 渐变图（`(qx*8, qy*8, (qx+qy)*4, 255)`）`encode_quantized(&bmp, 16)` 输出 IHDR `ct=3`、解码后唯一色数 16、左上/右下像素 `28,28,28,255` / `220,220,220,255`；`paint_demo` 末尾追加 `png_quantize=3|16|28,28,28,255|220,220,220,255` 断言，`crates/lx/tests/lxui.rs` 同步。
- **踩坑**：`encode` 的调色板候选按 `idatp.len() + extra < idat.len()` 与 RGB/RGBA 比大小，量化后的渐变图 RGB 压缩反而更小会回退 `ct=2`，所以必须用 `force_palette` 强制 `ct=3`；`Color::from_u8(color_channel(...))` 嵌套调用报 LX0250，要先存局部变量；`match` 里不能写 `Some(mut bx)`（LX1010），要 `Some(bx0) => { let mut bx = bx0 ... }`；`Color.r` 是 `f32`，demo 统计唯一色要用 `to_rgba8()` 而不是 `c.r as u32`。

### 7.66 绘制通道细化第三十六批：Image mipmap 三线性采样（2026-12-21）

在 §7.48 的双线性之上补 mipmap 链与三线性插值：缩小图像时按缩放比选层，避免直接插值的锯齿与闪烁。

- **widget**（`packages/lxui/widget.lx`）：`ImageScale` 新增 `Mipmap`。
- **paint**（`packages/lxui/paint.lx`）：新增 `build_mip_chain`（第 0 级为原图克隆，逐级 `max(1, w/2) × max(1, h/2)`，每像素取 2×2 源像素预乘 RGBA 均值四舍五入）、`mix_premul`（预乘 RGBA 线性混合后反预乘）、`mipmap_sample`（`ratio = max(kx, ky)`，循环除 2 得整数层 `lvl` 与余数 `r`，`frac = ln_f(r)/ln2`；层号夹到链尾；在 `lvl` 与 `lvl+1` 层分别按归一化 `u/v` 做双线性采样并按 `frac` 混合）；`paint_decoded_image` 仅在 `Mipmap` 时建链，采样分支用 `kx/ky`（平铺按 `iw*scale` 归一化）。
- **边界（明确不做）**：代价搜索/最优 LZ77 解析已于 §7.67 支持；16 位编码已于 §7.69 支持；按文件 mtime/大小自动失效；线程安全。
- **验证**：4×5 RGBA 图缩到 2×2（ratio 2.5 → 第 1 层 + frac 0.322 与第 2 层混合）四像素 `84,86,41,255` / `104,106,103,255` / `99,77,59,255` / `111,118,105,255`，缩到 1×1 取链尾 `100,97,77,255`；`paint_demo` 末尾追加 `image_mipmap=...` 断言，`crates/lx/tests/lxui.rs` 同步。
- **踩坑**：`lvl` 与 `frac` 用 `while r >= 2.0f32 { r /= 2; lvl += 1 }` 求整数层，余数 `r ∈ [1,2)` 再 `ln_f(r)/ln2`（`ln_f` 只在该区间收敛），不能直接对 `ratio` 取整；层号超过链尾要夹到 `len-1` 且 `frac=0`，否则 `&chain[i0+1]` 越界；降采样均值必须在预乘 RGBA 上做，否则半透明边缘会偏亮。

### 7.67 绘制通道细化第三十七批：PNG 编码代价搜索/最优 LZ77 解析（2026-12-21）

在 §7.52 的 lazy matching 之上补两遍代价搜索（DP）最优解析：先按 lazy token 建 Huffman 码长模型，再用该模型作为位代价做全局最优 LZ77 解析。

- **png**（`packages/lxui/png.lx`）：`deflate_dynamic` 拆出 `HuffModel`、`model_for(toks)`（频次统计 + 码长构造，含 dist 非空兜底）与 `emit_dynamic(toks, litlens, distlens)`；新增 `sym_cost`（未出现符号按 8 位计）、`tokenize_optimal(raw, model)`（DP：`dp[pos]` 最小代价，字面量边 `pos→pos+1`，匹配边 `pos→pos+len`（`len=3..best_len`，最长匹配距离），回溯 `ppos/clen/cdist` 重建 token 序列）、`deflate_optimal(raw)`（lazy token → 模型 → DP 重解析 → 重建模型编码）；`zlib_best` 在 fixed / dynamic / optimal 三者中取最小。
- **边界（明确不做）**：16 位编码；编码器参数配置。
- **验证**：`png_demo` 160×120 帧 971 → 913 字节（IHDR ct=3，IDAT 压缩更小 58 字节），Python `zlib.decompress` + CRC 交叉验证解压出 19320 字节原始扫描线、`decode` 往返一致；`paint_demo` 其余输出不变；`crates/lx/tests/lxui.rs` 的 `png_bytes=913` 与 `png.len()==913` 同步。
- **踩坑**：`emit_dynamic` 形参 `litlens/distlens` 已是 `&Vec<u32>`，函数体内再写 `&litlens` 会变成 `&&Vec<u32>`（LX0211），要直接传 `litlens`；DP 的决策要按「目标位置」存 `ppos/clen/cdist`（多个起点可能更新同一个 `pos+len`），不能按起点存；`Token` 不是 Copy，回溯重建时用 `let t = &rev[i]` 逐字段拷贝，不能直接 `rev[i]` 移出；`sym_cost` 对码长 0 的符号给 8 位兜底，否则未出现字面量会被算成 0 代价导致 DP 偏向拆成字面量。

### 7.68 图标几何表扩充第三十八批：新增 40 个常用图标（总数 100，2026-12-21）

在 §7.41 的 60 个图标基础上再扩充 40 个常用线性图标（下标 60..99），覆盖登录登出、用户管理、标签收藏、购物与打印、编辑排版、对齐、缩放与窗口控制、终端代码等场景。

- **新增图标**（`packages/lxui/icons.lx`）：`log_in`/`log_out`/`user_plus`/`user_check`/`users`/`key`/`tag`/`flag`/`pin`/`gift`/`cart`/`credit_card`/`printer`/`paperclip`/`send`/`inbox`/`archive`/`undo`/`redo`/`cut`/`paste`/`sort_asc`/`sort_desc`/`sliders`/`palette`/`brush`/`type`/`bold`/`italic`/`underline`/`align_left`/`align_center`/`align_right`/`zoom_in`/`zoom_out`/`rotate_cw`/`maximize`/`minimize`/`terminal`/`code`；原 0..59 名字与下标保持不变。
- **拆分与回归**：`icon_paths_extra4` 末尾回退到新增的 `icon_paths_extra5`（60..79）与 `icon_paths_extra6`（80..99），避免单函数分支过长；`examples/icons/` 更新 `icon_count() == 100`、`log_in=60`/`code=99` 断言，追加 `code` 图标描边逐像素断言（`paint_x=19,19,19,255|255,255,255,255`）；`crates/lx/tests/lxui.rs::icons_demo_icon_grid_layouts_and_prints_expected_rects` 同步 7 行输出。
- **边界（明确不做）**：完整 cpui-icons 几何表（当前 100 个常用图标）；填充/多色图标；SVG 路径语法；图标缓存/图集；旋转/镜像。
- **踩坑**：新图标同样要拆到独立辅助函数（`extra5`/`extra6`）并串联回退，否则分支过多会触发 lx codegen 栈溢出；描边抗锯齿下斜线经过像素中心也可能得到 `19,19,19,255` 而非纯黑 `0,0,0,255`，逐像素断言要按实际合成值写；`paint_icon` 的线宽是 2 个视图框单位（24×24 时 2px），细线图标在 24×24 下覆盖较窄，断言点要取在线段上。

### 7.69 绘制通道细化第三十九批：PNG 编码 16 位输出（2026-12-21）

在 §7.54–§7.57 的 8 位自动色彩类型编码之上补 16 位位深输出：`encode_16bit` 把 8 位通道值复制为高/低字节（`v*257`），写出 IHDR 位深 16 的 PNG，供需要 16 位样本的消费端使用。

- **png**（`packages/lxui/png.lx`）：新增 `pub fn encode_16bit(bitmap: &Bitmap): Vec<u8>`；`make_raw_scanlines(bitmap, ct, sixteen)` 增加 `sixteen` 参数，每通道写两个相同字节、`bpc = 2`、滤波左邻步长 `ch * bpc`；`encode_impl(bitmap, force_palette, sixteen)` 在 16 位模式下初始 `bits = 16`、跳过灰度低位深与调色板候选，仍自动在灰度(0)/RGB(2)/灰度+alpha(4)/RGBA(6) 间按 IDAT 长度取较小者；`encode`/`encode_quantized` 传 `sixteen = false`。
- **边界（明确不做）**：16 位调色板（非法）；16 位源数据（`Bitmap` 仅 8 位通道，16 位样本为 8 位值的 `v*257` 复制）；sBIT/gAMA/iCCP 等色彩管理 chunk；编码器参数配置。
- **验证**：2×1 RGB 图（`10,20,30,255` / `200,100,50,255`）编码 IHDR 位深 16、ct=2，解码往返一致；16×16 灰度+alpha 棋盘图编码位深 16、ct=4，解码 `100,100,100,128`；Python `zlib.decompress` 与 CRC 交叉验证扫描线为 Sub 滤波后的 `10,10,20,20,30,30,190,190,80,80,20,20`；`examples/paint_demo/` 追加 `png_16bit=16|2|10,20,30,255|200,100,50,255|4|100,100,100,128`，`crates/lx/tests/lxui.rs` 同步。
- **踩坑**：`if sixteen { None } else { collect_palette(bitmap) }` 会报 LX0252（`if` 分支不能产生 `Option` 值），改成先声明 `let mut pal_opt: Vec<u32>? = None` 再 `if !sixteen { pal_opt = collect_palette(bitmap) }`；1×1 灰度+alpha 图因 ct=4 与 ct=6 的 IDAT 等长（严格 `<` 比较）会保留 ct=6，断言 ct=4 要用 16×16 棋盘图让类型 4 明显更小；16 位滤波的 `left`/`upleft` 偏移必须用 `ch * bpc`（每像素字节数），仍用 `ch` 会把高字节当左邻算错预测值。

### 7.70 绘制通道细化第四十批：lxui 绘制接入平台字形光栅接口（2026-12-21）

在 §7.25 内置 8×8 点阵字体与 §7.30 `lxpf::font::font_rasterize` 之上，为 lxui 提供纯 lx 的平台字形注册入口：调用方（如 lxpf 接入层）先把平台光栅化得到的 8-bit alpha 位图注册到 paint 的字形缓存，paint 绘制文本时优先取注册字形，未注册的码点回退内置点阵/占位块。lxui 仍不直接依赖平台 FFI，保持纯 lx 分层。

- **paint**（`packages/lxui/paint.lx`）：新增 `GlyphEntry { cp, width, height, alpha }` 与全局 `glyph_cache`（上限 256，超出淘汰最旧条目）；`pub fn register_glyph(cp: i32, width: i32, height: i32, alpha: &[u8]): bool`（`width/height <= 0` 或缓冲长度不足返回 `false`，同码点覆盖旧条目）、`pub fn clear_glyph_cache()`、`pub fn glyph_cache_len(): i32`；新增 `find_glyph` 与 `paint_glyph_bitmap`（4×4 超采样把 8-bit 覆盖位图缩放到目标字素格，`blend_pixel` 按 alpha 混合）；`paint_text` 每字素先查 `find_glyph(cp)`，命中走平台字形，否则走内置 `has_glyph`/`paint_glyph` 或占位块。
- **按需字形提供器（后续扩展）**：`paint.lx` 把 `GLYPH_CACHE_MAX` 从 256 提到 4096，并新增 `set_glyph_provider(f: fn(i32))`/`clear_glyph_provider()`；`paint_codepoint` 遇到既无缓存平台字形又无内置点阵的码点时调用一次提供器，由宿主（如 linc `textfont.lx`）按需光栅化并 `register_glyph`，再重新查找缓存，仍失败才回退 `paint_missing_glyph` 占位块。默认无提供器，不影响既有渲染与测试。
- **彩色字形（emoji）**：`GlyphEntry` 增加 `color` 标记，新增 `register_color_em_glyph(cp, width, height, em_px, baseline_px, rgba)` 注册行主序 RGBA 预乘位图；`paint_codepoint` 命中彩色字形时走 `paint_color_glyph_bitmap`（4×4 超采样 + 逐通道双线性采样），按预乘 RGB/alpha 混合而不受文本颜色染色。配套 `lxpf::font::font_rasterize_rgba` 提供设备 RGB 预乘位图，解决 CoreText 彩色 emoji 在 `kCGImageAlphaOnly` 上下文里退化为实心白块的问题；默认仍全部为单色 alpha 字形，不影响既有渲染与测试。
- **平台字形采样优化与慢帧明细（§7.70 续）**：平台字形按 64px em 光栅化、目标字号多为 13~14px（Retina 2× 下约 26px），`paint_glyph_bitmap` 与 `paint_color_glyph_bitmap` 从 4×4 降到 2×2 超采样（保留双线性滤波），采样量减少 4 倍；中文/emoji 密集文档单帧从约 300ms 降到约 110ms，`interaction_check` 与 `PROGRESS.md` 快照目视确认画质无明显变化。内置 8×8 点阵 `paint_glyph` 仍保留 4×4。`paint.lx` 另加慢绘制明细日志：单帧 ≥ 100ms 输出 `慢绘制明细`（provider 次数/耗时、离屏 layer 次数/耗时/面积、圆角裁剪耗时），≥ 20ms 的图层输出分配/内容/合成三段耗时，≥ 20ms 的节点输出下标/类别/尺寸/耗时（最多 16 条），便于定位后续慢帧。
- **图标/字形降采样缓存（§7.70 续三）**：`paint_icon` 按（名字、字号桶）缓存目标尺寸 alpha 蒙版（桶内直接描边保几何对齐），命中后 1:1 着色 blit，消除每帧重复矢量栅格化；`paint_glyph_bitmap` 对明显降采样（目标 < 源 90%）的平台字形走 `glyph_scaled_cache` 按目标字号桶一次性预缩放，每帧 1:1 中心采样拷贝。中文/emoji 密集文档单帧 300ms → 约 50ms；`stage8_icons` 与 `interaction_check` 像素回归全过（1:1 直拷贝保整像素线对齐）。图标 1:1 时直接拷贝不做超采样，避免抹线。
- **图标/字形降采样缓存（§7.70 续三）**：`paint_icon` 按（名字、字号桶）缓存目标尺寸 alpha 蒙版（桶内直接描边保几何对齐），命中后 1:1 着色 blit，消除每帧重复矢量栅格化；`paint_glyph_bitmap` 对明显降采样（目标 < 源 90%）的平台字形走 `glyph_scaled_cache` 按目标字号桶一次性预缩放，每帧 1:1 中心采样拷贝。中文/emoji 密集文档单帧 300ms → 约 50ms；`stage8_icons` 与 `interaction_check` 像素回归全过（1:1 直拷贝保整像素线对齐）。
- **clip 图层快路径（§7.70 续二）**：`paint_node` 在「仅 clip、不透明、无圆角」时先算 `subtree_bounds`，若子树完全落在节点矩形内（容差 0.5px）则直接绘制子节点，跳过离屏图层的分配/内容/合成；子树溢出（滚动内容越界）或需要圆角裁剪时仍走图层。滚动容器（侧栏/编辑区 `overflow_hidden`）在内容未溢出时不再每帧分配全视口大图层，`慢图层` 日志随之消失；像素结果与图层路径逐字节一致（`interaction_check` 全绿）。
- **边界（明确不做）**：字形度量/前进宽度替换（布局仍用 `grapheme_advance` 等宽前进，注册位图仅缩放填充字素格）；子像素定位；连字/shaping；lxui 内直接调平台 FFI（由调用方注册）；字形磁盘缓存。
- **验证**：`examples/paint_demo/` 注册 'C'（码点 67）的 2×2 全 255 位图后渲染 `Widget::text("C", 14.0f32)`，`(8,10)` 像素为 `0,0,0,255`，`clear_glyph_cache()` 后恢复内置点阵同像素为 `255,255,255,255`；短缓冲/零宽注册返回 `false`；输出 `glyph_raster=true|1|false|false|0,0,0,255|255,255,255,255|0`，`crates/lx/tests/lxui.rs` 同步。
- **踩坑**：`register_glyph` 覆盖同码点条目时在遍历中 `remove(i)` 后不能自增下标（否则跳过下一项），用 `else { i = i + 1 }` 写法；`paint_text` 中 `&glyph_cache[gi as usize].alpha` 与 `&mut * bmp` 属于不同全局/参数，借用不冲突；注册字形只替换取字形入口，不改 `grapheme_advance`，所以测试字素格宽度仍为 `size * 0.6`。

### 7.71 图标几何表第四十一批：移植完整 cpui-icons 几何表（313 个 + 13 个兼容名 = 326，2026-12-22）

从上游 `https://github.com/DEEIX-AI/cpui`（`crates/cpui-icons/src/lib.rs`）移植全部 313 个图标几何到 `packages/lxui/icons.lx`，替换原有 100 个手写常用图标；为不破坏既有调用方，把 lxui 早期独有的 13 个名字（`more_horizontal`/`more_vertical`/`grid`/`message`/`cart`/`cut`/`paste`/`sort_asc`/`sort_desc`/`sliders`/`rotate_cw`/`maximize`/`minimize`）的原几何追加在表尾，总数 326。

- **几何表示**：`IconPath { points, closed }` 不变；cpui 的 `Line`/`Circle`/`Arc` 在生成期离散为折线点——`line` 2 点、`path` 原样开折线、`polygon` 闭合折线、`circle` 32 段闭合、`dot`（半径 0.25）16 段闭合、`arc`（角度制顺时针、0 指向右）每 5° 一段且至少 2 段；`rounded`/`page`/`tray` 按 cpui 辅助函数展开为直线与圆弧；`Sun` 的 8 条射线按 `±√0.5` 展开。绘制仍走 `stroke_line` 圆头描边，线宽 2 视图框单位。
- **表结构与命名**：313 个图标按 cpui 声明顺序（字母序）转为 snake_case（如 `AlarmClock` → `alarm_clock`、`ZoomOut` → `zoom_out`），13 个兼容名追加在后；`icon_names()` 固定顺序返回 326 个名字，`icon_paths` 委托 `icon_paths_cpui1`..`icon_paths_cpui6`（每段 55 个分支）依次回退；新增 `mk_path(pts: &[f32], closed: bool)` 辅助，调用处需写 `&[...][..]` 把定长数组转切片（lx 不做 `&[T; N]` 到 `&[T]` 的隐式转换）。
- **验证**：`examples/icons/` 更新 `icon_count() == 326`、`check=36`/`arrow_right=12`/`arrow_up=13`/`shield=243`/`log_in=175`/`code=54`，`play` 描边改取左边线 `(6,12)`、`code` 描边改取斜线 `(11,12)` 逐像素断言；`crates/lx/tests/lxui.rs::icons_demo_icon_grid_layouts_and_prints_expected_rects` 同步 6 行输出。
- **边界（明确不做）**：填充/多色图标；SVG 路径语法；图标缓存/图集；旋转/镜像；cpui 的 `Category`/`keywords` 元数据（lxui 只保留名字与几何）；圆弧在极小尺寸下的自适应分段。
- **踩坑**：`mk_path(&[...])` 直接传数组字面量报 LX0211（期望 `&[f32]`、实际 `&[f32; N]`），要写 `mk_path(&[...][..], closed)`；cpui 几何与旧手写表不同，`play` 的 `(7,12)` 落在三角形内部不再命中描边（改取 `(6,12)`），`code` 的 `(12,12)` 抗锯齿为 `29,29,29,255`（改取 `(11,12)` 得纯黑）；`I::Sun` 臂含循环与常量，生成器需单独展开 8 条射线。

### 7.72 阶段 8 测试移植第一批：cpui layout_model.rs 可移植断言 + 缺口盘点（2026-12-22）

对照上游 `/tmp/cpui-ref/crates/cpui/tests/integration/` 的 73 个集成测试做第一批移植：把能直接映射到 lxui 现有 API 的 `layout_model.rs` 断言写成 `packages/lxui/examples/stage8_demo/`（`lx.toml` + `main.lx`），由 `crates/lx/tests/lxui.rs::stage8_demo_ports_cpui_layout_model_assertions` 逐行断言；跑不通的主题拆成待认领条目回写 `.agents/TASKS.md`。

- **已移植断言（8 条）**：`stack_corner`（stack 内 badge `self_start().justify_self_end()` 贴右上角，`badge.y == avatar.y`、`badge.right == avatar.right`、`badge.w < avatar.w`）；`aspect`（列宽 320 下 `aspect_ratio(16/9)` → 320×180）；`baseline`（不同字号文本 `items_baseline` 共享基线，需显式 `measure` + `baseline`：title 0,0,60,24 / note 68,7,36,14）；`self_end`（列内右对齐 `right=320`）；`priority`（`layout_priority(1.0)` 文本保留宽度：name=192、path=0、sum=200）；`grid_span`（`grid_cols(3)` 宽 300 gap 10 下 `col_span(2)` 宽 196、`col_span(3)` 宽 300 且换行）；`offset`（`offset(6,-6)` 把角标推离角：right=46、y=-6）；`occlude`（stack 后画纯色盒盖住圆角盒与文本，像素全蓝）。
- **验证**：`./target/debug/lx run packages/lxui/examples/stage8_demo/main.lx` 输出 8 行；`crates/lx/tests/lxui.rs` 同步断言。
- **边界（明确不做 / 回写待认领）**：本批不新增 lxui 运行时能力，只移植现有 API 能覆盖的断言；跑不通的 cpui 测试主题（文本自动测量与基线、box_shadow 绘制口径、构建期 `available_width`/网格权重/表格高度上限、状态样式与动画、无障碍运行时/模态、键盘消费与快捷键、zoom、password reveal、表格排序、文本选择/剪贴板、图标 widget 字体耦合、主题动画、IME/JPEG/WebP/字体继承/pointer DnD/transform/rounded clip 等）已逐条回写 `.agents/TASKS.md` 待认领池。
- **踩坑**：lxui `Content::Text` 的 `intrinsic_size` 恒为 `(0,0)`，布局期不自动测量文本，测试里必须 `.measure(text_width(...), text_height(...))` 并显式 `.baseline(...)`（否则 `baseline_of` 回退 `rect.height`）——**已由 §7.73 修复**；`Style` 是移动语义，复用需 `.dup()`；不能先取 `badge.style` 再整体用 `badge`（LX0201），要直接用 `Widget::new(style, Content::Badge { ... }, Vec::new())` 构造；`paint_shadow` 与 cpui 口径不一致（4 层 25% alpha 叠加只到 `0x50`、spread 同时放大圆角半径、blur 当 grow 叠加导致 `spread(-20)` 不塌缩），阴影测试未移植——**已由 §7.73 修复并补回 6 条阴影断言**。

### 7.73 文本自动测量与基线 + box_shadow 绘制口径对齐 cpui（2026-12-22）

修复 §7.72 阶段 8 测试移植暴露的两个基础缺口，使 `stage8_demo` 不再手工 `measure`/`baseline`，并补回 cpui `layout_model.rs::an_outer_shadow_follows_its_own_geometry` 的 6 条阴影断言。

- **文本自动测量与基线**：`font.lx` 新增 `pub fn baseline_offset(size, scale) = line_height(size, scale) * 0.8`（点阵字形占行高上部 1.0×size，首基线取行高 0.8 倍）；`widget.lx` 的 `Content::intrinsic_size()` 文本臂由 `(0,0)` 改为 `(font::text_width(text, size, 1.0), font::text_height(text, size, 1.0))`（ASCII 前进 0.6×size、非 ASCII 1.0×size、行高 1.2×size）；`layout.lx` 新增 `default_baseline(w)`：显式 `w.baseline >= 0` 优先，否则 `Content::Text { size, .. }` 取 `baseline_offset(size, 1.0)`，其余回退 -1（`baseline_of` 仍按叶节点 `rect.height` 兜底）。`stage8_demo` 的 title/note/name/path 去掉手工 `measure`/`baseline`，baseline 输出保持 `title=0,0,60,24 note=68,7,36,14`。
- **`box_shadow` 绘制口径**：`paint.lx::paint_shadow` 由「4 层 `fade(color, 1/4)` 叠加 + blur 当 grow 叠加 + spread 放大圆角」重写为逐像素解析覆盖率：透明色直接返回；`core = rect.translate(off_x*scale, shadow.offset*scale).inset(-spread*scale, -spread*scale)`，空则返回；`blur <= 0` 时 `scov = rounded_coverage(px, py, &core, base_r)`，否则取 4 层 `t=(k+1)/4`、`grow=blur*t`、`r=core.inset(-grow,-grow)`、半径 `base_r+grow` 的覆盖率均值；再乘 `1 - rounded_coverage(px, py, rect, base_r)` 扣除盒体自身覆盖率避免内部染色，最后 `blend_pixel(shadow.color, cov)`；边界裁剪到 `core.inset(-blur,-blur)`。`style.lx::shadow(blur, offset, color)` 同时把 `shadow_offset_x`/`shadow_spread` 复位为 0，保证 legacy 阴影完整替换 `box_shadow`。
- **验证**：`stage8_demo` 输出 14 行（8 条布局断言 + 6 条阴影断言：`shadow_pos inside=true corner=0 opposite=true`、`shadow_neg left=0 up=0 shrink=true`、`shadow_legacy down=0 right=true`、`shadow_collapsed=true`、`shadow_clear alpha=true`、`shadow_clear spread=true`）；`paint_demo` 阴影行由 `80,80,80,255|...|80,80,80,255` 变为实黑 `0,0,0,255|255,255,255,255|0,0,0,255`；`crates/lx/tests/lxui.rs` 两处期望同步。
- **边界（明确不做）**：damaged 帧 tracking（透明/无墨不重绘，cpui 的 `damaged == 0.0` 断言）仍留待认领；文本自动测量只按内置点阵度量，不接平台字体度量/换行重排；`baseline_offset` 固定 0.8 行高，不按字体 ascent/descent 细分。
- **踩坑**：`match &w.content` 解构 `Content::Text { size, .. }` 时 `size` 已是 `f32`，写 `*size` 报 LX0228；legacy `Style::shadow` 原先只改 `shadow` 字段、不清 `shadow_offset_x`/`shadow_spread`，接在 `box_shadow` 后会把旧偏移/扩散带进 legacy 阴影（`shadow_legacy right=false`），需在 `shadow()` 里复位。

### 7.74 阶段 8 测试移植第二批：theme token 派生 + icons 绘制边界（2026-12-22）

对照 cpui 集成测试 `theme.rs` 与 `icons.rs`，补齐 `Theme` 的派生方法与 `with_font_size`/`compact`/`text_scale` 口径，并把现有 API 能覆盖的静态断言落为示例与回归。

- **`theme.lx` 对齐 cpui `Theme` 派生**：`with_accent` 由只改 `accent` 改为同时派生 `accent_hover`/`accent_active`（亮色 `mix(black, 0.14/0.28)`，暗色 `mix(white, 0.16)` / `mix(black, 0.16)`）、`accent_foreground`（白/黑按 WCAG 对比度取高者，内置 `ln_f`/`exp_f`/`pow_f`/`contrast_color`）、`ring`/`selection`（沿用原 alpha）；`with_font_size` 按比例缩放其余字号并四舍五入到整像素，控件/行高以 14px 为基准随更大字号按偶数增高（更小字号保持不变）；新增 `with_radius`（`radius_sm=round(r*2/3)`、`radius_lg=round(r*5/3)`）、`compact`（间距 ×0.75、控件/行高 ×0.875 取偶、字号不变）、`with_text_scale`/`scaled`/`unscaled`/`base_font_size`/`base_height`/`text_size`（缩放范围 0.5..3、NaN→1.0，替换而非叠加，还原精确）。
- **验证**：新增 `packages/lxui/examples/stage8_theme/`（`lx.toml` + `main.lx`）移植 `derived_tokens_follow_the_accent`、`a_set_font_size_is_the_same_on_every_platform`、`with_radius`、`compact`、`pressed_danger_differs_from_hovered_as_accent_does`、`text_scales_replace_each_other_exactly`、`the_text_size_scales_each_theme_once` 的静态部分与 `switch_thumb_color_follows_theme_only_while_off` 的 off/on 像素断言，输出 14 行；新增 `packages/lxui/examples/stage8_icons/` 移植 `every_icon_draws_within_its_square_at_every_size`（326 个图标 × 12/14/16/24 × ×1/×2 全部有墨且不越框）与图标取主题前景色，输出 2 行；`crates/lx/tests/lxui.rs` 新增 `stage8_theme_ports_cpui_theme_token_assertions` 与 `stage8_icons_ports_cpui_icon_geometry_assertions` 逐行断言。
- **边界（明确不做）**：`appearance` 切换渐入动画、控件高度取自主题（当前按钮/输入框等构造函数仍硬编码 32）、scoped theme、`painter_reports_the_interaction_state`、系统 `text_scale` 接入仍留待认领；图标尺寸随字号（`font_size + 2`）、`text_color`/hover/按钮内点击穿透/icon-only 按钮名称，以及 `a_straight_line_of_an_icon_falls_on_whole_pixels` 已由 §7.75 覆盖。
- **踩坑**：lx 的 `&&` 不能跨行续写，长条件需拆成逐条 `if !cond { return false }`；`Vec::len()` 是 `usize`，与 `i32` 循环变量比较要显式声明 `usize`；`Theme`/`Color` 无 `==`，测试里用 `to_rgba8()` 与逐字段比较。

### 7.75 阶段 8 测试移植第三批：图标 widget 与字体耦合 + 直线整像素对齐（2026-12-22）

对照 cpui `tests/integration/icons.rs` 剩余 4 条断言与 cpui-icons `place.rs`，补齐图标默认尺寸/颜色/hover/按钮内点击穿透/icon-only 按钮名称与 tooltip，并移植直线整像素 placement。

- **`theme.lx` / `widget.lx`**：`Theme::icon_size() = font_size + 2.0`；`Widget` 新增字段 `text_color: Color?`、`ignores_pointer: bool`、`icon: str`、`icon_only: bool`、`tooltip: str`，链式方法 `text_color(color)`、`ignores_pointer(on)`、`with_icon(src)`、`icon_only()`（`w(h).p(0)` 方形零内边距，`h` 取当前固定高度否则 32）、`with_tooltip(text)`；新增 `Widget::icon_themed(src, &Theme)` 取 `icon_size()` 与主题前景色；`Widget::icon` 仍返回 `Content::Image` 但置 `ignores_pointer = true`（兼容旧示例的 `src` 读取）。
- **命中与 hover（`layout.lx` / `dispatch.lx`）**：`LayoutNode` 新增 `ignores_pointer`；`LayoutTree` 新增 `hit_test_pointer`/`hit_at_pointer` 跳过忽略指针的节点，`hit_id`（按下/抬起/点击目标）改用指针命中；`hit_test` 仍包含图标节点，因此 hover 链含图标（`Response::hov` 为真），但点击穿透到父按钮；独立图标不接收点击。
- **绘制（`paint.lx`）**：`Content::Image` 命中内置图标名时颜色取 `w.text_color`（否则 `theme.foreground`）；`paint_button` 增加 `icon`/`icon_only` 参数——`icon_only` 时居中画 16px 图标，普通按钮有图标时左内边距至少 14、图标与文本 gap 6、文本 `Align::Start`，无图标保持居中；按钮文本仍是无障碍名称。
- **无障碍（`accessibility.lx`）**：`Widget::tooltip` 非空时写入 `A11yNode.description`；icon-only 按钮保留 `Content::Button` 的 `label`，无障碍名称列表仍为 `["新建", "文字", "刷新"]`。
- **整像素 placement（`icons.lx`）**：移植 cpui-icons `Placement`/`fit`/`Stems::place`/`Pixels`——`IconPlacement { side, ox, oy }`、`IconStem { at, length }`、`IconStems { across, down, min_x/max_x/min_y/max_y }`；`floor_px`/`ceil_px`/`round_px`；`collect_stems` 收集竖直线（`x0 == x1`）与水平线（`y0 == y1`）及闭合段，包围盒取全部点极值；`stem_blur` 按边到整像素的模糊量 `(edge-floor)*(ceil-edge)` 加权长度，`place_stems` 试每条边 `round_px(edge)-edge` 并夹在 `room` 内，差 `<1e-3` 取 `|by|` 更小；`icon_placement` 在 `[1.0, 0.99, 1.01, 0.98, 1.02]` 中仅取 `|size-1|*side <= 1`，按 `inset`/`half` 夹住图形，`blur` 改善超过 10% 才换尺寸；`paint_icon` 用原矩形最小边 `m`、线宽 `2*m/24`、`placed = Rect(rect.x+ox, rect.y+oy, place.side, place.side)`、步长 `place.side/24` 描边，签名不变（直接调用方兼容）。
- **验证**：`examples/stage8_icons/main.lx` 扩为 6 行——`icons_count=326 bad_ink=0 bad_outside=0`、`icons_color red=true`、`icon_size ok=true red=true`、`icon_hover=true`、`button_icon square=true names=true tooltip=true clicks=1`、`line_whole x1=true x125=true`；`crates/lx/tests/lxui.rs::stage8_icons_ports_cpui_icon_geometry_assertions` 同步 6 行期望；另用临时脚本扫 326 图标 × side 12..40 步长 2 验证 `bad_outside=0`。
- **边界（明确不做）**：placement 只对轴对齐直线段计 stem，离散曲线只参与包围盒夹取；tooltip 只进无障碍描述、不画浮层；icon-only 按钮高度仍取样式固定高度（32），未接 `Theme::control_height`；未加 cpui 的「icon-only 需 tooltip」debug 断言；按钮图标尺寸固定 16，不随字号缩放。
- **踩坑**：`let mut has_icon` 与函数 `has_icon` 同名会遮蔽函数（改名 `has_glyph`）；`paint_button` 的 `icon` 形参写 `&str` 会与调用处 `w.icon`（`str`）冲突，统一用 `str`；lx 没有 `vec!` 宏，示例里用 `Vec::new()` + `push` 辅助函数；`match &Color?` 的 `Some(c)` 中 `c` 已是 `Color`，写 `*c` 报 LX0228；cpui 直线测试显式 `text_color(0x000000)`，用主题前景色 `0x18181b` 时满覆盖像素是 24 而非 0，断言会误判。

### 7.76 阶段 8 测试移植第四批：password reveal 与 Textarea 角色（2026-12-22）

对照 cpui `tests/integration/password.rs`（`the_button_shows_the_password_and_hides_it_again`、`a_text_area_has_three_rows`）与 `ui/text_input.rs`，补齐密码显示/隐藏按钮、掩码绘制与无障碍 `PasswordInput`/`MultilineTextInput` 角色。

- **`widget.lx`**：`Widget` 新增字段 `password: bool`、`revealable: bool`、`revealed: bool`、`on_reveal: (fn())?`，链式方法 `password()`、`revealable()`、`on_reveal(f)`；新增 `shows_reveal()`（仅 `password && revealable` 且内容为 `TextInput` 时为真）、顶层 `mask_text(text)`（按字素簇每个输出一个 `•`，对齐 cpui `editor.rs::masked`）、`reveal_button_rect(rect, scale)`（输入框右侧 28 逻辑像素）、`Widget::textarea_default(placeholder)`（高 96 = 3 行，对齐 cpui `textarea` 默认 3 行；原 `textarea(placeholder, h)` 签名不变）。
- **跨帧切换状态（`event.lx` / `dispatch.lx`）**：`InputState` 新增 `toggles: Vec<u64>`（开启态节点 id，默认关闭不登记）与 `is_toggled`/`set_toggled`；`walk_dispatch` 每帧把 `w.revealed` 同步为 `state.is_toggled(id)`；当 `shows_reveal()` 且本帧点击落在 `reveal_button_rect(rect, 1.0)` 内时翻转状态、写回 `w.revealed`、清掉输入框自身的 `r.clk`（不触发 `on_click`）并触发 `on_reveal`。`revealed` 不持久化在值树里，宿主每帧重建仍由 `InputState` 保持。
- **绘制（`paint.lx`）**：`paint_text_input` 增加 `w: &Widget` 参数；`shows_reveal()` 时右侧留出 28px 按钮区并画 16px `eye`/`eye_off` 图标（取 `theme.muted_foreground`）；`password && !revealed` 时用 `mask_text(text)` 作为绘制文本，空文本仍显示 placeholder。
- **无障碍（`accessibility.lx`）**：新增角色常量 `ROLE_PASSWORD_INPUT = 30`、`ROLE_MULTILINE_TEXT_INPUT = 31`；`infer_role` 改为接 `&Widget`：`TextInput` 按 `w.password` 分流 `PasswordInput`/`TextBox`，`Textarea` 固定 `MultilineTextInput`；`A11yNode` 新增 `value: str`（文本类控件取 `text`，密码隐藏时取 `mask_text(text)`）；`shows_reveal()` 的输入节点额外导出一个 `ROLE_BUTTON` 子节点，标签 `"Show password"`/`"Hide password"`，`states.checked = w.revealed`（对应 cpui `toggled`），`focusable = true`。
- **验证**：新增 `examples/stage8_password/`（`lx.toml` + `main.lx`），输出 5 行：`password_hidden role=30 masked=true show_button=true`、`password_show plain=true hide_button=true`、`password_hide masked=true show_button=true`、`password_secret unchanged=true`、`textarea_rows line=32 area=96 ok=true role=31 multiline=true`；`crates/lx/tests/lxui.rs::stage8_password_ports_cpui_password_assertions` 逐行断言。
- **边界（明确不做）**：不做文本编辑/IME/光标与选区（密码掩码只影响绘制与无障碍值）；reveal 按钮只支持指针点击，未加键盘快捷键与独立焦点遍历；无密码强度/自动填充；掩码固定 `•` 每字素一个，不按字符宽度；eye 图标固定 16px，未随字号缩放；未新增 DSL 属性绑定；`textarea_default` 仅提供 3 行默认高度，不改 `Content::Textarea` 的固有高度 64。
- **踩坑**：lx 的 `impl` 内方法不能写 `pub`（报 `LX1002`），只有顶层自由函数可 `pub`；`A11yNode` 新增字段后所有构造点（`leaf`）需同步初始化；`dispatch` 里切 reveal 要同时清 `r.clk`，否则输入框的 `on_click` 会被同一次点击误触发。

### 7.77 阶段 8 测试移植第五批：布局构建期 API（网格权重 / available_width / 表格高度上限）（2026-12-22）

对照 cpui `tests/integration/layout_model.rs`（`grid_col_and_row_weights_size_widgets`、`the_available_width_is_that_of_the_container_in_the_frame_shown`、`a_table_is_as_tall_as_its_rows_up_to_a_limit`）与 `layout.rs`/`ui/container.rs` 的权重与帧内重建实现，补齐构建期布局 API。

- **网格权重（`style.lx` / `layout.lx`）**：`Style` 新增 `col_weights: Vec<f32>`、`row_weights: Vec<f32>` 字段与链式方法 `col_weights(&[f32])`/`row_weights(&[f32])`（仅 `columns > 0 || column_min > 0` 的网格容器生效）；权重清洗 `sanitize_weight`：非有限或 `<= 0` 回退 `1.0`，缺省列/行按 `1.0`（对齐 cpui `sanitize_weight`/`grid_weight`/`weight_sum`）。`break_lines` 网格分支按 `avail = max(0, inner - gap*(columns-1))`、`unit = avail / weight_sum(0..columns)` 分配列宽，跨列子节点宽 `unit * weight_sum(col..col+span) + gap*(span-1)`。确定高度的网格按 `row_unit`/`row_height` 分配行高：`avail = max(0, inner - gap_y*(lines-1))`、`per_unit = avail / weight_sum(0..lines)`、行高 `max(natural, per_unit * weight)`；`height == Fit` 且 `inner <= natural + 0.5`（内容高度）时忽略行权重。`stretch_lines(i, inner)` 在行权重生效且交叉轴为 `Start` 时按 `Stretch` 拉伸 `Fit` 子节点；`place_lines` 用同一行高定位，`col_span` 行与行权重一致。
- **表格高度上限（`layout.lx`）**：`LayoutNode` 新增 `table: bool`（`Content::Table` 为真）；`fit` 在 Y 轴且未显式设高时把表格目标高度夹到 `TABLE_MAX_HEIGHT = 240.0`；`grow` 交叉轴拉伸跳过表格，避免父容器把表格拉过上限。lxui 表格子节点是行本身（无隐式表头/边框加高），3 行 × 28 = 84，100 行夹到 240。
- **构建期 `available_width`（`layout.lx`）**：新增 `WidthEntry`、`BuildCtx`（`width`/`height`/`frame`/`passes`/`relayout` 与私有 `widths`/`stack`/`measured`）、`MAX_BUILD_PASSES = 8`、`build_frame(ctx, state, build)`。用法：`ctx.container(key, style, state, (c, s, out) => { ... c.available_width() ... })` 压入/弹出当前容器 key，`available_width()` 读取该 key 上一轮量到的内容宽度（未记录时回退窗口宽度），并登记本帧查询；`build_frame` 每轮 build → `layout_widget` → 按先序 `find_key_index` 定位每个已查询 key 的节点，取 `rect.width - padding.left - padding.right` 更新 `widths`（`seen = frame`），若与旧值差 > 0.5 则置 `relayout` 同帧重建，直到稳定或 8 轮；帧末清理本帧未查询条目（对齐 cpui `widths.retain(seen == frame)`）。首帧 200 宽容器 `p(10)` 内 `available_width()` 即 180（2 轮 build），下一帧只 build 1 次，宽度改 360 后下一帧收敛到 340 并按 `>= 300` 切为横向布局。
- **验证**：新增 `examples/stage8_layout/`（`lx.toml` + `main.lx`），输出 5 行：`grid_fixed w=100,200,100 h=100,30 y=110 span=310,200`、`grid_fit w=100,200,100 h=20,25`、`avail first=180 passes=2 builds=2,3 col=true,true`、`avail resize=340 row=true,true`、`table rows3=84 rows100=240`；`crates/lx/tests/lxui.rs::stage8_layout_ports_cpui_build_time_layout_assertions` 逐行断言；`stage8_demo` 文件头注释同步缺口状态。
- **边界（明确不做）**：`available_width` 需要调用方给容器稳定 key（lxui 值树无隐式 Ui 栈），不自动推断；`build_frame` 只重建值树与布局，不接事件派发/绘制/无障碍；网格权重只支持显式 `columns` 网格，`column_min` 自动列数仍按等宽；表格不新增隐式表头与边框高度；行权重不做跨行 `row_span`。
- **踩坑**：lx 的 `impl` 内方法不能写 `pub`（报 `LX1002`）；闭包通过函数指针返回 `Vec<T>` 会得到垃圾值（实测长度异常），`BuildCtx::container` 的回调改为追加参数 `&mut Vec<Widget>` 由调用方 push；闭包不能捕获 `&mut` 引用（`LX0303`），状态通过显式 `&mut T` 形参传递；`&mut fn mut(...)` 不是可调用类型（`LX0245`），`build_frame` 用泛型状态参数 + `fn mut(&mut BuildCtx, &mut T): Widget`；`grow` 里 `&mut` 借用存续期间不能在条件里读同一字段（`LX0216`），需先读入局部变量。

### 7.78 阶段 8 测试移植第六批：damaged 帧 tracking（无墨帧记 0 并跳过重绘）（2026-12-22）

对照 cpui `context/damage.rs`（`Paint`/`declare_damage`/`keep_paints`）、`style.rs`（`visible_shadow`/`outer_shadow`/`caster`/`shadow_ink`）与 `layout_model.rs::an_outer_shadow_follows_its_own_geometry` 末尾的 `damaged == 0.0` 断言，补齐 lxui 帧间 damaged 跟踪。

- **新模块 `damage.lx`**：`FrameState`（上一帧 `painted: Vec<PaintRecord>`、`theme_key`/`width`/`height`/`scale`/`has_frame`）、`frame_state()`、`render_frame(state, bmp, root, tree, width, height, theme, scale): FrameOutput`（`FrameOutput { damaged, redrawn }` 定义在 `response.lx`）。每帧按先序与布局树并行遍历值树，计算每节点 `ink` 与 `hash`：`ink = node_ink`（对齐 cpui `reach(i, 2.0)`：rect 外扩焦点环宽度 + 2px，文本按 `content_w/content_h` 撑开，并入可见阴影 ink，再与窗口矩形相交）；`hash` 含节点宽高、样式（背景/渐变/圆角/边框/边框样式/clip/可见阴影/焦点环/透明度/padding/文本对齐）、`text_color`/`icon`/`icon_only`/`password`/`revealed`、完整 `Content` 字段、`ink` 位置、`drawn_x/drawn_y/shift_x/shift_y/scroll_x/scroll_y`。与上一帧逐节点比较：哈希不同则累加本帧 ink 面积，ink 位置变化时再累加上一帧 ink 面积（未移动只计一次）；节点增删按存在侧计面积；首帧、主题哈希（全部主题色与尺寸）、窗口逻辑宽高或倍率变化时返回 `width * height` 全量重绘。`damaged == 0` 时跳过 `paint_widget` 并返回 `redrawn = false`，否则绘制并交换 `painted = paints`。
- **阴影可见性口径**：`visible_shadow` 要求 `blur >= 0`、`blur/offset_x/offset_y/spread` 全有限、`color.a > 0` 且 `blur > 0 || offset_x != 0 || offset_y != 0 || spread > 0`；`shadow_caster` 要求 `rect.inset(-spread,-spread).translate(offset_x, offset_y)` 宽高均 > 0 且四条 `x-blur/y-blur/right+blur/bottom+blur` 有限；`shadow_ink` 在 caster 外扩 `blur + 2/scale`。不可见阴影（全透明或负 spread 塌缩）既不改变 `ink` 也不进入哈希，因此样式切换无墨阴影时 `damaged == 0`。
- **验证**：`examples/stage8_demo/main.lx` 追加第 10 节，输出 `damaged first=true settled=0 repaint=false alpha=0 spread=0 visible=true`（首帧重绘；静止帧 `damaged = 0` 且 `redrawn = false`；透明色阴影与 `spread(-2)` 塌缩阴影 `damaged = 0`；换成可见阴影后 `damaged > 0`），`crates/lx/tests/lxui.rs::stage8_demo_ports_cpui_layout_model_assertions` 期望输出同步。
- **边界（明确不做）**：不接滚动区域局部像素搬移（`moved_area`）与渲染层 damage 矩形列表（`FrameOutput` 只给总面积与是否重绘）；未实现 `is_invalidated`/焦点检查器全量重绘；样式过渡中的中间帧按每帧样式哈希自然产生 damage；哈希中 f32 量化到 1/1024 精度（lx 无 `to_bits`）；`node_ink` 不做 cpui `boxed` 的带边框像素吸附。
- **踩坑**：lx 无 `f32::to_bits`，哈希用 `(clamp(v)*1024.0) as i64` 量化并单独处理 NaN；`match` 分支无逗号分隔；`&T?` 解构出的 copy 值可直接传 `&`。

### 7.79 阶段 8 测试移植第七批：状态样式与过渡动画（hover / active / focus_within）（2026-12-22）

对照 cpui `tests/integration/states.rs`、`ui/container.rs`（`hover`/`active`/`focus_within` 与 `Look::blend` 写回）、`style.rs`（`Look::diff`/`blend` 与颜色/线/阴影/渐变混合）、`context.rs`（`Transition`/`animate_seconds`）与 `theme.rs`（`MotionEffect`/`motion_enabled`），补齐状态样式与按帧推进的过渡动画。

- **状态样式（`style.lx` / `widget.lx`）**：新增 `pub struct Look`（记录 `background`/`gradient`/`border`/`border_style`/`radius`/`shadow`/`ring`/`opacity` 与阴影偏移/扩散的差异，字段私有），`Look::diff(base, changed)` 逐字段比较取变化值（`is_empty()` 判断无变化），`Look::blend(base, t)` 按 `t` 混合：背景/渐变/边框/焦点环用 `blend_color`（两端都在 `mix`；仅一端在则另一端透明度乘 `t` 或 `1-t`）、`blend_line`（宽度线性插值，缺省端取另一端宽度）、`blend_shadow`（两端都在线性插值几何与颜色；仅一端在则透明度乘 `1-t`/`t`；`t>=1` 直接取目标）、`blend_gradient`（形状不同按 `t<0.5` 取端点，同形状线性插值角度/颜色/位置）；`border_style` 仅 `t>=0.5` 切换；圆角逐角线性插值；阴影偏移/扩散与 `opacity` 线性插值。`Widget` 新增 `hover_look`/`active_look`/`focus_look: Look?` 与链式方法 `hover(fn(Style): Style)`/`active(...)`/`focus_within(...)`（用 `Look::diff(&w.style, &f(w.style.dup()))` 记录差异）。
- **动效开关（`theme.lx` / `damage.lx`）**：新增 `pub copy enum MotionEffect { Scroll, Reorder, Popup, Feedback }`；`Theme` 新增 `motion_scroll`/`motion_reorder`/`motion_popup`/`motion_feedback: bool`（`light()`/`dark()` 均 true）与 `motion_enabled(effect)`（`motion <= 0` 返回 false，否则按类别取开关）、`with_motion_effect(effect, on)`、`with_motion(motion)`；`damage.lx::theme_hash` 纳入 4 个开关。
- **动画状态（`event.lx`）**：新增 `pub struct Anim { id, slot, from, to, progress, shown }`（slot 0 hover / 1 active / 2 focus_within）；`InputState` 新增 `anims: Vec<Anim>`、`last_time: f64`、`has_time: bool`、`dt: f32`、`repaint: bool`；新增 `pub fn advance(state, seconds)` 推进状态时钟。
- **按帧推进（`dispatch.lx`）**：新增 `pub fn apply_states(state, root, tree, theme)`：按 `state.time - state.last_time` 计算 `dt`（首帧 0，负值夹 0），`seconds = if theme.motion_enabled(Feedback) { theme.motion } else { 0 }`；先序对位遍历值树与布局树，对带非空状态样式的节点分别计算 hover（`state.is_hovered(id)`）、active（`state.press` 目标在节点子树内，`is_within` 沿 parent 链上溯）、focus_within（`state.focus` 在节点子树内）的动画目标，`anim_step` 按 `(id, slot)` 维护 `Transition`（新条目直接落在目标；目标变化时 `from = shown`、`progress = 0`；`length = seconds * |to - from|`，`progress += dt / length` 夹到 1；缓动 `EaseOut = 1 - (1-t)^2`；未到位置 `state.repaint = true`），链式 `blend` 后写回 `tree.nodes[i].style`（`paint_widget`/`render_frame` 直接读节点样式，无需改 `paint.lx`）。
- **验证**：新增 `examples/stage8_states/`（`lx.toml` + `main.lx`），输出 11 行：`state_hover base=16777215`、`state_hover hover=1056816`、`state_child_hover card=1056816`、`state_press active=4214880`、`state_release hover=1056816`、`state_leave base=16777215`、`state_focus_within edge=16711680`、`state_motion midway=true in_flight=true settled=1056816`、`state_scroll_off hover_mid=true hover_end=1056816 focus_mid=true focus_end=16711680`、`state_feedback_off immediate=1056816 repaint=false`、`state_feedback_on repaint=true`；`crates/lx/tests/lxui.rs::stage8_states_ports_cpui_state_style_assertions` 逐行断言。
- **边界（明确不做）**：状态样式只支持 `hover`/`active`/`focus_within` 三类（不做 `focus`/`disabled`/`selected` 等）；`apply_states` 只处理 `Feedback` 类动效（Scroll/Reorder/Popup 仅保留主题开关与 `motion_enabled` 查询，未接滚动/重排/弹层动画）；不做帧间隔上限（1/15、1/60）与 `repaint` 驱动的宿主调度；不做 `Look` 的 `ring` 绘制差异以外的新绘制路径（`ring` 混合在样式上生效，paint 仍按原字段绘制）；不做 `active` 的 `touched` 语义与多指/右键状态样式；渐变混合仅按 `kind` 与字段线性插值，不做色标数量变化。
- **踩坑**：`blend_line` 用元组 `match` 返回 `Color?` 在代码生成期报 `LX0250`（泛型 enum 无载荷变体无法推断实参），改为显式标注类型的可变变量与 `match` 语句；`dispatch`/`apply_states`/`paint_widget` 在辅助函数里传 `&mut`/`&` 形参后不能再次整体使用，需 `&mut *st`、`& *root` 重借用；`InputState::new()` 指针默认在 `(0,0)`，若卡片位于原点首帧就会 hover，示例首帧需先把指针移到卡片外。


### 7.80 阶段 8 测试移植第八批：界面缩放 zoom（2026-12-22）

对照 cpui `tests/integration/zoom.rs`、`context/settings.rs`（`zoom_within`/`TEXT_SCALES`）、`ui.rs`（`Ui::zoom`/`set_zoom`/`window_size`）与无障碍根节点 transform，补齐界面缩放能力。

- **缩放钳制（`geom.lx`）**：新增 `pub fn zoom_within(zoom: f32): f32`，范围 `[0.5, 3.0]`（与文字缩放一致），非有限值（NaN/±inf）回退 `1.0`。
- **布局与窗口尺寸（`layout.lx`）**：新增 `window_size(width, height, zoom): (f32, f32)` 返回缩放后的逻辑窗口尺寸 `(width/zoom, height/zoom)`（对齐 cpui `Ui::window_size`）；新增 `layout_widget_zoomed(root, width, height, zoom)` 以 `width/zoom`×`height/zoom` 求解布局。
- **渲染（`paint.lx`）**：新增 `render_widget_zoomed(root, width, height, background, theme, scale, zoom)`，布局按 `(width/zoom, height/zoom)`、绘制按 `scale*zoom` 放大到同一物理位图（`width*scale`×`height*scale`）。
- **事件与指针（`event.lx`）**：`InputState` 新增 `zoom: f32`（默认 1.0）；`apply_event` 中 `Move`/`Press`/`Release` 的物理坐标除以 `zoom` 换算为缩放后逻辑坐标；新增 `zoom(state)` 与 `set_zoom(state, value)`（钳制后写入，改变时把已记录指针位置从旧逻辑坐标换算到新逻辑坐标并置 `repaint = true`）。
- **无障碍（`accessibility.lx`）**：`A11yNode` 新增 `transform_scale: f32`（默认 1.0）；新增 `extract_accessibility_zoomed(widget, zoom)`，所有节点 `transform_scale` 设为钳制后的缩放因子（对齐 cpui 无障碍根节点 transform scale）。
- **验证**：新增 `examples/stage8_zoom/`（`lx.toml` + `main.lx`），输出 5 行：`zoom_clamp low=0.5 high=3 nan=1`、`zoom_window width=200 height=150`、`zoom_click clicks=1 px=20 py=20`、`zoom_a11y nodes=2 scale_ok=true`、`zoom_render painted=true bg=true`；`crates/lx/tests/lxui.rs::stage8_zoom_ports_cpui_zoom_assertions` 逐行断言。
- **边界（明确不做）**：不做宿主侧缩放动画/平滑过渡；不做 `window_size` 的物理 DPI 换算（`scale` 仍由调用方传入）；无障碍只记录缩放因子，不生成完整 2D 变换矩阵；不做键盘/滚轮事件的坐标换算（滚轮量仍按逻辑像素计）。
- **踩坑**：lx 无 `f32::NAN`/`is_nan`，示例用运行期 `zero / zero` 构造 NaN；缩放后按钮圆角随之放大，采样像素需取按钮中心而非左上角。

### 7.81 阶段 8 测试移植第九批：无障碍运行时（assistive actions / 模态 / aria-label / 动态焦点）（2026-12-22）

对照 cpui `tests/integration/access.rs`、`tests/integration/modal_focus.rs` 与 `src/access.rs`，把无障碍语义层从静态导出扩展到运行时动作、模态隔离与动态焦点。

- **Widget 语义字段（`widget.lx`）**：`Widget` 新增 `a11y_label: str`（显式 aria-label，优先于内容文本）、`alt: str`（图片替代文本）、`modal: bool`（模态对话框标记）、`on_change: (fn())?` / `on_value: (fn())?`（辅助技术 SetValue / 步进回调）；链式方法 `with_a11y_label`、`with_alt`、`modal(on)`、`on_change(f)`、`on_value(f)`；`heading()` 自动标 `a11y_role = 11`（`ROLE_HEADING`）。
- **无障碍节点与导出（`accessibility.lx`）**：`A11yNode` 新增 `id: u64`（与布局节点 id 一致）、`focused: bool`、`modal: bool`、`has_numeric`/`numeric_value`/`numeric_min`/`numeric_max`；`label_of` 改为按 `Widget` 取标签（aria-label → Image alt/src → 各 Content 文本）；新增 `numeric_of` 提取滑块/进度条数值范围；新增 `extract_accessibility_state(widget, state)`：按 `state.focus` 标 `focused`、按 `state.zoom` 设 `transform_scale`，模态打开时用 `extract_modal_rec` 只导出模态子树；`extract_rec` 用 `child_id` 派生节点 id（与 `dispatch` 一致）。
- **辅助技术动作（`accessibility.lx`）**：新增 `A11yAction { Click, Focus, SetValue { text }, Increment, Decrement }`、`action_supported(role, focusable, action)`（对齐 cpui `actions(role)` 口径）与 `accessibility_action(state, root, target, action): bool`：目标必须在当前无障碍树中（模态打开时只含模态子树）且未禁用、角色支持该动作；通过则排队到 `state.a11y_click`/`a11y_focus`/`a11y_text`/`a11y_step`，下一帧 `dispatch` 应用。
- **模态与焦点（`event.lx` / `dispatch.lx`）**：`InputState` 新增 `modal_active`、`modal_id`、`modal_prev_focus` 与 4 个 a11y 待办槽；`dispatch` 开头用 `find_modal` 维护模态状态（打开时保存先前焦点并清空焦点，关闭后恢复）；`modal_blocked` 在模态打开时阻止命中不在模态子树或空白处的 Press/Release（清空 press 状态）；`focusables` 过滤为模态子树内；模态打开时 Escape 调 `fire_modal_close` 触发模态 `on_close`；`apply_a11y_requests` 应用 Focus/SetValue/Increment/Decrement（写文本并调 `on_change`、按 `max/10` 步进并调 `on_value`），Click 在焦点转移后置 `click_id`/`clicked`/`focus`。
- **验证**：新增 `examples/stage8_a11y/`（`lx.toml` + `main.lx`），输出 7 行：`a11y_static heading=设置 text=说明文字 input=original button=提交表单`、`a11y_numeric slider=4 min=0 max=10`、`a11y_alt image=公司标志`、`a11y_actions click=1 value=张三 change=1 slider=5 values=1 focus=true`、`a11y_action_ok click=true set=true step=true focus=true`、`a11y_modal dialog=1 buttons=1 inputs=0 bg_click=1 bg_chars=0 bg_action=false`、`a11y_modal_close escaped=true restored=true modal_off=true value=original`；`crates/lx/tests/lxui.rs::stage8_a11y_ports_cpui_access_assertions` 逐行断言。
- **边界（明确不做）**：平台无障碍 API 绑定（AT-SPI / UIA / NSAccessibility）与屏幕阅读器冒烟；ARIA live region；键盘导航树；`text_inside_a_widget_is_not_listed_twice` 的 Label 去重与 `keys_and_alerts_are_read_once` 的 Kbd/Alert 合并口径；辅助技术动作一次只排队一个目标（同帧多次调用后者覆盖前者）。
- **踩坑**：`(fn(str))?` / `(fn(f32))?` 字段解构后调用会生成 `lx_closure` 调用签名（`too many arguments to function call, expected 1, have 2`），`take<T>` 泛型同样受影响；回调改为无参 `fn()`（示例通过无障碍树回读新值断言），缺陷已回写待认领池；`accessibility_action` 的 Click 会覆盖 Focus，同帧排队时示例分两帧派发；`Widget::heading` 原映射 `Content::Text`，需显式标 `a11y_role` 才能导出 `ROLE_HEADING`。

### 7.82 阶段 8 测试移植第十批：键盘消费与快捷键（focus replay / 模态 Escape）（2026-12-22）

对照 cpui `tests/integration/keys.rs` 与 `src/context/focus.rs` / `src/input.rs`，给 lxui 补上按键消费、上报与焦点重放模型。

- **快捷键与按键状态（`event.lx`）**：新增 `Shortcut { cmd, ctrl, alt, shift, key }`（`command(c)`、`pastes()`）与 `KeyHolder { id, keys }`；`InputState` 新增 `keys`/`pending_keys`/`shortcuts`/`pending_shortcuts`/`claimed_keys`/`key_holders`/`replay_focus`/`replay_active`/`frame`/`replay_frame`/`text`/`editing_focus`；新增 `push_key`/`push_shortcut`/`key_equals`/`keys_contain`/`shortcut_equals`/`shortcuts_contain`/`copy_keys`/`copy_shortcuts`/`key_pressed`/`shortcut_pressed`/`key_pressed_on`/`pasted_on`/`request_focus`；`begin_frame` 清空 `claimed_keys`/`key_holders`/`editing_focus`，`dispatch` 开头把 pending 队列搬入本帧并清空，帧末递增 `frame`。
- **控件专属按键（`widget.lx`）**：`Widget` 新增 `widget_keys: Vec<Key>` 与链式方法 `keys(&[Key])`（声明控件聚焦时处理的按键并同时置 `focusable = true`，对齐 cpui `Canvas::keys`）。
- **派发消费（`dispatch.lx`）**：`Event::KeyDown` 也推入 `state.keys`；模态打开时 `claimed_keys` 加入 Escape；聚焦文本编辑控件（TextInput/Textarea/NumberInput/Select/Combobox/TimeInput）消费编辑键（Backspace/Delete/方向/Home/End/Enter/Space/字符键）但不吞 Escape，Backspace 按 UTF-8 字符边界删除前一个字符，`Char` 追加字符、粘贴快捷键把 `state.text` 追加到文本；聚焦可激活控件（Button/Toggle/Check/Radio/Switch/SidebarItem/MenuItem/Submenu/TreeItem）消费 Space/Enter 并触发点击；声明 `widget_keys` 的控件消费其声明的键；`request_focus` 的焦点重放跨一帧保持（`key_pressed_on`/`pasted_on` 可命中，应用级 `key_pressed` 因已消费不重复触发）。
- **验证**：新增 `examples/stage8_keys/`（`lx.toml` + `main.lx`），输出 7 行：`keys_unfocused backspace=true enter=true text=张三`、`keys_input backspace=false text=张 left=false escape=true`、`keys_button clicks=1 enter=false space=false after=3 backspace=true`、`keys_move first=false second=true text=张`、`keys_modal escape=false closed=true after=true`、`replay_key actions=1 raw=true received=true app=false`、`replay_paste actions=1 raw=true received=true text=abc`；`crates/lx/tests/lxui.rs::stage8_keys_ports_cpui_keys_assertions` 逐行断言。
- **边界（明确不做）**：完整 `KeySet`（WordLeft/WordRight/SelectAll/Cut/Undo/Redo 等编辑动作与文本选区/剪贴板）、IME 组合输入、按键重复与长按、平台键码映射；文本编辑仅支持尾部追加与尾字符删除，光标移动键只消费不移动插入点。
- **踩坑**：lx 里 `&mut Widget` 传给 `&Widget`/`&mut Widget` 形参前必须显式重借用（`& *w` / `&mut *w`），否则整体被移动（`LX0201`）；`match &w.content` 分支内直接给 `w.content` 赋值会与共享借用冲突（`LX0217`），需先构造 `Content?` 再在 match 外赋值；`claimed_keys` 的 `keys_contain` 判断与 `push` 相邻会触发共享借用冲突，改为手写循环；`Widget` 的 `on_*` 回调是每帧一次性 `take` 消费，示例复用值树时需每帧重建控件树（对齐 cpui 每帧重建 UI）才能重复触发回调。

### 7.83 阶段 8 测试移植第十一批：表格排序（2026-12-22）

对照 cpui `tests/integration/sorting.rs` 与 `src/table.rs`，给 lxui 补上表格列排序：表头点击/键盘循环升序、降序、关闭，方向箭头与无障碍 ColumnHeader。

- **排序类型（新增 `sort.lx`）**：`SortDirection { Ascending, Descending }`（`is_ascending`/`is_descending`/`code`）、`Sort { column: usize, direction: SortDirection }`（`ascending`/`descending`/`order`/`toggled`）、`copy_sort`/`sort_eq`；`toggled` 对齐 cpui：同列升→降→关，其他列或未排序→升序。独立模块避免 `widget.lx` ↔ `event.lx` 循环依赖。
- **值树与绑定（`widget.lx`）**：`Content::TableColumn` 新增 `sortable: bool`；`Widget` 新增 `sort_bound`/`sort`/`sort_changed`/`sort_header`/`sort_dir`/`on_sort_change` 字段，链式方法 `.sort(initial)`（绑定排序，等价 cpui `Table::sort`）、`.sortable()`（标记列可排序，等价 `TableColumn::sortable`）、`.sort_state()`、`.on_sort_change(f)`；`Widget::table_column`/`table_column_titled` 默认 `sortable: false`。
- **跨帧状态与响应（`event.lx` / `response.lx`）**：`InputState` 新增 `sorts: Vec<SortEntry>` 与 `has_sort`/`sort_of`/`set_sort`（首次遇到绑定表格时用 `.sort(initial)` 建立，之后以状态为准，应用通过 `state.sort_of(table_id)` 回读）；`Response` 新增 `srt: bool` 与 `sort_changed()`（对齐 cpui `TableResponse::sort_changed`）。
- **派发（`dispatch.lx`）**：`collect_marks` 与 `walk_dispatch` 沿值树跟踪外层表格绑定与列下标；仅已绑定排序的 sortable 列标题置 `sort_header`/`focusable` 并进入 Tab 序列，写入 `sort_dir`；点击（含 Enter 等效点击）或聚焦时 Space/Enter 触发 `Sort::toggled`，更新跨帧状态并置表格响应 `srt`/`w.sort_changed`、触发 `on_sort_change`；未绑定排序的 sortable 列保持普通文本（不可聚焦、无 ColumnHeader）；修正无焦点时 Tab 从第一个可聚焦节点开始（原先跳到下标 1）。
- **无障碍与绘制（`accessibility.lx` / `paint.lx` / `damage.lx`）**：新增 `ROLE_COLUMN_HEADER = 32`、`SORT_NONE/SORT_ASCENDING/SORT_DESCENDING` 与 `A11yNode.sort_direction`；`extract_rec` 跟踪表格绑定/列下标，仅生效表头导出 `ROLE_COLUMN_HEADER` 并报告方向，`supports_click` 纳入 ColumnHeader；`paint_table_column_title` 为生效表头绘制方向箭头（升序向上、降序向下、未排序弱化向上），标题宽度为箭头留位；`damage.lx` 的 `node_look` 哈希 `sort_header`/`sort_dir`，`hash_content` 纳入 `sortable`。
- **验证**：新增 `examples/stage8_sorting/`（`lx.toml` + `main.lx`），输出 5 行：`sorting_cycle asc=0:asc names=a.txt,b.txt,c.txt desc=0:desc names=c.txt,b.txt,a.txt off=none names=c.txt,b.txt,a.txt changes=3`、`sorting_other sort=1:asc names=c.txt,a.txt,b.txt`、`sorting_headers headers=Name,Size name=none size=asc size2=desc`、`sorting_keys enter=0:asc space=0:desc`、`sorting_plain headers=0 labels=`；`crates/lx/tests/lxui.rs::stage8_sorting_ports_cpui_sorting_assertions` 逐行断言。
- **边界（明确不做）**：不自动排序行（应用按 `state.sort_of(table_id)` 自行排序，对齐 cpui 回调口径）；不做多列排序/自定义比较器/排序稳定性配置；表头不画 hover/active 背景；不做列宽拖拽/调整；`Table` 布局方向沿用 lxui 现有纵向列容器。
- **踩坑**：`Ordering` 不在包文件预置作用域，`sort.lx` 需显式 `use core::ord::Ordering`；`u64` 没有 `.cmp()`（`core/ord.lx` 只给 i32/u32/i64/f64/str/char/bool），示例按大小比较用 `<`/`>`；示例 `main.lx` 的局部 `Widget` 直接传 `&mut root`（不是 `&mut *root`）；`cycle_focus` 无焦点时正向 Tab 原实现从 `step=1` 起算会跳过第一个可聚焦节点，改为无焦点时正向从 0、反向从 `n-1` 开始；表头点击/键盘在 `walk_dispatch` 子节点先于父节点处理的顺序下，用 `sort_changed_table` 记录触发源，父表格节点在子节点之后回填响应与 `on_sort_change`。


### 7.84 阶段 8 测试移植第十二批：文本选择与剪贴板（2026-12-22）

对照 cpui `tests/integration/selection.rs`、`context/text.rs::select_text`、`edit.rs::Cursor/word_at` 与 `ui/text_input/editor.rs::pointer`，给 lxui 补上可选中文本标签与文本输入的选区、复制与高亮。

- **选择辅助（新增 `selection.lx`）**：`TextSelection { id, anchor, caret }`（节点 id + 字节偏移锚点/游标）、`selection_start`/`selection_end`/`has_selection`；`word_range(text, pos)` 按字素边界与词字符（ASCII 字母/数字/下划线、全部非 ASCII）取 `pos` 所在词，末尾取最后一个词（对齐 cpui `edit::word_at`）；`text_offset(rect, text, size, wrap, align, x, y, scale)` 按 `layout_lines` + `line_height` 定位行、按 `Align` 求行起点、逐字素 `grapheme_advance` 取最近边界（对齐 `context/text.rs::text_offset`）。独立模块避免 `event.lx` ↔ `dispatch.lx` 循环依赖。
- **跨帧状态与快捷键（`event.lx`）**：`Shortcut::copies()`（Cmd/Ctrl+C）；`InputState` 新增 `selection: TextSelection?`、`clipboard: str`、`copied: bool`、`claimed_shortcuts: Vec<Shortcut>`；`begin_frame` 清空本帧 `clipboard`/`copied`/`claimed_shortcuts`；`shortcut_pressed` 排除已消费快捷键（应用层复制后不再重复处理）。
- **值树与绘制（`widget.lx` / `paint.lx`）**：`Widget` 新增 `selectable: bool`、`sel_start`/`sel_end`（每帧由派发写回本节点选区字节区间）与链式 `.selectable()`；`paint_text_selection` 按行与视觉顺序逐字素画 `theme.selection` 高亮，`paint_content` 的 `Content::Text`、`paint_text_input` 与 `paint_textarea` 在 `sel_start < sel_end` 时先画高亮再画文字（密码未显示时不画）。
- **派发（`dispatch.lx`）**：`walk_dispatch` 对 `selectable` 的 `Content::Text` 与 `is_text_editing` 的输入框（TextInput/Textarea/NumberInput/Select/Combobox/TimeInput）共用 `update_selection`：按下命中节点起选（`anchor = caret = text_offset`），按住左键拖动扩展 `caret`，双击按 `word_range` 选词，三击全选，Escape 折叠选区并消费按键；选区写回 `w.sel_start`/`w.sel_end` 并收集到 `SelCtx`（可复制文本）；帧尾若选区目标消失或按下非可选区域则清空 `state.selection`；有非空选区且收到 Cmd/Ctrl+C 时写 `state.clipboard`、`state.copied = true` 并 `claim_shortcut`。
- **验证**：新增 `examples/stage8_selection/`（`lx.toml` + `main.lx`），输出 6 行：`selection_drag copied=hello world 你好 consumed=true empty=true empty_consumed=false`、`selection_clicks word=hello all=hello world 你好 span=0:5 all_span=0:18`、`selection_plain copied=true consumed=false`、`selection_input word=alpha consumed=true`、`selection_wrap copied=AA`、`selection_escape collapsed=true`；`crates/lx/tests/lxui.rs::stage8_selection_ports_cpui_selection_assertions` 逐行断言。
- **边界（明确不做）**：不实现 `letter_spacing`/`line_height` 定制与 `line_clamp` 省略号排版，`Content::Text` 的 `intrinsic_size` 仍按单行计算（折行高度需显式 `.h(...)`，cpui `tracked_labels_wrap_and_copy_from_the_visible_line` 的 24/48 高度与省略号边界未逐一移植，改用显式高度折行标签验证可见行复制）；不做 Shift+点击扩展、拖拽自动滚动、选区替换/剪切/删除编辑、富文本（`RichText`）选区高亮、密码框选区显示与无障碍选区导出；剪贴板只写入 `InputState.clipboard` 供宿主读取，不接系统剪贴板。
- **踩坑**：`match &state.selection` 分支内直接给 `state.selection` 赋值触发 `LX0217`，改为先算布尔标志再在 match 外赋值；示例里 `copy` 是关键字，变量改名 `cp`；示例辅助函数形参是 `&mut InputState`/`&mut Widget`，转调其他辅助函数必须 `&mut *st`/`&mut *root` 重借用；`str` 字段从 `&mut` 借用上直接返回需拼接新串（`"" + st.clipboard`）；`paint_textarea` 原签名不含 `Widget`，为选区高亮补 `w: &Widget` 形参并同步调用点。


### 7.85 PNG 编码进度回调（2026-12-22）

`png::encode` 在 960×600 等大图上耗时数十秒（已知 P2 性能缺口），调用方此前无法向用户展示进展。

- **新 API（`packages/lxui/png.lx`）**：新增 `pub fn encode_with_progress(bitmap: &Bitmap, progress: fn(i32, str)): Vec<u8>`；与原 `encode` 共享 `encode_impl`，`encode`/`encode_16bit`/`encode_quantized` 传空回调 `noop_progress`，不改变既有行为与调用方。
- **进度点**：`encode_impl` 在分析图像、生成各候选扫描线、收集调色板、写入 zlib/IDAT 时回报 0..100 百分比与中文阶段说明；`zlib_best` 及其 `deflate_fixed`/`deflate_dynamic`/`deflate_optimal` 链路细分候选压缩阶段，`tokenize` 每 25% 子阶段、`tokenize_optimal` 每 10% 子阶段回报，长耗时 DP 搜索期间也能持续看到进展。回调为同步调用，不引入后台线程或平台依赖。
- **验证**：`crates/lx/tests/linc.rs::linc_headless_snapshot_outputs_png` 断言 stderr 含开始渲染、开始编码、100% 完成与写入提示，且 stdout 摘要与 PNG 尺寸不变；`linc_summary_without_out_skips_png_encoding` 断言无 `--out` 时不输出编码进度。Linc 侧每 ≥5% 节流打印到 stderr。
- **边界（明确不做）**：不改变 PNG 编码算法与耗时（优化另见看板 P2 PNG 编码性能条目）；不提供取消/中断或异步回调；不承诺固定刷新间隔（回调次数随图像尺寸/候选路径变化）。

### 7.86 阶段 8 测试移植第十三批：主题运行时与控件高度接线（2026-12-22）

对照 cpui `tests/integration/theme.rs` 剩余断言（appearance 选择/渐入、控件高度取自主题、scoped theme、painter hover、系统 `text_scale`），补齐 lxui 主题运行时。

- **主题运行时（`theme.lx`）**：新增 `Appearance { System, Light, Dark }`、`blend_theme(a, b, t)`（按进度混合全部颜色与尺寸令牌）与 `ThemeRuntime`：`new(theme)`（单主题，忽略外观模式）、`set_themes(light, dark)`、`set_theme(theme)`、`set_appearance(app)`、`set_system_dark(dark)`（仅 `System` 时影响选择）、`set_system_text_scale(scale)`、`set_text_scale_fixed(scale)`、`use_system_text_scale()`、`advance(dt)`（按目标主题 `motion` 时长 EaseOutCubic 渐入，结束精确落到目标主题）、`theme()`/`target()`/`is_dark()`/`is_animating()`。系统文字缩放经 `with_text_scale` 替换主题缩放（不叠加），固定缩放覆盖系统缩放。
- **控件尺寸档位（`widget.lx` / `layout.lx`）**：`Widget` 新增 `control_size: u8`（0=非控件，1=small，2=medium，3=large）与链式 `.small()`/`.large()`；`button`/`toggle`/`text_input`/`number_input`/`select`/`combobox`/`time_input`/`tabs` 默认标为 `2`。`layout.lx` 新增 `layout_widget_themed(root, w, h, scale, theme)`，按当前主题把控件节点高度覆写为 `control_height_sm`/`control_height`/`control_height_lg`；`layout_widget_scaled` 以 `Theme::light()` 为默认主题，`render_widget`/`render_widget_zoomed` 改用传入主题求解布局。
- **局部主题（scoped theme）**：`Widget` 新增 `theme_override: Theme?` 与 `.with_theme(theme)`；布局 `add_widget_themed` 与绘制 `paint_node` 进入节点时切换当前主题并传给子树（子节点可再覆盖），不影响兄弟/祖先。
- **painter hover 状态**：`Widget` 新增 `hovered: bool`（`dispatch.lx` 每帧把 `Response.hov` 写回）与 `on_paint: (fn())?`（`.on_paint(f)`）；`paint.lx` 新增 `painter_hovered()`，绘制 `Content::Drawing` 时把 `w.hovered` 写入全局并在回调期间暴露，回调结束后复位。
- **验证**：新增 `examples/stage8_theme_runtime/`（`lx.toml` + `main.lx`），输出 14 行：appearance 选择 6 行（`sys_dark=true dark=true`、`light=true`、`dark=true`、`system=dark`、`sys_dark=false light=true`、`ignores=true`）、`appearance_anim start_light=true mid=true end_dark=true animating=false`、`controls_theme 24,32,40,32,24,32,32,32`、`controls_compact 22,28,36,28,22,28,28,28`、`system_scale font=21 h=40 controls=32,40,48,40,32,40,40,40`、`fixed_scale font=14 h=32`、`system_again font=21`、`scoped_theme h=32,28 colors=true,true`、`painter_hover inside=true outside=false`；`crates/lx/tests/lxui.rs::stage8_theme_runtime_ports_cpui_theme_runtime_assertions` 逐行断言。
- **边界（明确不做）**：同帧重建/重排管线见 §7.90（`build_frame_themed`/`run_stable_themed`）；不做控件高度过渡动画、主题切换跨帧持久化上下文（`ThemeRuntime` 由宿主持有）、`Painter` 完整绘制命令集与 `response()` 其余字段（只暴露 `hovered`）。
- **踩坑**：`ThemeRuntime` 的 `impl` 方法不能写 `pub`（`LX1002`）；`Appearance` 无 `Eq`，比较用 `match`；`match &Theme?` 分支里 `t` 已解引用，不能再写 `*t`（`LX0228`）；`match &(fn())?` 分支里 `f` 已是 `fn()`，直接 `f()`；示例里 `Theme::light().background` 等临时字段取 `&` 会被 C 后端拒绝（rvalue 取址），需先落到局部变量再传 `&`；scoped button 中心像素会命中文字字形，采样点取 `x + 10`。

### 7.87 阶段 8 测试移植第十四批：文本排版测量（2026-12-22）

对照 cpui 集成测试 `selection.rs::tracked_labels_wrap_and_copy_from_the_visible_line` 与
`wrap.rs` 排版口径，补齐 lxui 文本排版测量剩余项：

- `font.lx`：`line_height_with(size, scale, custom)`（`custom > 0` 取 `custom * scale`，否则回退
  默认行高）、`grapheme_advance_spaced`、`text_width_spaced`（字距只加在相邻字素簇之间，
  单字素簇宽度不变）与 `text_height_with`。
- `textlayout.lx`：`layout_lines_spaced` 在折行时计入字距；`layout_lines_ex(gs, size, scale,
  max_width, wrap, spacing, clamp)` 返回 `(lines, truncated)`——`clamp > 0` 且超出时只保留前
  `clamp` 行，末行从尾部删字素簇直到「末行宽度 + 字距 + 省略号宽度」不超过 `max_width`，
  省略号宽度计入末行 `width` 供对齐使用。
- `widget.lx`：`Widget` 新增 `letter_spacing`/`line_height` 字段与链式 `.letter_spacing(f32)`/
  `.line_height(f32)`；`content_size` 对 `Content::Text`/`Content::RichText` 按字距/行高测量，
  `wrap` 且样式宽度为 `Fixed` 时按内容区宽度折行（含 `line_clamp` 截断）计算高度与最大行宽。
- `paint.lx`：`paint_text`/`paint_rich_text`/`paint_text_selection` 接入字距、定制行高与截断
  省略号绘制（`paint_ellipsis` 画 `…` 占位字形）；`paint_content` 传入节点字距/行高。
- `selection.lx`：新增 `text_offset_ex`（字距/行高/截断映射，截断末行省略号区域落到可见末尾）；
  `dispatch.lx` 可选中标签选区改用它。
- 新增示例 `packages/lxui/examples/stage8_text_metrics/`（5 行断言：font 度量、折行/截断排版、
  折行与截断 intrinsic 高度（含 RichText）、截断标签可见行拖选复制 `AA`、省略号像素）与
  `crates/lx/tests/lxui.rs::stage8_text_metrics_ports_cpui_text_metrics_assertions`。

边界：点阵字体下省略号以全角占位块绘制；`line_clamp` 仅按 `max_width` 截断末行，RTL
省略号换侧与全角标点挤压见 §7.91；布局仍为固有尺寸求解，折行高度只在样式宽度为 `Fixed` 时自动测量。

### 7.88 阶段 8 测试移植第十五批：富文本多样式 span（2026-12-22）

对照 cpui `rich_text.rs` / `rich.rs` 的多样式文本能力，补齐 `TextSpan` 样式与 `ui` DSL 入口：

- `widget.lx`：`TextSpan` 新增 `bold: bool`、`underline: bool`、`background: Color?` 字段；因 `Color?` 是 Move 类型，`TextSpan` 从 `pub copy struct` 改为 `pub struct`（现有构造点 `packages/linc/view.lx`、`examples/stage8_text_metrics/main.lx` 同步补默认字段）。
- `paint.lx`：新增 `paint_codepoint` 统一字形分派；`paint_rich_text` 逐字素按 span 绘制背景色（span 内包含字距，末字素不越界）、粗体（水平偏移 `max(scale, 1)` 重复绘制）与下划线（行高内底部 `max(scale, 1)` 粗线）；截断省略号仍取末行最后一个字素颜色。
- `damage.lx`：`hash_content` 对 `RichText` 每个 span 追加 `bold`/`underline`/`background` 哈希，样式变化会触发重绘。
- `dsl.lx`：新增扩展标签 `<rich-spans>`（`rich_spans(children~: Vec<TextSpan>, size~, wrap~, line_clamp~)`）与 `<span>`（`span(text~, color~, bold~, underline~, background~: Color?)`）；DSL 属性绑定对 `T?` 自动包 `Some`，因此写 `background="${color}"` 即可。标签总数 84 → 86（原 84 个设计稿标签不变，新增 2 个富文本扩展标签）。
- 跨 span 折行与纯文本共用同一套字素簇排版（`layout_lines_ex`），同文本不同切分与纯文本高度一致。
- 新增 `packages/lxui/examples/stage8_rich_text/`（4 行断言）与 `crates/lx/tests/lxui.rs::stage8_rich_text_ports_cpui_rich_text_assertions`。
- 边界：粗体是偏移重绘而非独立字重字形；斜体、删除线、行内代码/链接/标签样式与无障碍链接角色见 §7.92。

### 7.89 阶段 8 测试移植第十六批：文本选择剩余（2026-12-22）

对照 cpui `editing.rs` / `selection.rs` / `rich_text.rs` 的编辑与选区行为，补齐文本选择剩余能力：

- `event.lx`：`Shortcut` 新增 `cuts()`/`select_all()`；`Key` 新增 `WordLeft`/`WordRight`（`key_equals` 同步）；`InputState` 新增跨帧 `shift`（`set_shift`）与宿主剪贴板桥 `clipboard_bridged`/`clipboard_read`/`clipboard_write`（`set_clipboard_hooks`/`clear_clipboard_hooks`，默认 noop 钩子；未安装时只读写内存 `InputState.clipboard`）。
- `selection.lx`：新增 `next_boundary`/`prev_boundary`（字素簇边界）、`word_left`/`word_right`（按词移动）、`line_start`/`line_end`（按 `\n` 逻辑行）。
- `dispatch.lx`：新增 `handle_text_editing` 处理聚焦文本编辑控件的按键序列——方向/Home/End/Word 移动（Shift 保留 anchor 扩展，非 Shift 折叠；有选区时 Left/Right 折叠到选区边缘；密码框 Word 跳 0/len；单行 Up/Down 跳 0/len；多行 Up/Down 按列、Home/End 行首尾）、Backspace/Delete（有选区删选区，否则删前/后字素）、Enter（多行插 `\n`，单行不插入仅触发 submit）、Space/字符输入与粘贴（替换选区；单行把 `\r`/`\n` 折叠为空格；未注入 `state.text` 且装了桥时读宿主剪贴板）、全选/剪切（密码框禁复制剪切）与选区替换；复制由末尾统一按 `SelCtx.text` 写 `state.clipboard` 与宿主桥；`claim_editing` 增加 `WordLeft`/`WordRight`；`update_selection` 支持 Shift+点击扩展选区、密码框双击全选（不选词）且 `copyable=false`；`Content::RichText` 可选中；滚动容器内按住拖到边缘按固定步长 16 自动滚动 `scroll_y`/`scroll_x`。
- `paint.lx`：`Content::RichText` 在 `sel_start < sel_end` 时用 `spans_text` 调 `paint_text_selection` 绘制选区高亮；密码框隐藏时不画选区高亮。
- `accessibility.lx`：`A11yNode` 新增 `selection_start`/`selection_end`/`selected_text`；`extract_accessibility_state` 按 `state.selection` 导出当前选区纯文本与字节偏移，密码隐藏时不导出明文与偏移。
- `linc/editor.lx`：`handle_key` 接入 `WordLeft`/`WordRight`。
- 新增 `packages/lxui/examples/stage8_selection_remaining/`（11 行断言：全选替换、Shift+Word/字符选择与替换、复制/剪切/无选区不复制/单行粘贴折叠换行、多行 Enter/Home/End/Up/Down、密码框禁复制剪切与双击全选、Shift+点击扩展选区、富文本选区高亮与纯文本复制、拖拽自动滚动、无障碍导出选区、系统剪贴板桥写读与卸载）与 `crates/lx/tests/lxui.rs::stage8_selection_remaining_ports_cpui_editing_assertions`。
- 边界：未做 `read_only`/`max_length` 字段与粘贴空文本时 `Response.changed` 口径；拖拽自动滚动为每帧固定步长而非按时间速度；无障碍选区仅导出当前单节点选区；`state.text` 不按帧清空（由平台/测试在粘贴时注入）。

### 7.90 阶段 8 测试移植第十七批：主题同帧重建（2026-12-22）

对照 cpui `theme_set_without_input_rebuilds_within_the_frame` 与 `appearance_set_by_a_click_applies_to_the_same_frame`，补齐主题运行时变化后的同帧重建与重排：

- `theme.lx`：新增 `theme_eq(a, b)`（逐字段比较主题）；`ThemeRuntime` 新增 `dirty` 字段、`take_dirty()`/`is_dirty()`；`retarget` 在目标主题与当前目标相等时直接返回（不置脏、不重复重建），否则置脏并立即切换或开始渐入；`advance(dt)` 推进渐入时置脏（`dt <= 0` 不动）。
- `layout.lx`：新增 `build_frame_themed(ctx, state, rt, build)`，构建闭包签名 `fn(&mut BuildCtx, &mut T, &mut ThemeRuntime): Widget`（用非 `fn mut` 以便稳定帧重复传入）；每轮清脏 → `build` → 按 `rt.theme()` 调 `layout_widget_themed` → 若构建期间主题置脏则置 `relayout` 同帧重建，与 `available_width` 容器内宽收敛共用 `MAX_BUILD_PASSES = 8` 轮上限；轮数写 `ctx.passes`。
- `dispatch.lx`：新增 `run_stable_themed(ctx, state, app, rt, events, build)`，在 `run_stable` 的 build → layout → dispatch 循环上接入 `ThemeRuntime`，主题变化由 `build_frame_themed` 同帧重建重排，回调触发（`state.fired`）或主题仍脏时继续重跑。
- 新增 `packages/lxui/examples/stage8_theme_rebuild/`（5 行断言：构建闭包内 `set_appearance` 同帧重建并绘制暗色背景/强调色、目标未变不重建、`set_theme` 改字号同帧重排按钮下移、`advance` 置脏并混合主题、`run_stable_themed` 派发接线）与 `crates/lx/tests/lxui.rs::stage8_theme_rebuild_ports_cpui_theme_rebuild_assertions`。
- 边界：渐入仍由宿主持有 `ThemeRuntime` 并显式 `advance(dt)`；`build_frame_themed` 构建闭包不捕获环境（状态经 `&mut T` 传入）；同帧重建只重跑 build/layout（不重跑输入路由）。

### 7.91 阶段 8 测试移植第十八批：截断省略号边界（2026-12-22）

对照 cpui `wrap.rs::joint`、`wrap::paragraph_dir`/`align_offset` 与 `paint.rs` 的 RTL 省略号位置，补齐截断省略号边界：

- `font.lx`：新增 `squeezable(c)`（CJK/全角标点与弯引号候选范围，对齐 cpui `squeeze::candidate`）、`squeeze_between(a, b, size, scale)`（全角标点空白半边分类：前一个右侧空白且后一个有左/右空白，或两者都左侧空白时挤半个字宽 `-0.5 * size * scale`；点阵占位块按码点类别判定）与 `graphemes_width(gs, start, end, size, scale, spacing)`；`text_width_spaced` 计入相邻标点挤压。
- `textlayout.lx`：`layout_paragraph_spaced` 折行与 `line_width_of` 计入挤压；新增 `paragraph_rtl(gs, at)`（段落内首个强方向字符决定 RTL）、`line_x(rect, width, align, rtl)`（RTL 段落 Start 靠右、End 靠左、Center 居中，对齐 cpui `align_offset`）与 `line_offsets(gs, start, end, size, scale, spacing, rtl)`（行内每字素簇相对文本块左缘的 x 偏移，计入挤压；RTL 按逻辑起点在右映射）。
- `paint.lx`：`paint_text`/`paint_rich_text`/`paint_text_selection` 按 `line_offsets` 定位字素簇（含挤压），并按 `paragraph_rtl` 翻转对齐；截断末行在 RTL 段落把省略号画在行首左侧、文本右起（LTR 仍画在行尾右侧）；富文本背景带宽度计入挤压。
- `selection.lx`：`text_offset_ex` 按 `line_x`/`line_offsets` 与 RTL 视觉位置做命中映射（RTL 右半字素落到逻辑前边界）。
- 新增 `packages/lxui/examples/stage8_ellipsis_edge/`（4 行断言：段落方向、标点挤压宽度/偏移/折行、RTL 截断省略号左侧像素与文本靠右、对齐随方向翻转）与 `crates/lx/tests/lxui.rs::stage8_ellipsis_edge_ports_cpui_wrap_edge_assertions`。
- 边界：挤压按码点类别而非字形墨迹范围判定（点阵占位块无墨迹轮廓）；省略号仍为全角占位块；未做连字/字距微调（kerning）与逐字形 RTL 镜像。

### 7.92 阶段 8 测试移植第十九批：富文本样式剩余（2026-12-22）

对照 cpui `rich.rs::RunKind` 与 `ui/rich_text.rs::look`，补齐富文本样式剩余能力：

- `widget.lx`：新增 `SpanKind` 枚举（`Text`/`Code`/`Link`/`Tag`）与 `span_kind_code`；`TextSpan` 新增 `italic: bool`、`strike: bool`、`kind: SpanKind` 字段（现有构造点同步补默认值）。
- `paint.lx`：`paint_glyph`/`paint_glyph_bitmap` 采样支持斜体切变（顶部每行右移一列点阵宽度），`paint_codepoint` 增加 `italic` 参数；`paint_rich_text` 新增 `theme` 参数，按 span 绘制删除线（字高中线横线）与片段类别样式：`Code` 默认主题 `muted` 底色、`Link` 默认主题 `accent` 色并强制下划线、`Tag` 默认 `secondary` 胶囊底色（圆角 `line_height/2`）；显式非黑 `color` 仍覆盖链接/标签默认色。
- `damage.lx`：`hash_content` 对 `RichText` 每个 span 追加 `italic`/`strike`/`kind` 哈希。
- `accessibility.lx`：`Content::RichText` 中 `Link`/`Tag` 片段各导出一个 `ROLE_LINK` 子节点（id 为 `id.with_str("span").with_usize(i)`，label 为片段文本，focusable）。
- `dsl.lx`：`span` 新增 `italic~`/`strike~`/`kind~`（`code`/`link`/`tag`，其余按普通文本）。
- 新增 `packages/lxui/examples/stage8_rich_text_style/`（5 行断言：DSL 新属性、斜体像素差、删除线暗像素、Code/Link/Tag 背景与强调色、无障碍两个链接节点）与 `crates/lx/tests/lxui.rs::stage8_rich_text_style_ports_cpui_run_kind_assertions`。
- 边界：粗体仍为偏移重绘而非独立字重字形；行内代码/标签未加左右内边距（cpui `CODE_PAD`/`TAG_PAD`，宽度与纯文本一致）；链接/标签无 hover/pressed/焦点环交互态；点阵字体无独立斜体字形（切变近似）。

### 7.93 PNG 编码大图性能（2026-12-22）

针对 Linc M1 大图快照编码慢（960×600 约 60s、320×200 约 5s）的优化，保持输出字节不变：

- `tokenize_optimal`：由「每个位置遍历所有匹配长度做 DP」改为两遍：首遍用哈希链预计算每个位置的 `mlen`/`mdist`（带上一位置续比与最长匹配提前退出），第二遍按长度码分段（29 段）维护单调队列滑动窗口做代价 DP，`lit_cost`/`dist_cost` 预计算；单次 optimal 解析约 4–6× 提速。
- 调色板：`collect_palette` 与 `make_indexed_scanlines` 改用 1024 槽开放寻址哈希表定色/定索引（`pal_hash`），去掉逐像素线性扫描。
- 候选评估：新增 `zlib_wrap`/`zlib_quick`（fixed + 单遍 dynamic）/`zlib_optimal_only` 与 `EncChoice`/`choose_encoding`；原始扫描线 >256KB 时各色彩候选先用 `zlib_quick` 比较，胜出候选再补跑一次 optimal Huffman 解析并取较小者；小图仍走 `zlib_best` 全量评估。
- 实测（M4 Max，debug 构建）：960×600 约 64.9s → 约 2.6s，320×200 约 6.6s → 约 1.6s，160×120 约 1.7s → 约 0.5s；三档输出字节仍为 1776 / 333 / 210。
- 新增 `packages/lxui/examples/stage8_png_perf/`（3 行断言：960×600 编码解码往返一致、量化 PNG 可解码、16 位 PNG 往返一致）与 `crates/lx/tests/lxui.rs::stage8_png_perf_encodes_large_bitmap_with_roundtrip`。
- 边界：仍为单线程逐候选评估；大图按固定 256KB 阈值切换快速评估，小图仍跑全部候选的 optimal 解析；`encode_quantized` 的颜色收集与中位切分保持原实现。

### 7.94 阶段 8 测试移植第二十一批：主题同帧重建剩余（2026-12-22）

对照 cpui `theme.rs::appearance_set_by_a_click_applies_to_the_same_frame` 与渐入动画断言，补齐主题同帧重建剩余验证：

- `theme.lx`：新增 `ThemeRuntime.needs_repaint()`（渐入动画中返回真，宿主据此请求下一帧，对齐 cpui `FrameOutput.repaint`）。
- `examples/stage8_theme_rebuild/` 新增 5 行断言：点击按钮触发回调置位 → 构建闭包调用 `set_appearance(Dark)` → `run_stable_themed` 同帧重建重排（`click same_frame=true passes=2 builds=4`）；外观渐入逐帧推进（`fade mid=true end=true frames=8 ok=true`，中间色存在、8 帧内结束落到暗色）；每帧重复 `set_appearance(Dark)` 不重启动画（`repeat dark=true animating=false`）；`advance(1s)` 直接落定（`settle dark=true animating=false`）。
- `crates/lx/tests/lxui.rs::stage8_theme_rebuild_ports_cpui_theme_rebuild_assertions` 同步逐行断言（共 10 行）。
- 边界：渐入仍由宿主持有 `ThemeRuntime` 并显式 `advance(dt)`；构建闭包为普通 `fn` 不捕获环境（状态经 `&mut T` 传入）；同帧重建只重跑 build/layout 与空事件派发，不重放原始输入事件；不做控件高度过渡动画（与 cpui 一致，控件高度随主题直接切换）。

### 7.95 阶段 8 测试移植第二十二批：文本输入剩余（2026-12-22）

对照 cpui `editing.rs` 剩余断言，补齐文本输入剩余能力：

- `widget.lx`：`Widget` 新增 `read_only: bool` 与 `max_length: usize?` 字段及链式方法 `read_only()`/`max_length(n)`。
- `event.lx`：`InputState` 新增 `goal_col: usize?`/`goal_id: u64`，跨帧保持多行垂直移动的首选列，横向移动/编辑/指针按下时清空。
- `dispatch.lx`：
  - 只读输入可聚焦、选中、复制、单行 Enter 提交，但键入/删除/粘贴/剪切不改内容，`on_change` 不触发，粘贴事件不被消费；
  - `max_length` 按 Unicode 字符计数：键入/粘贴/替换选区时截断超出部分，无空位时拒绝（选区非空则删除选区）；`apply_states` 路径同样受 `read_only`/`max_length` 约束；
  - 粘贴空文本或内容无实际变化时 `changed=false`；换行规范化（`\r\n`/`\r`→`\n`，单行换行→空格）；
  - 多行 Up/Down 使用并保持首选列（按字素列计数），单行 Up/Down 到首尾；多行 Enter 插入换行，单行 Enter 触发提交；多行禁用提交事件；
  - 单行输入按光标位置计算水平滚动 `scroll_x`（密码按掩码宽度），`paint.lx` 在 `scroll_x != 0` 时用裁剪层平移绘制，`scroll_x == 0` 保持原像素路径；
  - 拖拽自动滚动按事件时间差 `dt` 与 960px/s 速度推进（纵向/横向，边缘带按高度 1/6 夹在 32–96 且不超过高度 1/4）。
- `accessibility.lx`：`A11yState` 新增 `read_only`；只读控件拒绝 `SetValue`；富文本 `Link`/`Tag` 子节点按父选区导出 `selection_start`/`selection_end`/`selected_text`。
- `examples/stage8_text_input_remaining/` 新增 10 行断言（粘贴空文本/文本、只读复制与提交、`max_length` 键入/粘贴/替换/超长/Backspace、多行 Enter 提交口径、垂直首选列、水平滚动与绘制、拖拽自动滚动、无障碍只读与 `SetValue` 换行折叠/截断/同值不触发、富文本多节点选区导出），`examples/stage8_selection_remaining/` 的 `edit_autoscroll` 期望同步为按时间推进（`y=12 x=13`）。
- `crates/lx/tests/lxui.rs::stage8_text_input_remaining_ports_cpui_editing_assertions` 同步逐行断言（共 10 行）。
- 边界：不做 IME 预编辑/提交、undo/redo、软折行下的 Home/End、`max_rows` 自动增高、多行滚轮滚动与光标跟随纵向滚动；拖拽自动滚动只按事件时间推进，不设速度上限；`max_length` 按 Unicode 字符（标量值）计数而非字素簇。

### 7.96 `ui` DSL `<image>` fit/sampling 与 PNG inflate 复用（2026-12-23）

- **dsl**（`packages/lxui/dsl.lx`）：`image` 标签新增 `fit`（`fill`/`contain`/`cover`/`none`/`tile`/`tile-mirror`）与 `sampling`（`nearest`/`bilinear`/`bicubic`/`lanczos`/`area`/`bilinear-linear`/`mipmap`）字符串属性，分别映射到 `ImageFit`/`ImageScale` 并调用 `Widget::image_scaled`；缺省仍为 `fill` + `nearest` 保持旧行为。
- **png**（`packages/lxui/png.lx`）：导出 `inflate_zlib_stream(data, limit)` 与 `inflate_raw_deflate(data, limit)`，把既有 zlib inflate 解析器复用于文档压缩流（PDF FlateDecode 与 ZIP 条目裸 deflate）。
- **示例与回归**：`packages/lxui/examples/dsl/main.lx` 追加 `<image fit="contain" sampling="bilinear"/>` 与默认值断言（输出 `dsl image fit=true sampling=true default=true`），`crates/lx/tests/lxui.rs::dsl_demo_declarative_tags_bindings_and_layouts` 同步 19 行断言。
- **Linc 接线**：`packages/linc/view.lx` 预览 PNG 改回 `ui` DSL `<image ... fit="contain" sampling="bilinear"/>`，移除 §6 该缺口。

### 7.97 BMP/GIF 图片解码（2026-12-23）

- **bmp**（`packages/lxui/bmp.lx`）：新增 `is_bmp`/`dimensions`/`decode`；支持未压缩 BI_RGB 的 8 位调色板、24 位 BGR 与 32 位 BGRA（`compression=3` 同样按 BGRA 接受），正高度自下而上与负高度自上而下两种行序、行 4 字节对齐，尺寸上限 16384×16384 且像素总数 ≤64M；32 位 alpha 全 0 时按不透明处理；不支持 RLE 压缩与 BI_BITFIELDS 自定义掩码，损坏/截断返回 `None`。
- **gif**（`packages/lxui/gif.lx`）：新增 `is_gif`/`dimensions`/`decode`；支持 GIF87a/GIF89a、全局/局部调色板、Graphic Control Extension 透明色索引、四遍隔行扫描、LZW 解码（clear/eoi、`code==next` KwKwK、码宽增长到 12 位上限），多帧顺序合成到逻辑屏幕最多 64 帧；不做动画时序/延迟/DISPOSAL 处理与帧间清屏。
- **paint 分派**（`packages/lxui/paint.lx`）：`load_image` 读取文件后按魔数分派 `BM` → `bmp::decode`、`GIF` → `gif::decode`，其余走 PNG 解码，图片缓存路径不变。
- **示例与回归**：新增 `packages/lxui/examples/bmp_gif_demo/`（硬编码 2×2 24 位 BMP 与 2×2 GIF 调色板/多 clear 码 LZW，断言尺寸与四角预乘像素），`crates/lx/tests/lxui.rs::bmp_gif_demo_decodes_dimensions_and_pixels` 逐行断言；Linc 预览接线见 Linc 设计稿 §M6 第三批。

### 7.98 Baseline JPEG 解码（2026-12-23）

- **jpeg**（`packages/lxui/jpeg.lx`）：新增 `is_jpeg`/`dimensions`/`decode`；支持 Baseline Sequential DCT（SOF0）8 位灰度与 YCbCr、4:4:4/4:2:2/4:2:0 等采样因子、DHT/DQT、DRI 重启间隔与字节填充/重启标记剥离；IDCT 用预计算 8×8 余弦基表做可分离变换，输出预乘 RGBA8 位图（Y 采样近邻上采样）。尺寸上限 16384×16384 且像素总数 ≤64M。
- **边界**：不支持 Progressive（SOF2）、算术编码、12 位精度、多扫描非交错与 CMYK；损坏/截断数据返回 `None`。
- **paint 分派**（`packages/lxui/paint.lx`）：`load_image` 读取文件后按 `FF D8 FF` 魔数分派 JPEG 解码；BMP/GIF/PNG 路径不变。
- **示例与回归**：新增 `packages/lxui/examples/jpeg_demo/`（硬编码 8×8 四象限 4:4:4 与 4:2:0 JPEG，断言尺寸、颜色容差与非法数据返回 `None`），`crates/lx/tests/lxui.rs::jpeg_demo_decodes_baseline_fixtures` 逐行断言；Linc 预览接线见 Linc 设计稿 §M6 第四批。

### 7.99 SVG / WebP VP8L / PDF 矢量栅格化（2026-12-23）

- **svg**（`packages/lxui/svg.lx`）：新增 `dimensions(text)` 与 `rasterize(text, max_dim): Bitmap?`；支持静态安全子集与 `translate/scale/rotate/matrix` 变换、`rect/circle/ellipse/line/polyline/polygon/path`（`M/L/H/V/C/S/Q/T/Z`）、常见颜色写法（`#rgb`/`#rrggbb`/命名色/`rgb()`）。安全上限：元素数 512、路径命令 4096、最长边 1024，拒绝脚本/事件属性等非静态元素；解析失败返回 `None`。示例 `packages/lxui/examples/svg_demo/` 断言矩形/圆/路径关键像素。
- **webp**（`packages/lxui/webp.lx`）：新增 `is_webp`/`dimensions`/`has_lossless`/`decode`；实现 RIFF/WEBP 容器解析与 VP8L 无损比特流（简单/规范前缀码、元前缀熵图、LZ77 回引用、颜色缓存、predictor/color/subtract-green/color-indexing 逆变换、alpha 预乘）。`dimensions` 同时支持 VP8L/VP8X；有损 VP8 与动画明确返回 `None`。示例 `packages/lxui/examples/webp_demo/` 用 2×2 VP8L 夹具断言像素。
- **pdf**（`packages/lxui/pdf.lx`）：新增 `rasterize(data, max_dim): Bitmap?`；解析 MediaBox、未压缩/FlateDecode 内容流、路径 `m/l/c/re/h`、填充/描边 `f/F/f*/S/s/B/b/n`、颜色 `rg/RG/g/G`、线宽 `w` 与 `q/Q/cm` 变换。文本与嵌入图像 XObject、裁剪路径不在该模块范围；OCR 无离线引擎，由 Linc 文本层 + ToUnicode 处理。示例 `packages/lxui/examples/pdf_demo/` 断言红色填充与蓝色描边像素。

### 7.100 PDF 嵌入图像与裁剪、Office 首屏版式栅格化、WebP 有损尺寸（2026-12-23）

- **webp**（`packages/lxui/webp.lx`）：`dimensions` 补 VP8 关键帧头解析（`VP8 ` 块，校验 `9d 01 2a` 起始码，读取 14 位宽高）；修复 `find_chunk` 32 位大端块长度只取低/高字节导致后续块定位错误的问题。VP8L 无损解码不变；有损 VP8 的像素解码由 Linc 预览层经 `lxpf::image::decode_image_rgba` 调用 macOS ImageIO 完成。
- **pdf**（`packages/lxui/pdf.lx`）：新增 `ClipEdge`/`ClipRegion` 与 `flatten_clip`/`clip_contains`，填充/描边先画到临时 `Bitmap` 再按裁剪区域合成；支持 `W`/`W*` 裁剪路径并在 `q`/`Q` 状态栈中保存恢复；解析资源 `/XObject` 与 `/Name Do`，支持 `/Subtype /Image` 嵌入图像（DCTDecode 走 `lxui::jpeg::decode` 或 FlateDecode 8 位 DeviceGray/DeviceRGB/CMYK 原始样本），按逆 CTM 采样单位方形并翻转 v 坐标。扫描件 OCR、嵌入字体轮廓/渐变/软蒙版与 Form XObject 仍不在本模块范围。
- **office**（`packages/lxui/office.lx`）：纯 lx 读取 OOXML ZIP（EOCD、中央目录、stored/raw-deflate），新增 `rasterize(data, ext, max_dim): Bitmap?` 支持 `docx`/`pptx`/`xlsx` 首屏版式：docx 段落/Heading1-3/`<w:tbl>` 表格网格与浅灰表头；pptx `slide1.xml` 标题/正文与左侧橙色强调条（16:9）；xlsx `sheet1.xml` + `sharedStrings.xml` 单元格/表头/网格；文本使用内置 8×8 点阵字形（非 ASCII 占位框）与贪心折行。ODF 像素版式、嵌入图片像素与字体轮廓仍待后续。
- **示例与回归**：`pdf_demo` 增加内嵌 2×1 RGB 图像与裁剪蓝矩形断言（`pdf_image=ok`/`pdf_clip=ok`）；新增 `packages/lxui/examples/office_demo/` 与 `crates/lx/tests/lxui.rs::office_demo_rasterizes_ooxml_layouts`；`webp_demo` 增加 VP8 关键帧 550×368 尺寸断言；Linc 预览接线见 Linc 设计稿 §M6 第六批。

### 7.101 SVG 渐变/滤镜、PDF Form/渐变、Office ODF 与嵌入图片、WebP 动画首帧（2026-12-23）

- **svg**（`packages/lxui/svg.lx`）：解析 `<defs>` 中的 `linearGradient`/`radialGradient`（`id`、用户空间坐标 `x1/y1/x2/y2`、`cx/cy/r`、`<stop offset stop-color/style>` 百分比与 0..1 偏移），`fill="url(#id)"` 通过临时遮罩位图 + 逐像素渐变采样合成（`SvgGradient`/`SvgStop` 命名避免与 `style::Gradient` 冲突）；解析 `<filter><feGaussianBlur stdDeviation>`，带 `filter="url(#id)"` 的图元先画入独立图层再经可分离盒式模糊合成。示例 `svg_demo` 增加线性/径向渐变与模糊滤镜断言（`svg_gradient=ok`/`svg_filter=ok`）。
- **pdf**（`packages/lxui/pdf.lx`）：`FormXRef`/`expand_forms` 递归（深度上限 8）扫描内容流中的 `/Name Do` 并内联 Form XObject（包装 `q` + `/Matrix` 的 `cm` + 递归展开内容 + `Q`），主循环跳过 `/Subtype /Form` 独立流；修复小型 PDF 中 `back` 初始值错误导致流前字典扫描为空、Form/Image 流未跳过的问题；`Shading` 解析 `/Shading` 资源与 `/ShadingType 2` 轴向、`3` 径向（`Coords`、`Function` 内联或间接对象 `C0`/`C1`/`N`），`sh` 操作符按当前 CTM 与裁剪区域绘制渐变（`pdf_form=ok`/`pdf_shading=ok`）。嵌入字体轮廓仍未实现（文本层/回退边界）。
- **office**（`packages/lxui/office.lx`）：`read_zip_prefix` 按中央目录前缀读取媒体条目；`decode_embedded_image` 按魔数分派 PNG/JPEG/BMP 解码并在 OOXML（`word/media/`、`ppt/media/`、`xl/media/`）/ODF（`Pictures/`）预览页底部等比绘制首张嵌入图片；新增 `odt`（`content.xml` 的 `<text:h>`/`<text:p>` 与 `text:span/tab/line-break` 纯文本抽取）、`ods`（`<table:table-row>`/`<table:table-cell>` 含 `table:number-columns-repeated` 重复列），`odp`（首个 `<draw:page>` 的 `<text:p>` 标题/正文）首屏版式栅格化；`rasterize` 分派六种扩展名（`office_embed=ok`/`office_odt=ok`/`office_ods=ok`/`office_odp=ok`）。
- **webp**（`packages/lxui/webp.lx`）：`WebpFrame` 解析 RIFF 顶层 `ANMF`（24 位 x/y/宽高/duration、blend/dispose 标志、首个子块偏移/长度），新增 `frames`、`frame_count`、`decode_first_frame`（静态 VP8L 或动画首帧 VP8L 解码并按 ANMF 偏移合成到 VP8X 画布；有损动画仍交平台解码首帧）。`webp_demo` 断言 2 帧动画元数据与首帧像素（`anim_first=ok`）。
- **Linc 预览接线**：`preview.lx` 图片分支对动画 WebP 输出“Animated WebP · N frame(s)”元信息，优先用 `decode_first_frame` 落 PNG 首帧预览图，成功时跳过有损回退；`interaction_check` 增加 2 帧动画 WebP 预览断言；Office 预览已自动覆盖 `.odt/.ods/.odp` 栅格化与嵌入图片。

## 8. 明确不做（省得下次重复讨论）

| 不做 | 理由 |
| --- | --- |
| 自研 OpenType shaping | 等于重做 harfrust；且 B 档一致性仍无保证。走 FFI |
| `<>` 字面量进语法 | DSL 稿 §1.3 已定（Scala 3 dropped、lx 的 `<` 三重歧义） |
| `<for>` / `<if>` 指令标签 | 第二套控制流语法，且与「语义由前缀承载」冲突；`${}` 插值 + `map` 足够（P3） |
| 事件返回值通道（`.clicked()` 原样保留） | 值树没有返回槽；强做要求「期望类型驱动展开」，展开期拿不到类型（DSL 稿 §1.2） |
| GPU 后端 / 视频 / 3D 内嵌 | cpui 自己也是 non-goal |
| 浏览器作为受支持平台 | cpui 的 `platform/web.rs` 只为官网 demo；lx 侧没有 wasm 后端 |
| iOS / Android 首版 | cpui 自己标 experimental；lx 侧要重写一套呈现，性价比最低 |
| CSS 文件解析 | 属 `css`...`` 用户 DSL，不是框架职责 |
| 把复刻代码塞进 `crates/lx/` | 复刻是**库工程**（`packages/`），语言能力才进编译器 |

> 原先列在「不做」里的「追平 C 档指标」已因 2026-12-18 拍板 P1=C 改为验收目标；其语言能力（无托管 f32 数据块、优化级别/SIMD）另立设计稿《流星语言 f32 与无托管数据块设计 v1》并在阶段 -1/1 排入。

### 7.104 painter 自绘 API 与富预览边界收口（2026-12-23）

- **painter 自绘**（`packages/lxui/paint.lx`）：新增 `PaintCmd` 与 `painter_queue`/`painter_clear_queue`/`painter_fill_rect`/`painter_draw_text`/`painter_draw_line`。`Content::Drawing` 渲染时先调用节点的 `on_paint` 回调，再按节点 rect 与缩放回放队列并清空，解决 `Widget::canvas` 无位图画制能力的问题；`custom_widget_demo` 新增 `painter_selfdraw=true` 像素回归，Linc 终端面板改为自绘。
- **painter 样式文本（12-28，给 Linc 终端对齐 Winc）**：`PaintCmd` 增加 `weight: u16`/`italic`/`mono`/`spacing: f32` 字段（默认 400/false/false/0），新增 `painter_draw_text_styled(x,y,text,size,color,weight,italic,mono,spacing)`；回放默认路径仍走 `draw_text_at`，带样式/等宽/字距时走 `draw_text_styled_at` 单行逐字素绘制（等宽族 `family=2`、粗体走 `weight=700` 及合成粗体回退、`mono` 切换 `set_text_mono_metrics`），`spacing` 用于把 0.6em 等宽前进补到终端 7.6pt cell 宽；不改变既有 `painter_draw_text` 行为。验证：Linc `interaction_check::check_terminal_text_style` 像素回归 + `lx check packages/lxui packages/linc` 261 passed。
- **WebP 动画**（`packages/lxui/webp.lx`）：新增 `WebpFrame.end`、`frame_container(data, idx)` 与 `decode_animation(data)`，对全 VP8L 动画按 ANMF 偏移/blend/dispose 逐帧合成到画布；Linc 预览优先纯 lx 合成，失败回退平台逐帧解码。
- **SVG 边界**（`packages/lxui/svg.lx`）：支持 `<use>`、`<text>`（复用 `draw_text_at`/`draw_glyph_at`）、`clipPath`、`mask` 与图层化滤镜（`feOffset`/`feColorMatrix`/`feComponentTransfer`），`svg_demo` 新增 5 组断言。
- **PDF 边界**（`packages/lxui/pdf.lx`）：支持 Type3 嵌入字形轮廓（迷你内容流解释器 `render_glyph_stream` + BT/ET/Tf/Tm/Td/TD/T*/Tj/TJ 等文本操作符）、ExtGState `/SMask` 软蒙版（`masked_composite`）。`pdf_demo` 新增 `pdf_type3=ok`/`pdf_softmask=ok`。限制：未实现 TrueType/CFF FontFile2 解析，软蒙版仅覆盖常用灰度 Form 路径子集。
- **Office 边界**（`packages/lxui/office.lx`）：docx/pptx/xlsx 支持多页分页（公开 `pages`/`page_count`/`rasterize_page`）、CoreText 注册字形优先绘制并缓存；ODF 仍单页。
- **OCR**（`packages/lxpf/ocr.lx`）：macOS Vision 识别预乘 RGBA 位图并按行返回文字，接入 Linc PDF 扫描件预览；非 Apple 平台返回空串。

## 9. 必须作者拍板的问题

> **2026-12-18 拍板**：P1=C、P2=A、P4=A、P5=C；其余 P3、P6–P14 全部按推荐 A。下表「推荐」列保留为原始建议，以「决议」列为准。

| # | 问题 | 选项 | 推荐 | 决议（2026-12-18） | 代价 / 连锁 |
| --- | --- | --- | --- | --- | --- |
| P1 | 「百分百」取哪档 | A 仅 A 档 / B A+B / C A+B+C | B | **C（A+B+C）** | 三项全进验收；C 档依赖 P5=C 的无托管 f32 数据块及优化级别/SIMD/池化等配套，阶段 -1/1 单列；原「只作目标不写验收」的结论作废 |
| P2 | 文本栈路线 | A 全 FFI 绑系统 shaping / B lx 自研 / C 先只做 Latin 子集 | **A**（阶段 2 前 B 不可行） | **A** | A 让复刻绑上三套平台代码；建议 HarfBuzz 统一 shaping（最接近 cpui/harfrust），CoreText/DirectWrite 负责平台字体与呈现 |
| P3 | `<for>`/`<if>` 指令标签 | A 不做 / B 做 | **A** | **A** | B 要同步改 DSL 稿 §4.4 的子集边界与 `LX0363` 单根口径 |
| P4 | widget 表示 | A 封闭 `enum Widget` / B trait+泛型（需先修 `LX0246`） / C 枚举 + `Ext` 逃生舱 | **A 起步，需要时升 C** | **A** | B 是「trait 方法在类型参数上可调」的语言级改造，牵动单态化与 mangle；C 削弱穷尽性检查 |
| P5 | 数值与内存口径 | A 全 `f64` / B 先补 `f32` 再复刻 / C 补「无托管 `f32` 数据块」 | **A 起步，阶段 1 前拍 B/C** | **C（含补 `f32` 基础 + 无托管 `f32` 数据块）** | 渲染层内存与吞吐直接受这条影响；C 档另需可配 `-O2/-O3`、SIMD/手写 C 内核、池化与事件循环阻塞等配套（§6.5） |
| P6 | children 展开形态 | A `Vec::new`+`push` 序列 / B 等集合字面量 / C 定长数组 + 长度实参 | **A**（B 落地后改发字面量） | **A** | A 每帧有分配；与 §6.5 池化绑定 |
| P7 | 颜色/命名值语法 | A 关键字 + `#rrggbb` 双形态 / B 只关键字 / C 引入 `color` 子 DSL | **A** | **A** | B 不够用（cpui 主题里颜色是 named 但支持任意色）；C 多一套语法 |
| P8 | 文本子节点语义 | A 纯文本子节点即内容实参 / B 必须显式 `text="..."` | **A** | **A** | A 与 HTML 直觉一致；B 让 `<button>Add</button>` 写不顺 |
| P9 | 包结构（单层依赖限制） | 结构：A 合并成 2 包 / B 先解依赖传递 / C 入口包统一拼合 | 结构 **A**（`lxpf+lxr+lxui` 合成一个 lib 包） | **A**（合并为 2 包，框架本体 lib 包名 `lxui`） | B 要动 `manifest.rs`/`module.rs`，是包管理条目范围，别为复刻先动。包名已定：框架本体与项目同名 `lxui`（对上游 `cpui`），2026-12-16 拍定，不再单独保留 `cpui` 包名 |
| P10 | 是否把「命名参数 + 默认值 + 集合字面量」列为复刻硬前置 | A 是 / B 先做位置式展开回退 | **A** | **A**（命名参数、默认值已落地；集合初始化字面量待做） | B 会让 DSL 稿 §12 的「表驱动默认值」复活（上一版已撤销） |
| P11 | 无障碍排期 | A 阶段 7 / B 提前到阶段 5 / C 划出范围 | **A** | **A**（纯 lx 语义树已落地，FFI 后置） | B 会让每加一个 widget 都要维护一棵语义树，工作量翻倍 |
| P12 | i18n 口径 | A 简化表 + 复数子集 / B 完整 Fluent / C v1 不做 | **A** | **A** | B 要搬 fluent-syntax 解析器，纯自研量大 |
| P13 | 帧内重建到稳定的实现 | A 框架内循环重跑 build（带上限）/ B 单趟 + 下一帧生效 | **A**（对齐 cpui「不会晚一帧」） | **A** | A 要求事件派发与状态读取可重入，回调不能改外部世界两次 |
| P14 | 复刻代码放哪 / 是否登记看板 | A 本稿只设计，先不动 TASKS / B 按阶段拆条目登记 | **A**（要登记时按看板规矩走查重 + worktree） | **A** | 这条与阶段 5 的墙有关：登记前先确认档期，否则占坑不做会挡别人 |

## 10. 验收与对拍方案

1. **API 覆盖清单**：从 `lib.rs` 的 108 个导出类型 + 165 个 `Ui` 方法 + 93 个 `Style` 方法生成 checklist（脚本可复用 `tools/` 的取值方式），逐项标「已移植 / 已改写 / 不做 + 理由」。**A 档验收 = 清单里没有未标注项**。
2. **示例移植**：`hello` `gallery` `catalog` `list` `canvas` `icons` `theme` `windows` `overlay` `i18n` 十个逐个跑通（10 个里 `i18n` 依赖 P12，已于 2026-12-20 按 P12=A 落地，见 §7.18）。
3. **测试移植**：72 个集成测试 + `cpui-test` 的 element 断言与 snapshot 机制（element 断言与快照编解码/diff/文件三态已于 2026-12-21 落地 `lxui::frame`，见 §7.26；其余 72 个集成测试移植待做）；`tests/zero_alloc.rs` 归 C 档验收（P1=C：稳定帧零分配必须达标）。
4. **视觉对拍**：同分辨率同 DPI 同主题截图，逐图 diff（±1px 容差），先做 B 档基线集（文本排版、表格、日历、色彩选择器）。阶段 1 的离屏对拍入口已落地：`tools/lxui-parity/`（口径：参考帧 3×3 纯色非边界像素逐字节一致，边界差异 ≤2% 且最大通道差 ≤32）。
5. **性能读数**：移植 `tools/cpui-bench`，输出与 cpui 官方数字并排列在文档里，**如实标注差距**，不许只挑好看的项；P1=C 下五项指标均为验收项。
6. **门禁**：本仓库规矩照走——worktree 分支 → 只改 `docs/design/` → AGENTS.md 六条门禁 → 合 main → 拆 worktree。本稿不含 `lx` 围栏，`lx check docs/**/*.md --verify-output` 会跳过；后续若把示例改成 `lx` 围栏，必须同步保证可编可跑。

## 11. 与既有设计稿和看板的关系

- **需要回填《DSL 设计 v1》的三处**：①§5.4 示例 `children = [text("a")]` 当前不合法（数组字面量 ≠ `Vec`），要改成 push 序列或挂前置条件；②§12/§5.4 的属性映射要从「只留别名与改名」扩到「**值种类取自形参声明**」（本稿 §5.2）；③P4 单根约束需要为 UI 场景放松（P3/§5.5）。
- **依赖《命名参数与默认值设计 v1》**：已定稿的 P1=B / P2=B / P3=A / P5=B / P8=B 全部是本稿 §5.2 的地基；P8=B（字段默认值另立）意味着 struct 目标的省略属性还得另立条目（P10）。
- **依赖《FFI 设计 v1》**：阶段 0 就是它的前两阶段；`Ptr<T>` 定稿与「外部内存 `defer` 释放、FFI 指针默认不 share」两条护栏直接进本稿 §6.2。
- **语言侧新增缺口清单**（是否登记由作者定，本稿不动看板）：`&mut` 进函数类型（`LX0303`，本稿取向已绕开，但闭包树方案要靠它）、trait 方法在类型参数上可调（`LX0246`，P4=B 才需要）、`mut self` 接收者、enum 载荷经 `match &mut` 可写（`LX0214`）、集合初始化字面量（已在板）、`f32`/无托管数据块（P5=C 已定为必做）、后端优化级别可配与 SIMD 表达（C 档配套）、缺陷 D-1。
- **AGENTS.md 的硬约束**：本稿不改编译器代码、不改 `docs/tutorial/`、不改 `SPEC-CORE.md`；任何语法承诺都标「设计稿」。

## 附录 A：取证来源

- **cpui 侧**（`/tmp/cpui-ref`，2026-12-16 浅克隆，`dev` 分支）：`README.md`（规模与指标）、`docs/design.md`（帧模型、六条 API 原则、分层表）、`crates/cpui/src/lib.rs`（108 导出类型、模块表）、`ui.rs` + `ui/*.rs`（165 个 `impl Ui` 方法，分布在 `ui.rs` 与 49 个子模块）、`ui/container.rs:1084`（`children` 闭包签名）、`ui/widget.rs:30/427`（`Response` 字段、`Element<'u,'a,W: Widget>`）、`element.rs`（`Content` 用 `Range<u32>` 索引共享文本缓冲）、`style.rs`（93 个 `Style` 方法）、`platform/{apple,windows,linux,android,web}.rs`、`crates/*/Cargo.toml` 与 `Cargo.lock`（328 包）。
- **lx 侧**：`parser.rs:769-806`（`param()` 的三种接收者）、`:1104`（impl 方法 `fn_decl(false, …)`）、`lexer.rs:20-25`（`Tok::Template` 无 `prefix` 字段）、`lexer.rs:251`（`keyword()` 全表无 `extern`）、`sema.rs:7076/7922`（`LX0246`）、`main.rs:691/740/744/1011/1734`（写死的 cc/link flag）、`docs/design/SPEC-CORE.md` §4.1（四类复制语义、`f32` 保留位）、§4.3（`dyn Trait` 不做）、README「已知限制」9/14/17/22、`.agents/TASKS.md`（FFI、集合字面量、trait 能力等条目现状）、《DSL 设计 v1》《命名参数与默认值设计 v1》《FFI 设计 v1》三份稿。
- **取值声明**：以上数字与行号是当次读数；cpui 在 `dev` 上持续推进，实现前重新核。

## 附录 B：本轮探针清单（`/tmp/lxp/`，未入库）

| 编号 | 文件 | 测什么 | 结果 |
| --- | --- | --- | --- |
| P-01 | `p2_chain.lx` | 按值 self 链式 builder | ✅ 通过（输出 100 / 8） |
| P-02 | `p3b.lx` | 数组字面量当 `Vec` 实参 | ❌ 类型 `[Node; 2]` ≠ `Vec<Node>` |
| P-03 | `p27_fnty2.lx` | `fn(&mut Ui)` 形参类型 | ❌ `LX0303` |
| P-04 | `p20_bound.lx`/`p21_gm.lx` | 类型参数上调 trait 方法 | ❌ `LX0246` |
| P-05 | `p22_enum.lx` | 递归枚举 + `Vec` 树 | ✅ 通过（输出 2） |
| P-06 | `p18_lt2.lx` | `struct E<'a>` | ❌ `LX0004` |
| P-07 | `p19_reffld.lx` | `struct B { r: &i64 }` | ✅ 通过（输出 9） |
| P-08 | `p24_mutmut2.lx` | `match &mut s` 写 enum 字段 | ❌ `LX0214`/`LX0228` |
| P-09 | `p34_cbwork.lx` | 节点存 `fn` 字段 + 先绑后调 | ✅ 通过（连调三次） |
| P-10 | `p14_tree.lx` | `enum W { Row(Vec<W>) }` + 字面量 | ❌ 同 P-02 |
| P-11 | `p35_coerce.lx` | 定长数组传 `&[T]`、字面量跟期望类型 | ⚠️ 需显式 `&`；整数/浮点字面量跟随形参成立 |
| P-12 | `p5_named.lx` | `fn f(gap: i64 = 8)` | ❌ `LX1002` |
| P-13 | `p33_glob2.lx` | 顶层 `let mut` 在 `main` 内写 | ❌ `LX0203` |
| P-14 | `p15_px.lx` | `Vec<u8>` 像素缓冲下标写 | ⚠️ 可用，但 `Vec::filled` 要 `usize`、`u8` 需显式 `as` |
| P-15 | `p26_fnty.lx` | `fn(&Ui)` 闭包尾是 `println` | ❌ **缺陷 D-1**：生成 `return printf(...)` |
| P-16 | `p32_final.lx` | `&mut 结构体字段` 作实参 | ✅ 该处无报错（借用本身合法） |

### 7.102 Widget 填充/裁剪链式方法与 Linc 视图修复（2026-12-23）

- **Widget 链式方法**（`packages/lxui/widget.lx`）：新增 `w_fill()` / `h_fill()` / `overflow_hidden()`，把对应的 `Style` 配置暴露到 Widget 层，便于 `Widget::scroll(...)` 等构造函数产物继续声明尺寸与裁剪。
- **Linc 应用**（`packages/linc/view.lx`）：侧栏、编辑区、预览区的 `Widget::scroll(...)` 统一加 `.w_fill().h_fill().overflow_hidden()`，修复滚动容器宽度为 0（侧栏文件树整块不可见）与内容高度未约束（主行被撑高导致状态栏被挤出窗口）的问题；侧栏/标签/状态栏标记改 ASCII（`*`/`>`），避免内置 8×8 点阵字体把非 ASCII 符号画成占位块。
- **字形位序修正**（`packages/lxui/font.lx`）：`glyph_pixel` 按 font8x8_basic 原始位序改为 bit0 最左，修复全部字形水平镜像；`font_demo` 断言与 §7.25 描述同步。

### 7.103 大位图渲染快路径（2026-12-23）

- **背景**：Linc 全屏 2× Retina 重绘 5120×2832 位图时，`fill_rect`/`Bitmap::blend_pixel` 逐像素调用 `over`/`clamp01`/`unit_to_u8`，且裁剪图层用 `Vec::filled` 逐元素 push 清零，单帧耗时约 5.9s，阻塞主线程导致全屏过渡卡顿。
- **改动**（`packages/lxui/bitmap.lx`、`raster.lx`）：
  - `Bitmap::new` 用 `RawBuf<u8>::zeroed(n).to_vec()` 连续分配/清零，替代 `Vec::filled` 逐元素 push；
  - 新增 `Bitmap::fill_solid_rect` 不透明矩形快速路径（按行直写预乘 RGBA8），`fill_rect` 对整数对齐不透明矩形整块直写、对不透明矩形的满覆盖内部块直写，仅亚像素边界保留逐像素覆盖率混合；
  - `clear`/`fill_solid_rect` 循环按 8/4 像素展开，降低循环回边 GC safepoint 频率；`Bitmap::composite` 用连续偏移索引替代每像素 `index()` 调用，并增加源 alpha=255、opacity=1 的直接拷贝快路径。
- **语义与验证**：透明/半透明、亚像素边界与缩放覆盖语义保持不变；`cargo test -p lx --test lxui` 54 项全过；Linc 无头 2× 渲染从 5916ms 降至约 320ms（debug lx）。

### 7.105 lxui 文本输入/富文本/省略号剩余边界收口（2026-12-23）

- **文本输入剩余**（`event.lx`/`widget.lx`/`paint.lx`/`dispatch.lx`）：`Key::Undo`/`Key::Redo` 与 `Shortcut::undoes/redoes`；`Event::Preedit/Commit` 输入法预编辑与提交（点击/焦点切换取消，预编辑期间抑制撤销与直接键入）；`TextHistory`/`CaretMemo` 实现撤销/重做（连续键入/删除合组，粘贴/剪切/IME 提交独立组）；软折行视觉行导航（`visual_lines_of`/`visual_row_at`/`visual_col_pos`）；`Widget::textarea_auto(_value)`/`.multiline(rows)`/`.max_rows(n)`/`.preedit(text, at)` 与自动高度；多行 `scroll_y` 裁剪滚动、滚轮滚动与光标跟随滚轮；修复文本域占位文本颜色回退；新增 `examples/stage8_text_input_more/` 与 7 行回归。
- **富文本样式剩余**（`font.lx`/`paint.lx`/`widget.lx`/`dispatch.lx`）：`glyph_rows_bold` 独立粗体点阵轮廓；`register_glyph_weight(cp, weight, ...)` 独立字重缓存（未注册粗体时对常规平台字形做轮廓加厚，不再双绘偏移）；行内代码/标签左右 padding（3px/6px 逻辑像素）与圆角背景延伸；`Widget` 新增 `pressed`/`focused` 状态，链接/标签支持 hover/pressed 配色与焦点环/加粗下划线；新增 `examples/stage8_rich_text_more/` 与 4 行回归。
- **截断省略号边界剩余**（`font.lx`/`textlayout.lx`/`paint.lx`）：`ink_squeeze_between` 按 ASCII 标点墨迹轮廓挤压空白列、`kern_between` ASCII 字偶间距（AV/To/Wa 等）；窄容器省略号按可用宽度压缩（`paint_ellipsis_w`，布局宽度同步）；`mirror_codepoint`/`mirror_rows` 与绘制层 RTL 逐字形水平镜像；`examples/stage8_ellipsis_more/` 5 行回归，同步 `stage8_demo` 中 "Total" 字偶间距后的基线宽度期望。

### 7.106 Office ODF 多页分页（2026-12-23）

- **odt**（`packages/lxui/office.lx`）：`render_odt_pages` 按段落/标题溢出与 `<text:soft-page-break/>` 自动换页（每页 A4 比例白底），首段/标题保持标题字号与颜色；修复 ODS 行迭代偏移（`</table:table-row>` 18 字节）导致只解析首行的问题。
- **ods**：`render_ods_pages` 遍历所有 `<table:table>`，按页面高度计算每页行数并分页绘制（首行表头底色、网格线、列宽自适应）；多表各起页。
- **odp**：`render_odp_pages` 遍历全部 `<draw:page>` 幻灯片，复用单页版式（强调条、标题/正文）逐页输出。
- **验证**：`office_demo` 新增 `office_odt_pages=ok`/`office_ods_pages=ok`/`office_odp_pages=ok`（软分页 2 页、多表+行分页 3 页、双 draw:page 2 页，页像素墨迹断言），`crates/lx/tests/lxui.rs::office_demo_rasterizes_ooxml_layouts` 同步。

### 7.107 PDF TrueType（FontFile2）嵌入字形轮廓（2026-12-23）

- **字体解析**（`packages/lxui/pdf.lx`）：`load_truetype_fonts` 从 `/Subtype /TrueType` 字体经 `/FontDescriptor` → `/FontFile2` 取流，解析 `head`（unitsPerEm/indexToLocFormat）、`maxp`、`cmap`（format 4，优先 Windows Unicode）、`loca`（短/长格式）、`glyf` 与 `hhea`/`hmtx`；`gids` 预计算 0..255 码位映射，宽度优先用 PDF `/Widths`，缺失时回退 `hmtx` 并折算千分单位。
- **轮廓绘制**：`tt_glyph_path` 解析简单字形（`endPtsOfContours`、flags 重复压缩、16 位/短坐标增量），按 TrueType 约定把连续离线点折叠为二次贝塞尔；`paint_pdf_tt` 用文本矩阵/CTM/字号组合变换后经 `paint_fill_clipped` 填充（支持裁剪与软蒙版分层），推进量按 `/Widths × 0.001 × 字号`。
- **边界**：复合字形（`numberOfContours = -1`）、CFF `/FontFile3` 与 Type0/CIDFont、多字节编码暂未支持，按空轮廓/回退处理。
- **验证**：`pdf_demo` 内嵌 320 字节最小 TrueType 字体（方形 A 字形）并断言墨迹/空白，新增 `pdf_truetype=ok`，`lxui.rs::pdf_demo_rasterizes_vector_and_images` 同步。

### 7.108 PDF 软蒙版 Alpha 模式与亮度权重（2026-12-23）

- `SoftMaskDef` 记录遮罩模式：`/S /Alpha` 按遮罩位图 alpha 通道取强度；`/S /Luminosity` 改为 Rec.601 权重（0.299R+0.587G+0.114B）而非等权平均。
- `masked_composite` 增加 `alpha_only` 参数，全部文本/图像/路径/Form/Shading 调用点传入对应掩码模式。
- `pdf_demo` 新增 `pdf_softmask_alpha=ok`（暗灰遮罩在 Alpha 模式下仍保持全不透明）。
- 边界：仍不支持嵌套 Form/XObject 的复杂遮罩内容、`/BC` 背景色与 `/TR` 传递函数、`/Matrix` 以外遮罩坐标系语义。

### 7.109 PDF TrueType 复合字形（2026-12-23）

- `tt_glyph_path_depth` 识别 `numberOfContours < 0` 复合字形，按组件记录解析 flags、glyphIndex、参数与变换：支持 `ARG_1_AND_2_ARE_WORDS`、`ARGS_ARE_XY_VALUES` 字节/字偏移、`WE_HAVE_A_SCALE`/`X_AND_Y_SCALE`/`TWO_BY_TWO` F2Dot14 矩阵、`MORE_COMPONENTS` 链与递归深度上限 8；`tt_append_path` 将组件轮廓按仿射变换追加到结果路径。
- `be16` 读取的 `numberOfContours` 按有符号 16 位解释，修复 `-1` 被当作 65535 的问题。
- 边界：点匹配参数（非 XY 值）未实现锚点对齐；`SCALED_COMPONENT_OFFSET` 未缩放偏移语义按默认未缩放处理。
- **验证**：第二份最小 TTF 含两个组件偏移复合字形，`pdf_demo` 新增 `pdf_truetype_composite=ok`，`lxui.rs` 同步。

### 7.110 PDF Type0 / CIDFontType2（Identity-H 双字节码）（2026-12-23）

- `TrueTypeFont` 增加 `cid` 标记：`load_truetype_fonts` 识别 `/Subtype /Type0` 字体，经 `/DescendantFonts` 找到 `/CIDFontType2` 后代字体，再沿 `/FontDescriptor` → `/FontFile2` 解析同一套 TrueType 表；CID 字体不构建 cmap 0..255 映射。
- `paint_pdf_tt` 对 CID 字体按 2 字节大端码切分（Identity-H），码值直接作为 gid，推进量暂按默认 1000 千分单位；普通 Type1 TrueType 仍按单字节 cmap 映射。
- 边界：暂未解析 `/W`/`/DW` 宽度数组与 `/CIDToGIDMap` 非 Identity 流、`/Encoding` 非 Identity-H、CFF 轮廓（`/CIDFontType0` / `/FontFile3`）仍为空回退。
- **验证**：`pdf_demo` 新增 `pdf_type0_cid=ok`（双字节 `00 01` 命中 gid1 方形字形），`lxui.rs` 同步。

### 7.111 PDF 软蒙版嵌套 Form 与 /BC 背景色（2026-12-23）

- `render_soft_mask_bitmap` 读取 `/BC` 背景色（1 或 3 分量，归一化 0..1）先铺满遮罩位图，再绘制遮罩内容；未覆盖区域按背景色而非透明参与亮度/Alpha 计算。
- 遮罩 Form 内容经 `load_forms` + `expand_forms` 递归展开嵌套 `/XObject Do`（含 `/Matrix` 生成的 `q cm ... Q`），由 `render_glyph_stream` 的 `cm`/`q`/`Q` 支持完成合成。
- 边界：`/TR` 传递函数尚未解析；嵌套图像 XObject（`Do` 指向 Image）在遮罩流内仍不绘制。
- **验证**：`pdf_demo` 新增 `pdf_softmask_nested=ok`（遮罩 Form 内 `/Fm2 Do` 半幅灰矩形）与 `pdf_softmask_bc=ok`（`/BC [1 1 1]` 右侧保持不透明），`lxui.rs` 同步。

### 7.112 PDF 软蒙版 /TR 线性传递函数（2026-12-23）

- `load_soft_masks` 在 ExtGState 的 SMask 字典中识别 `/TR` 引用，读取 FunctionType 2 的 `/C0`/`/C1`（首分量）存入 `SoftMaskDef`；`masked_composite` 对 Luminosity 亮度执行 `v = C0 + (C1 - C0) * t` 并钳制到 0..255。
- 边界：仅支持 `/N 1` 线性传递；非线性 `/N != 1` 视为恒等；`/TR` 内联函数字典与遮罩流内图像 XObject 仍未支持。
- **验证**：`pdf_demo` 新增 `pdf_softmask_tr=ok`（0.5 亮度经 C0=0.2/C1=1 映射为 0.6），`lxui.rs` 同步。

### 7.113 PDF CID `/W`/`/DW` 宽度与 `/CIDToGIDMap` 流（2026-12-23）

- `load_truetype_fonts` 对 Type0 后代字体解析 `/W` 数组：支持 `c [w1 w2 ...]` 逐 CID 形式与 `c1 c2 w` 范围形式，`/DW` 读取标量缺省宽度（缺省 1000）；`tt_glyph_width` 按 CID 命中宽度区间。
- `/CIDToGIDMap` 引用流式对象时读取 2 字节大端 CID→GID 表（`cid_map`），`paint_pdf_tt` 先按双字节取 CID，再查表得到 gid；`/Identity` 保持直映。
- 修复 `paint_pdf_tt` 与 `paint_pdf_text` 多字符字符串的文本矩阵未按前一字形推进量更新（始终用初始 `te/tf`）的问题，现在字符串内后续字形按 `out_e/out_f` 定位。
- 边界：`/W` 外数组未闭合/嵌套异常不校验；`/CIDToGIDMap` 越界 CID 回退 gid0；CFF 字体仍不支持。
- **验证**：`pdf_demo` 新增 `pdf_type0_cid_map=ok`（`/W [2 [500]]`、`/DW 400`、`/CIDToGIDMap` 流将 CID 2 映射到 gid1，双字形推进位置断言），`lxui.rs` 同步。

### 7.114 软蒙版 `/TR` N=2/N=3 非线性指数（2026-12-23）

- `SoftMaskDef` 增加 `tn` 字段，`load_soft_masks` 用 `dict_int` 读取 FunctionType 2 的标量 `/N`；`masked_composite` 对 Luminosity 亮度按 `/N = 2` 平方、`/N = 3` 立方计算后代入 `C0 + (C1 - C0) * t^N`。
- 其他 `N` 值仍按线性处理；非数组标量 `N` 读取问题修复（`dict_floats` 只支持数组）。
- **验证**：`pdf_demo` 新增 `pdf_softmask_tr_n2=ok`（0.5 亮度经 `N=2` 映射为 0.25），`lxui.rs` 同步。

### 7.115 PDF CFF `/FontFile3` 简单字体轮廓

第十四批补上 CFF Type1C 简单字体（非 CID）：读取 FontDescriptor 的 `/FontFile3` 流，解析 CFF Header、Name/Top DICT/String/Global Subr INDEX、CharStrings INDEX、charset（format 0/1/2）与 Private DICT 的 Subrs，按 PDF `/Encoding /Differences` 名称（标准 ASCII SID）映射到 gid，用 `/Widths` 推进笔位置。Type2 CharString 支持 `rmoveto/hmoveto/vmoveto/rlineto/hlineto/vlineto/rrcurveto/callsubr/callgsubr/return/endchar`，输出 1/1000 字面单位轮廓，复用 TrueType 的路径变换与裁剪/软蒙版合成。

边界：尚未支持 OpenType `OTTO` 包装的 CFF 表、CID-keyed CFF / `CIDFontType0`、其余 Type2 曲线与提示操作、CFF 实数编码；这些继续保留在看板。

### 7.116 PDF CFF 的 OpenType `OTTO` 包装与 CFF 表提取

第十五批在读取 `/FontFile3` 时识别 sfnt `OTTO` 头，按表目录取出 `CFF ` 表并复用 §7.115 的 CFF 解析与 Type2 绘制；原始 CFF 流继续直接解析。CID-keyed CFF 仍需后续支持。

### 7.117 PDF Type0 / CIDFontType0 与 CID-keyed CFF

第十六批支持 `/Type0` + `/CIDFontType0` + `/FontFile3`：识别 CFF Top DICT 的 ROS（`12 30`）或 `/CIDFontType0` 判定为 CID-keyed，`charset` 中的值按 CID 记录，Identity-H 双字节码查 CID→gid，推进宽度使用 `/DW`。新增 `pdf_cidfonttype0_cff=ok` 回归。

### 7.118 CFF Type2 剩余曲线操作

第十七批补齐 `hhcurveto`、`vvcurveto`、`hvcurveto`、`vhcurveto`、`rcurveline`、`rlinecurve`，其中 `hv/vh` 按切线方向交替并以末组 5 参数处理；新增 `pdf_cff_curves=ok` 回归。提示操作仍仅清空栈跳过（不影响轮廓），CFF 实数仍简化跳过。

### 7.119 PDF 软蒙版任意指数 `/TR`

第十八批用标量实数解析 FunctionType2 的 `/N`，指数非 1/2/3 时用 `exp(N·ln x)` 计算；新增 `pdf_softmask_tr_n05=ok`。`/TR` 文件对象中的解析保持 `C0/C1` 与指数形式。

### 7.120 软蒙版 Form 内的图像 XObject

第十九批让软蒙版 Form 解析自身 `/Resources /XObject` 的 Image 条目，并在内容流 `Do` 时用当前 CTM 绘制（复用 `image_from_obj` 与 `draw_image_clipped`）；新增 `pdf_softmask_image=ok` 验证 1x1 灰度图覆盖左半页时亮度遮罩生效。嵌套 Form 的 Resources 图像与表单递归共享仍按现有 `expand_forms` 边界处理。

### 7.121 圆角 overflow_hidden 裁剪

`paint_node` 在 `clip` 且四角有半径时，对子节点图层逐像素乘以圆角覆盖率（四角各自半径，按 `rounded_coverage` 口径），再与背景合成，实现圆角溢出裁剪；新增 `stage8_rounded_clip` 示例与回归。

### 7.122 CFF Type2 茎提示与 hintmask 跳过

第二十批在 Type2 解释器记录 `nstems`，处理 `hstem/vstem/hstemhm/vstemhm` 以及 `hintmask/cntrmask` 后的掩码字节数（`ceil(nstems/8)`），避免掩码字节被误当数字压栈；新增 `pdf_cff_hintmask=ok`。轮廓仍按无提示方式绘制。

### 7.123 CFF 实数与 Type2 255 定点数

第二十一批解析 CFF DICT 的 `30` 实数编码（符号、小数、指数），并在 Type2 数字解码中支持 `255` 的 16.16 定点数；新增 `pdf_cff_fixed=ok`。至此 PDF CFF 字体轮廓相关剩余边界已清空。

### 7.124 Form / Field 必填与错误态

对照 cpui `form.rs` 补全表单语义：

- `Widget::field` 支持 `.required()`（标签绘制 `*`，无障碍 `A11yState.required` 向下传导到全部子控件，不生成独立的 `"*"` 文本节点）；
- 支持 `.error(msg)` 与 `.error_frame(on)`：字段进入错误态时子文本输入框外框改用 `theme.danger`；`error_frame(false)` 只保留错误数据、不画红框，不影响其它字段；
- 新增示例 `packages/lxui/examples/stage8_form`（`form_required=ok`、`form_error=ok`）与回归 `stage8_form_ports_cpui_form_required_and_error_assertions`。

### 7.125 容器字体继承

对照 cpui `font_inheritance.rs` 补全字体继承语义：

- `Style` 新增 `font_weight`（0 继承 / 400 普通 / 600 semibold / 900 black）、`font_italic`（0 继承 / 1 斜体 / 2 直立）、`font_family`（0 继承 / 1 mono / 2 plain），对应 `font_normal`/`font_semibold`/`font_black`/`italic`/`not_italic`/`mono`/`font_plain` 构造器；`Widget` 提供同名链式覆盖；
- 绘制时 `paint_node` 沿树传递继承字体，`paint_text_styled` 按字重选粗体点阵、按斜体切变、按等宽加宽字距；富文本 run 继承容器字重/斜体；`heading`/`title`/`button` 保有自己的默认字体；`Overlay` 浮层重置继承；
- 新增示例 `packages/lxui/examples/stage8_font_inheritance`（`font_inheritance=ok`）与回归。

### 7.126 指针拖放（Pointer DnD）

对照 cpui `pointer_dnd.rs` 落地值树拖放语义：

- `Widget::draggable(payload)` / `.droppable()` 分别标记拖拽源与放置目标；
- `InputState` 新增拖拽状态：按下候选与起点、越阈激活（>4px）、`drag_payload`/`drag_source_id`、悬停目标 `drag_hover` 与归一化相对坐标 `drag_rel_x/y`、放置结果 `drag_dropped_from`/`drag_drop_to`、移出窗口 `dragging_outside` 与释放拖出载荷 `drag_detached`；
- `dispatch` 在每帧事件后更新拖拽：阈值内小移动仍算点击；越过阈值抑制源点击；`Escape` 取消不触发放置；窗口外释放产生拖出载荷；
- 新增示例 `packages/lxui/examples/stage8_pointer_dnd`（`pointer_dnd=ok`）与回归。

### 7.127 子树变换（scale / translate）

对照 cpui `transform.rs` 落地绘制层子树变换：

- `Style`/`Widget` 新增 `scale(v)` 与 `translate(x, y)`；`paint_node` 以父级线性变换合成当前节点（`eff_s = clamp(ps * own_s, 0.05..16)`，平移按 `eff_t = ps * own_t + pt`），当前节点自身矩形按父级变换映射、变换仅作用于后代；`Overlay` 重置继承变换；
- 非有限或超界的 scale 回退 1、translate 回退 0，非有限 scale 经 `effective` 清理；嵌套变换可正确合成（0.5 × 2 = 1.0，原点位移叠加）；
- 说明：本轮只覆盖绘制层变换；指针命中、焦点、滚动与浮层锚点尚未做逆变换映射，登记为后续边界；
- 新增示例 `packages/lxui/examples/stage8_transform`（`transform=ok`）与回归。

### 7.128 平滑滚动（scroll_smooth）

对照 cpui `scroll_smooth.rs` 落地平滑滚动：

- `Widget::scroll_smooth()` 标记滚动容器；`dispatch::scroll_smooth_to(state, root, tree, target, y, motion)` 启动缓动滚动（EaseOutCubic，每帧 0.06 进度），逐帧把目标滚动容器的 `scroll_y` 推进到目标并置 `repaint`；
- `motion=false` 或目标未启用 `scroll_smooth` 时立即跳转；`InputState` 记录 `glide_active/glide_id/glide_from/glide_to/glide_shown/glide_progress`；
- 指针按下取消当前滚动动画且不会恢复；多容器可同时平滑滚动到各自目标；
- 新增示例 `packages/lxui/examples/stage8_scroll_smooth`（`scroll_smooth=ok`）与回归。

### 7.129 弹层与子菜单（popup / submenu）

对照 cpui `submenu.rs` 与 `popups.rs` 落地独立状态机（与具体绘制解耦，供 widget/dispatch 或宿主菜单层复用）：

- `packages/lxui/submenu.lx`：`MenuNode`（label/enabled/checked/submenu/children）与 `SubmenuState`（`open` 根→深、`focus`、`chosen`、`toggled`），提供 `hover_label`/`key_right`/`key_left`/`key_escape`/`key_down`/`key_up`/`choose`，覆盖禁用项不展开、子菜单切换、叶子收起、复选保持链、逐级关闭与顶层循环切菜单；`open_deep()` 返回深→根便于对照 cpui 断言；
- `packages/lxui/popups.lx`：`TooltipState` 覆盖按目标自身延迟展示（切目标重新计时）、按下隐藏并抑制到离开、聚焦立即展示、锚点丢失隐藏、Escape 先关闭提示（消费则返回 true）；`place_tooltip` 按边与对齐计算提示矩形，空间不足翻到对侧并夹在窗口内；
- 边界：当前为语义/状态层，未接入 `paint` 浮层绘制与 `dispatch` 命中路由；
- 新增示例 `packages/lxui/examples/stage8_submenu`（`submenu=ok`）、`stage8_popups`（`popups=ok`）与回归。

### 7.130 组合框 / 日历 / 树控件（combobox / calendar / tree）

对照 cpui `combobox.rs`、`calendar.rs`、`tree.rs` 落地独立状态机（与绘制解耦）：

- `packages/lxui/combobox.lx`：`ComboState` 覆盖占位与已选值、忽略大小写子串过滤、上下键移动高亮、Enter/点击选择并关闭；打开时清空查询；
- `packages/lxui/calendar.lx`：`CalendarState` 覆盖固定 42 格（从当月 1 日起连续 6 周）、月份前后切换、点击/键盘按天、按周、按月移动、最小/最大可选日期边界与禁用星期；
- `packages/lxui/tree.lx`：`TreeState` 覆盖点击选择、双击分支展开/折叠与叶子激活、方向键上下移动/右键展开进子项/左键折叠回父项、展开态按节点值保持（重排后仍作用于同一标签）；
- 边界：当前为语义/状态层，未接入 `paint` 绘制与 `dispatch` 输入路由；虚拟化长树裁剪、IME 组合过滤等 cpui 边界未涵盖；
- 新增示例 `packages/lxui/examples/stage8_combobox`（`combobox=ok`）、`stage8_calendar`（`calendar=ok`）、`stage8_tree`（`tree=ok`）与回归。

### 7.131 富文本逐片段链接/标签交互（2026-12-23）

对照 cpui `rich_text.rs` 与 `tests/integration/rich_text.rs` 补齐同一段落内多个 link/tag 的逐片段交互：

- `paint.lx` 新增 `rich_span_at(rect, spans, size, wrap, clamp, align, spacing, line_h, px, py)`：按字素簇展开 spans（含 Code/Tag 左右 padding），与绘制同口径折行、RTL 与对齐，命中 Link/Tag 片段返回 span 下标，普通文本返回 `None`；`paint_rich_text` 新增 `span_hover`/`span_pressed`/`span_focus` 参数，逐片段决定 hover/pressed 配色、下划线加粗与焦点环（`None` 回退到控件级 `hovered`/`pressed`/`focused`）；
- `widget.lx` 新增 `span_hover`/`span_pressed`/`span_focus`/`span_clicked`/`span_middle_clicked` 字段与 `on_span_click`/`on_span_middle_click` 回调及链式方法；`event.lx` 新增 `Key::is_space()`；
- `dispatch.lx`：`collect_marks` 把每个 Link/Tag 片段的派生 id（`id.with_str("span").with_usize(i)`）加入焦点序列；`walk_dispatch` 按指针位置写入逐片段 hover/pressed，按 `state.focus` 写入焦点片段，点击/中键命中 link/tag 时写 `span_clicked`/`span_middle_clicked` 并触发回调（不触发控件 `on_click`/`on_middle_click`，点普通文本仍走控件点击），主键点击取焦到片段 id，中键不取焦；Tab 依次到 tag/link，Enter/Space 激活焦点片段；无障碍 `A11yAction::Click` 到 `ROLE_LINK` 子节点 id 时激活对应片段；
- 新增示例 `packages/lxui/examples/stage8_rich_text_span/`（7 行断言：逐片段 hover/焦点环绘制隔离、命中与 hover 状态、点击、中键、键盘、无障碍）与 `crates/lx/tests/lxui.rs` 回归；
- 边界：斜体仍为点阵切变近似（无独立斜体字形）；指针光标形状（link 手形/文本 I-beam）与 hover 渐入动画未做；禁用态富文本链接不可达未做（lxui 暂无控件级 disabled 语义）。

### 7.132 输入法（IME）组合与锚点

对照 cpui `ime.rs` 补齐自绘控件 IME 语义与候选锚点上报：

- `Widget` 新增 `ime_enabled`（`.ime()` 显式启用并置可聚焦）与 `ime_caret`（`.ime_caret(rect)` 绝对逻辑坐标光标矩形）；文本输入控件默认启用；
- `InputState` 新增帧结果字段 `ime_active`（当前聚焦控件是否可输入法）、`ime_area: Rect?`（候选窗锚点，优先显式 caret，否则节点矩形；被裁剪祖先完全遮住时为 None，但 `ime_active` 保持 true）、`ime_text`/`ime_committed_owner`（`.ime()` 自绘控件本帧提交文本与归属）；
- 聚焦画布：预编辑写入节点 `preedit` 供绘制；提交文本消费到 `ime_text` 不落到其他控件；编辑键由画布认领（`key_pressed` 不触发）；同控件再次点击清除预编辑；焦点移走取消预编辑并关闭 IME；
- 新增示例 `packages/lxui/examples/stage8_ime`（`ime=ok`）与回归。

### 7.133 富文本样式剩余边界（斜体真实字形 / 光标形状 / hover 渐入 / 禁用态链接）

对照 cpui `rich_text.rs` 收口 §7.131 遗留的样式与交互边界：

- **斜体真实字形**：`font.lx` 新增 `glyph_rows_italic(c)`（95 个 ASCII 码点的独立斜体点阵，顶部行右移 1 列，a/e/f/g/i/j/l/v/w/y 替换为真斜体字形）与 `glyph_rows_italic_bold(c)`（斜体点阵向右加厚一列）；`paint.lx` 的 `GlyphEntry` 新增 `italic`，新增 `register_glyph_style(cp, weight, italic, ...)` 与 `find_glyph_style(cp, weight, italic)`（`register_glyph_weight`/`find_glyph`/`find_glyph_weight` 委托之）；`paint_codepoint`/`paint_text_styled` 优先命中 `(cp, weight, italic)` 缓存，未命中时回退非斜体条目并置 `shear=true` 做平台字形切变近似，再回退常规字重并置 `synth_bold=true`；点阵路径斜体直接取独立斜体点阵，不再切变；
- **光标形状**：`event.lx` 新增 `pub copy enum CursorIcon { Default, Pointer, Text }` 与 `is_default()/is_pointer()/is_text()`；`InputState` 新增 `cursor: CursorIcon`（`new()` 与 `begin_frame()` 重置为 `Default`）；`dispatch.lx` 在非禁用控件上按富文本 link/tag hover 置 `Pointer`，`selectable` 的 Text/RichText 在 hover/press 时置 `Text`，禁用时不置；
- **hover 渐入动画**：`widget.lx` 新增 `span_hover_vals: Vec<f32>`（每帧 `walk_dispatch` 清空）；`dispatch.lx` 的 `walk_states` 改为接收 `&mut Widget`，对每个富文本片段以派生 id（`id.with_str("span").with_usize(si)`）调用 `anim_step(state, sid, 3u8, target, seconds)` 推进 0..1 过渡（非禁用且 `span_hover == Some(si)` 时 target=1.0）；`paint_rich_text` 新增 `span_hover_vals` 参数，Link 按 `hv` 插值前景色（混白 0.22）、`accent` 底色 alpha（0.12）与左右内边距（2.0*scale），Tag 按 `hv` 混白 0.12；`apply_states` 签名由 `&Widget` 改为 `&mut Widget`（同步 `stage8_states`/`stage8_selection_remaining`/`stage8_text_input_remaining` 示例）；
- **禁用态链接不可达**：`widget.lx` 新增 `disabled: bool` 字段与链式 `disabled(on)`；`dispatch.lx` 禁用时清零节点 `hov/prs/prs_start/clk/mid/rel/foc` 与 `hovered/pressed/focused`，跳过整个富文本片段交互块与 `is_label` 选区，`collect_marks` 不把控件与 link/tag 加入焦点序列，Enter 因焦点不在链接上不被消费并透传应用；`accessibility.lx` 导出 `disabled` 且 `focusable=false`，`A11yAction::Click` 对禁用链接返回 false；`paint_rich_text` 禁用时 `hv=0`、不画 hover/pressed/focus 态；
- 新增示例 `packages/lxui/examples/stage8_rich_text_gaps/`（4 行断言：`italic_face`、`cursor`、`hover_fade`、`disabled_links`）与 `crates/lx/tests/lxui.rs` 回归；
- 踩坑：`match &usize?` 的 `Some(v)` 中 `v` 已是 `usize`，不能写 `*v`（`LX0228`）；`Event::Move/Press/Release` 的 `time` 会写入 `state.time`，渐入测试需给事件传递增时间（`time: 0.06`），否则 `dt=0` 动画不走；`apply_states` 改 `&mut Widget` 后所有调用点需同步；
- 边界：独立斜体点阵仅覆盖 ASCII 可打印字符，非 ASCII 斜体仍走平台字形切变回退；`disabled` 目前主要约束富文本链接/标签与焦点收集，尚未扩展为所有控件类型的统一禁用绘制语义。


### 7.134 控件级 paint / dispatch 路由（2026-12-23）

把 7.129 / 7.130 的语义状态机真正接入控件树，不再只作为独立逻辑模块：

- `widget.lx`：`Widget` 新增视图字段 `options`/`combo_open`/`combo_active`/`combo_matches`、`cal_year`/`cal_month`/`cal_day`/`cal_has`、`tree_selected`、`menu_items`/`menu_open`/`menu_focus`/`menu_chosen`/`menu_toggled`、`tooltip_shown`/`tooltip_rect`，提供 `.options(items)` / `.submenu_items(nodes)` / `.calendar_date(y,m,d)` 配置；文本输入/多行文本域/组合框/日历/子菜单/带文字树节点默认 `focusable = true`；
- `event.lx`：`InputState` 新增跨帧控件状态：组合框打开节点/查询词/高亮下标、激活子菜单节点与展开链/焦点/最近选择、按节点 id 记忆的日历 `CalendarMemo`、树展开标签集合与选中标签、`TooltipState` 与提示归属；`combobox.lx` 暴露 `filter_options(options, query)`；
- `control_route.lx`（新模块）：`route_controls(state, root, tree)` 在 `dispatch` 每帧末尾调用，按先序对应布局树节点路由：组合框点击开合/输入过滤/上下键/Enter 确认/候选点击/外部点击关闭；日历按节点 id 持久化年月/选中日、点击日期格与方向键（天/周/月）移动并回写 `Content::Calendar.selected`；树单击选中、双击展开/折叠、上下键移动焦点、左右键收起展开；自包含子菜单点击开合、面板悬停/点击、键盘逐级展开/关闭/Enter 选择并记录复选/选择结果；`Widget.tooltip` 悬停 600ms 延迟显示、按下隐藏、焦点立即显示、Escape 关闭、锚点丢失隐藏并计算矩形；
- `paint.lx`：`paint_calendar` 分支在 `cal_has` 时绘制年月日表头；树节点按 `tree_selected` 绘制选中底；`paint_widget` 在整树绘制后统一绘制覆盖层 `paint_control_overlays`：组合框候选列表（当前高亮行）、子菜单逐级面板（禁用色/复选/箭头/焦点行）、悬停提示气泡；
- 新增示例 `packages/lxui/examples/stage8_control_route`（`control_route=ok`：组合框、日历、树、子菜单、工具提示的 dispatch 状态与页面渲染）与 `crates/lx/tests/lxui.rs` 回归；
- 边界：子菜单只支持自包含单按钮+面板（尚未接顶栏多菜单条），树虚拟化长列表裁剪与 IME 组合过滤仍未做。

### 7.135 截断省略号边界剩余收口（三点窄省略号 / 全角标点墨迹空白）

对照 cpui `squeeze.rs` 与 `wrap.rs` 收口 §7.105 遗留的省略号与挤压边界：

- **全角标点墨迹空白**：`font.lx` 新增 `punct_ink(c)` 返回全角标点在 1em 字格内的墨迹水平范围 `(x0, x1)`，新增 `blank_of_ink(ink)` 按 cpui `blank_of` 的中轴 ±6% 容差判定 `Left`/`Right`/`Neither`（墨迹在左半 → 右侧空白，墨迹在右半 → 左侧空白，居中/占满不挤压）；`punct_blank` 改为先过 `squeezable` 再查 `punct_ink` + `blank_of_ink`，不再直接按码点类别表返回空白半边；
- **三点窄省略号**：`paint.lx` 的 `paint_ellipsis_w` 由单个圆角占位块改为三点圆点（默认 0.8em 宽，点径 0.16em、点距 0.16em，垂直居中）；可用宽度不足时按 `ew` 等比压缩点径与间距，点径小于 `2*scale` 时退化为 1 像素三点并按可用宽度均匀分布，保证不越界且可见；
- **复核**：`paint_text_selection` 已按 `line_offsets` + `line_visual_order` 逐字素绘制选区高亮（含挤压与 RTL 映射）；ASCII 标点墨迹挤压、kerning、RTL 逐字形镜像已在 §7.105 落地；
- **验证**：`examples/stage8_ellipsis_more/` 新增 `ellipsis_dots wide=true narrow=true tiny=true` 与 `punct_ink right=true left=true mid=true squeezed=true` 两行断言，`crates/lx/tests/lxui.rs::stage8_ellipsis_more_ports_ink_kerning_and_rtl_mirror` 同步；
- 边界：全角标点仍无真实 CJK 点阵轮廓，`punct_ink` 为按标点类别给出的占位墨迹范围（口径与 cpui 的墨迹阈值一致）；ASCII kerning 仍为经典成对表，未接入平台字体 kerning 表。

### 7.136 富文本样式剩余边界（续）：非 ASCII 斜体占位字形与统一 disabled 语义

对照 cpui `Style::dimmed` 与各控件的 `disabled` 处理，收口 §7.133 遗留的两条边界：

- **非 ASCII 斜体占位字形**：`paint.lx` 新增 `paint_missing_glyph(bmp, x, y, adv, fs, scale, color, italic, bold)`，替换 `paint_text`/`paint_text_styled`/`paint_codepoint` 中三处无字形占位绘制。正体非粗体仍画原圆角块；斜体用 4×4 超采样的斜切圆角块（顶部右移 `fs * 0.18`，随高度线性回正）近似，粗体加宽到 0.9em，保证 CJK/全角无内置点阵字符在斜体/粗体下与正体有可见差异；ASCII 仍走 `glyph_rows_italic`/`glyph_rows_italic_bold` 独立点阵；
- **统一 disabled 语义**：
  - `paint.lx`：`paint_node` 新增 `inh_disabled`，顶层禁用节点（`w.disabled && !inh_disabled`）把整棵子树按 `theme.disabled_opacity` 降透明度合成（对齐 cpui `Style::dimmed`），子节点继承 `eff_disabled` 且不再重复降透明度；`paint_content` 新增 `disabled` 参数并透传给 `paint_rich_text`；
  - `dispatch.lx`：`collect_marks`/`walk_dispatch`/`walk_states`/`apply_text_rec`/`apply_step_rec`/`update_ime_walk` 全部新增 `inh_disabled` 并向下继承；禁用节点不进焦点序列、不收集 `on_wheel` holders、不参与键盘快捷键 holders、不响应 hover/active/focus 样式过渡与富文本片段 hover 渐入、不进入文本编辑分支（`editing` 与选区更新加 `!disabled`）、无障碍 SetValue/Step 被拒；`walk_dispatch` 禁用时额外清零 `r.chg/pst/sub`；
  - `accessibility.lx`：`extract_rec`/`extract_modal_rec` 新增 `inh_disabled` 继承，`state_of(w, disabled)` 按有效禁用态导出 `focusable=false` 与 `disabled=true`，富文本 link/tag 子节点、密码 reveal 按钮与排序列表头同样继承；
- **验证**：`examples/stage8_rich_text_gaps/` 新增 3 行断言：`non_ascii_italic face=true italic=true bold=true`、`disabled_controls hover/click/wheel/input/tab/a11y/dim`（按钮悬停样式不生效、点击/滚轮/输入/粘贴/Enter/Tab/无障碍动作全拒、降透明度绘制）与 `disabled_parent click/tab/a11y/dim`（父容器禁用向子控件继承）；`crates/lx/tests/lxui.rs::stage8_rich_text_gaps_ports_italic_cursor_fade_and_disabled_links` 同步；
- 边界：非 ASCII 斜体/粗体仍为占位块几何近似，尚无真实 CJK 轮廓；`disabled` 绘制降透明度只作用于顶层禁用节点，嵌套禁用节点不叠加透明度。

### 7.137 顶栏多菜单条（MenuBar 标题开合 / 悬停切换 / 键盘循环 / 面板覆盖层与无障碍）

对照 cpui `menu_bar.rs` 8 个集成测试语义，把菜单栏从静态容器扩展为可交互控件：

- **控件模型**：`widget.lx` 的 `Content::Menu` 改为 `Menu { label: str }`（空 label 仍为独立面板，非空为菜单栏标题）；新增 `Widget::menu_title(label, items)`（高 32、左右内边距 10，`menu_items` 为下拉面板节点树）；`Widget::menu_bar(children)` 设为 `focusable = true`；`Content::Menu { label }` 的固有尺寸按标题文本宽度计算；
- **路由状态机**（`control_route.lx::route_menu_bar`，仅作用于 `Content::MenuBar`）：复用 `InputState.menu_id/menu_open/menu_focus/menu_chosen/menu_toggled`；未激活时点击标题打开并高亮标题（焦点停在标题），菜单栏或标题聚焦时 Down/Up 打开首个/末个可用菜单并预选首项/末项；激活时点击同标题关闭、点击其他标题直接切换、点击面板项或无障碍合成 id 选择、点击外部关闭（Enter 合成点击不误关）；悬停其他标题切换（禁用标题不动作）、悬停面板行移动焦点/展开子菜单；键盘 Escape 关闭、Left/Right 在标题间循环并跳过禁用（无其他可用时停留）、Down/Up 在面板内循环跳过禁用项（焦点在标题时选首/末可用项）、Enter 选择；展开标题子节点的 `menu_open` 同步供高亮与无障碍 `expanded`；新增 `menu_bar_panel_rect`/`menu_bar_row_rect` 面板几何（宽 144、行高 24、锚定标题下方 2px）；
- **绘制**（`paint.lx`）：`paint_menu_title` 在展开/悬停时绘制 `theme.selection`/`theme.muted` 圆角底与 14px 文本；抽出 `paint_menu_panel_stack` 供自包含子菜单与菜单栏共用（面板底色/边框、焦点行 `theme.selection`、禁用色、复选 `v`、子菜单 `>`）；`paint_control_overlays` 新增 `Content::MenuBar` 分支按展开标题定位面板覆盖层，自包含子菜单分支限定为 `Content::Submenu` 避免与标题的 `menu_items` 冲突；
- **无障碍**（`accessibility.lx`）：`Content::Menu { label }` 非空导出 `ROLE_MENUITEM`、空导出 `ROLE_MENU`，`label_of` 返回标题文本，`state_of` 按标题 `menu_open` 导出 `expanded`；`extract_rec` 对展开的 `MenuBar` 合成 `ROLE_MENU` 面板与逐项 `ROLE_MENUITEM` 子节点（含 `focusable`/`disabled`/`checked`），支持 `A11yAction::Click` 选择面板项；
- **验证**：新增示例 `packages/lxui/examples/stage8_menu_bar/`（`menu_bar=ok`，覆盖 cpui `menu_bar.rs` 8 个测试语义：a11y 点击标题开合与选择、仅展开时悬停切换、直接点击切换、左右键循环、Escape/外部点击关闭、Tab+Down+Down+Enter 键盘选择、禁用标题跳过与停留、切换菜单高亮吸附像素断言）与 `crates/lx/tests/lxui.rs::stage8_menu_bar_ports_cpui_menu_bar_assertions` 回归；
- 边界：菜单栏仅支持自上而下的多标题下拉（不含原生系统菜单栏/快捷键注册）；面板行高与宽度为固定几何（144/24），不含长菜单滚动裁剪。

### 7.138 树虚拟化长列表裁剪与多选导航（TreeWindow / virtual_tree / Home-End / Shift-Ctrl 多选）

对照 cpui `tree.rs` 的长树裁剪与多选测试（`a_long_tree_builds_only_the_rows_near_view`、`the_keyboard_reaches_rows_that_were_not_built`、`multi_select_*`），在 `tree.lx` 补齐虚拟化窗口与多选状态：

- **虚拟化窗口**：新增 `TreeWindow { start, end, total, offset_y }`；`TreeState::row_window(scroll_y, viewport_h, row_h, overscan)` 按滚动偏移与视口高度计算需要构建的行区间（首尾各扩 `overscan` 行、夹在 `0..total`），`visible_rows(...)` 只返回窗口内行，`row_count()` 返回展开后的完整行数；
- **虚拟化 widget**：新增 `virtual_tree(state, scroll_y, viewport_h, row_h, overscan)`，只把窗口内行构建为 `Widget::tree_item_label`，上下用 `Widget::spacer` 占位保持总高度；选中/多选行按 `TreeState.picked` 设置 `tree_selected`；
- **键盘与滚动跟随**：`key_home`/`key_end` 跳到首/末行（末行未构建也可达），`scroll_to_row(scroll_y, label, viewport_h, row_h)` 返回把指定行滚入视口的最小偏移（夹在 `0..max_scroll`）；
- **多选**：`TreeState` 新增 `picked`/`anchor` 字段；`click_mod(label, shift, command)` 实现普通单选、Ctrl/Cmd 切换、Shift 从锚点扩选区间；`secondary_click` 在已选区内保留多选、选区外单选；`key_down_extend`/`key_up_extend`/`key_home_extend`/`key_end_extend` 从锚点扩选（可跨越未构建行），普通 `key_down`/`key_up` 收敛为单项；`key_select_all()` 全选可见行并返回是否变化；
- **验证**：新增示例 `packages/lxui/examples/stage8_tree_virtual/`（`tree_virtual=ok`，覆盖 100×100 长树首屏/滚到底只构建 <60 行、`virtual_tree` 布局节点数 <60、End/Home 选中未构建行并滚入视口、Shift+End 跨未构建行多选 39 行、SelectAll 幂等、修饰键点击/Shift+Down/Up/右键保留选区）与 `crates/lx/tests/lxui.rs::stage8_tree_virtual_ports_cpui_tree_virtualization_assertions` 回归；
- 边界：虚拟化以 `tree.lx` 状态机 + `virtual_tree` 构建器提供，尚未把滚动偏移自动接入控件级 `route_tree` 的焦点滚动跟随；树行固定高 24px，不含可变行高。

### 7.139 文本排版平台度量接入与回退口径（平台 kerning 表 / 标点墨迹表 / 字形样式查询）

收口 §7.135/§7.136 遗留的「接入平台字形度量或明确回退口径」：

- **平台 kerning 表**（`font.lx`）：新增 `KernEntry`/`register_kerning(a, b, em)`/`clear_kerning_table`/`kerning_table_len`/`has_platform_kerning`；`kern_between` 优先返回平台注册值（`em * size * scale`，显式 `0` 可禁用该对内置字距），未注册的对回退内置经典成对表（AV/To/Wa 等 `-0.06em`）；
- **平台标点墨迹表**（`font.lx`）：新增 `PunctInkEntry`/`register_punct_ink(c, x0, x1)`（校验 `0 <= x0 < x1 <= 1`）/`clear_punct_ink_table`/`punct_ink_table_len`；`punct_ink` 优先返回平台注册范围，未注册码点回退内置标点类别占位表，`blank_of_ink` 的 ±6% 判定口径不变；
- **平台字形样式查询**（`paint.lx`）：新增 `has_platform_glyph_style(cp, weight, italic)` 暴露 `glyph_cache` 查询；回退口径明确为：未注册时 ASCII 走内置点阵（粗体/斜体可取独立点阵，否则合成加厚/斜切），非 ASCII 走 `paint_missing_glyph` 几何占位块（正体圆角块、斜体斜切、粗体加宽）；
- **验证**：新增示例 `packages/lxui/examples/stage8_font_metrics/`（`font_metrics=ok`，覆盖 kerning 回退/覆盖/显式 0/清空、标点墨迹回退/覆盖/非法范围拒绝/清空、字形样式查询与注册真实粗斜体位图前后像素差、清空缓存恢复占位块）与 `crates/lx/tests/lxui.rs::stage8_font_metrics_ports_platform_metric_hooks_and_fallbacks` 回归；
- 边界：lxui 仍为纯 lx 包，不自行加载系统字体；平台度量与真实字形由上层（如 lxpf/Linc）通过上述注册接口注入，未注入时按回退口径渲染。

### 7.140 IME 组合过滤（组合期间编辑键 / 导航键 / 粘贴 / 剪切 / 全选 / 复制 / 字符输入抑制）

对照 cpui #462 与 `text_input.rs`（`if !ctx.input.preedit.is_empty() { widget_keys.clear(); }`，注释「No key runs while the OS IME has an active composition」），收口 §7.105 遗留的 IME 组合过滤边界：

- **编辑处理**（`dispatch.lx::handle_text_editing`）：进入时计算 `composing = state.preedit.len() > 0`；组合期间按键循环长度置 0（Backspace/Delete/方向键/Home/End/Word/Enter/Space/`Key::Ch` 全部不执行，已提交文本、光标与选区保持不变）；`select_all`/`paste`/`cut`/`copy` 快捷键与 `Event::Paste` 文本同样被抑制；`Event::Char` 与 `Undo`/`Redo` 沿用原有守卫；`Event::Commit` 在事件入队时已清空 `preedit`，提交文本照常插入；
- **焦点键认领**：`claim_editing`/`Key::Ch` 认领保持不变（按键由 IME 消费，不泄漏给应用层）；
- **验证**：`packages/lxui/examples/stage8_text_input_more/` 新增断言 `ime_blocks_editing=true edit_after_cancel=true`（组合期间 Backspace/Delete/Left/Enter/Space/Ch/Paste 与全选/剪切/粘贴/复制快捷键均不改文本、选区与剪贴板；取消组合后 Backspace 正常删除选区），`crates/lx/tests/lxui.rs::stage8_text_input_more_ports_ime_undo_wrap_scroll_assertions` 同步；
- 边界：组合过滤作用于所有文本编辑控件（TextInput/Textarea/NumberInput/Select/Combobox/TimeInput）；自绘画布 `.ime()` 的按键由应用回调自行处理，不在过滤范围。

### 7.141 树虚拟化滚动跟随接入 `route_tree`（键盘导航选中 + 视口滚动跟随）

收口 §7.138 遗留的「滚动偏移未自动接入控件级 `route_tree` 焦点滚动跟随」：

- **树容器上下文**（`control_route.lx`）：新增 `TreeFocusCtx { in_tree, rect, scroll_y, extent_h, changed }`；`route_walk` 遇到 `Content::Tree` 时记录容器矩形、当前 `scroll_y` 与布局 `extent_h`，子节点遍历结束后若滚动有变化则回写 `Tree.scroll_y`（嵌套树保存/恢复上下文）；
- **键盘导航与滚动跟随**（`route_tree`）：Up/Down 移动焦点并同步选中目标行（`tree_selected`），新增 Home/End 跳到首个/末个可见树行；`reveal_tree_row` 按目标行布局矩形与容器视口上下边界计算最小滚动调整，并夹在 `0..max(0, extent_h - rect.height)`；Right/Left/Enter 同样触发当前行滚动跟随；`copy_tree_ids` 同步收集行标签供目标行选中；
- **同帧级联修复**：按键在首个聚焦行处理后即 `claim`，后续行通过 `claimed_keys` 跳过同一按键，避免焦点前移（Down/End）时同帧连续级联到末行；
- **验证**：`packages/lxui/examples/stage8_tree_virtual/` 新增第 8 组断言（20 行树、200px 视口：点击首行后 End 选中 `Row 19` 且 `scroll_y=760`、末行滚入视口；Home 回到 `Row 0` 且 `scroll_y=0`；连续 Down 10 次选中 `Row 10` 且 `scroll_y=328`、目标行可见），`crates/lx/tests/lxui.rs::stage8_tree_virtual_ports_cpui_tree_virtualization_assertions` 回归；
- 边界：`route_tree` 的 Home/End 作用于当前已构建的树行；虚拟化长树跨未构建行的 Home/End 仍由 `TreeState::key_home/key_end` + `scroll_to_row` 状态机路径提供（§7.138）。

### 7.142 分页状态机（页码窗口 / 端点禁用 / 焦点交接 / 简单模式）

对照 cpui `pagination.rs`（4 个集成测试：`a_pick_changes_the_page_once` / `the_ends_disable_and_a_page_past_the_end_shows_as_the_last` / `the_keyboard_stays_on_a_button_as_the_page_changes` / `the_simple_form_shows_the_page_and_the_count`），新增 `packages/lxui/pagination.lx`：

- **页码槽位与窗口**：`PageSlot { Page(usize), Gap }` 与辅助 `slot_is_gap`/`slot_page`；`PaginationState::items()` 按 `slots = siblings*2+5` 生成槽位——页数放得下时全部显示，否则首尾固定、当前页两侧各 `siblings` 页、其余用省略号，窗口在端点处让位（`near_start = current < siblings+3`、`near_end = current+siblings+3 >= pages`），缺口永不表示单页；`pages <= 1` 不显示任何槽位（`visible()` 为 false）；
- **页码与禁用**：`page` 为 0 基、显示为 1 基；`current()` 越界夹到末页（`min(page, pages-1)`）；`prev_disabled()`/`next_disabled()` 在首/末页禁用；`pick(index)` 越界或点当前页不报告变化，`prev()`/`next()` 逐页推进，均累加 `changes`；`set_siblings` 上限 5（对齐 `MAX_SIBLINGS`）、`set_simple`/`set_page`/`set_pages` 供受控绑定；
- **标签**：`label()` 简单模式显示 `"3 / 5"`（1 基页码）；`page_label(index)` 编号模式返回 `"Page 3"`，当前页加 `", current"`；
- **焦点交接**：编号模式 `prev_focus_page()`/`next_focus_page()` 在翻到首/末页后返回应接管焦点的页码（否则 -1）；简单模式 `prev_hands_to_next()`/`next_hands_to_prev()` 在端点把焦点交给另一按钮（对齐 cpui 焦点不留在禁用按钮上的语义）；
- **验证**：新增示例 `packages/lxui/examples/stage8_pagination/`（`pagination=ok`，覆盖选页去重/端点禁用/越界夹末页/窗口槽位与端点让位/焦点交接/简单模式/siblings 上限）与 `crates/lx/tests/lxui.rs::stage8_pagination_ports_cpui_pagination_core_assertions` 回归；
- 边界：本模块为纯状态机（与 `calendar.lx`/`combobox.lx`/`tree.lx` 同层），不依赖 `Widget`/`paint`；`Widget::pagination` 现有容器与 `paint_pagination` 的 `page/total` 文本保持不变，控件级接线留待后续批次。

### 7.143 手风琴状态机（单开 / 多开 / 绑定值 / 方向键标题导航 / 切换动画高度守恒）

对照 cpui `accordion.rs`（6 个集成测试：`opening_a_section_closes_the_open_one` / `with_multiple_each_section_opens_on_its_own` / `the_application_can_keep_and_set_the_open_section` / `arrows_move_between_titles_and_space_opens` / `switching_sections_keeps_what_is_below_still` / `a_click_on_the_arrow_opens_the_section`），新增 `packages/lxui/accordion.lx`：

- **开合模式**：`AccordionState::new(count)` 默认全收起；`with_default_open(index)` 首次展开指定节（多开模式下同步 `expanded[index]`）；`set_multiple()` 切到多开，各节独立开合；单开模式下 `click`/`activate` 打开一节会关掉已开节，点已开节全部收起；
- **应用绑定值**：`bind(value)` 绑定应用持有的展开值（-1 为全部收起），优先于 `default_open` 且多开模式下无效；点击后 `bound_value()` 返回更新后的值；`set_bound(value)` 供应用改写（如关闭全部/打开指定节），变化计入 `changes`；
- **键盘导航**：`focus_title`、`key_up`/`key_down`（端点停住不循环）、`key_home`/`key_end`、`key_activate`（Space/Enter 开合焦点标题）；点击标题与点击末端箭头走同一命中区；
- **展开动画与高度守恒**：每节维护 `turns`（0..1）与 `targets`，`advance(ms)` 按 `motion_ms` 线性推进、`settle()` 立即完成；`height_of(i)` = 标题行高 + 内容区高度 × `turns[i]`，`title_y(i)`/`total_height()` 由各节高度累加——切换分节时一节收起与另一节展开同步进行，等高的内容区使下方标题位置保持不变；`built_indices()` 返回展开中或收起动画未结束的分节（对齐 cpui `revealed` 语义）；
- **验证**：新增示例 `packages/lxui/examples/stage8_accordion/`（`accordion=ok`，覆盖单开互斥/点击收起/多开独立/绑定值优先与写回/方向键与 Space/Enter/切换动画下方标题不动且被切换标题移动/箭头点击）与 `crates/lx/tests/lxui.rs::stage8_accordion_ports_cpui_accordion_core_assertions` 回归；
- 边界：本模块为纯状态机（与 `pagination.lx`/`tree.lx` 同层），不依赖 `Widget`/`paint`；`Content::Accordion` 现有容器与 `paint_data_separators` 横分隔线保持不变，控件级接线与逐帧动画驱动留待后续批次。

### 7.144 单选 / 切换 / 多选组状态机（单选保持 / 切换释放 / 多选有序 / 方向键循环 / 单 Tab 停靠）

对照 cpui `radio_group.rs` 与 `toggle.rs`（11 个集成测试），新增 `packages/lxui/choice_group.lx`：

- **三种模式**：`GroupMode { Radio, Toggle, Multi }`——`Radio`（radio/segmented）点击已选项不报告变化、选新项 `changes++`；`Toggle`（toggle_group）单选但再按已选项释放为未选（`selected = -1`）；`Multi`（multi_toggle_group）切换按下态并用 `order` 记录选择顺序，`pressed_labels()` 按顺序返回；
- **组项与可用性**：`add`/`add_badge` 追加项（标签 + 可选徽标），`disable`/`enable`/`hide`/`show` 控制禁用与隐藏；`usable(i)` 要求未禁用且未隐藏，禁用/隐藏项点击无效；
- **方向键与 Home/End**：`key_right`/`key_left`/`key_up`/`key_down` 在可用项间循环并跳过禁用/隐藏项；`Radio` 模式移动焦点同时选中新项，`Toggle`/`Multi` 模式只移动焦点不按下；`key_home`/`key_end` 到首/末可用项（`Radio` 同时选中）；
- **单 Tab 停靠**：`tab_stop()`/`focus_enter()` 整组只有一个停靠点——`Radio`/`Toggle` 优先已选项（不可用时退到首个可用项），`Multi` 优先首个已按下项，否则首个可用项；`key_activate()` 在焦点项上执行 Space/Enter 激活；
- **受控绑定**：`set_selected`（单选/切换模式）、`set_pressed`（多选模式按给定顺序）供应用改写且不记变化；`selected_index()`/`is_pressed(i)`/`item_label`/`item_badge` 查询；
- **验证**：新增示例 `packages/lxui/examples/stage8_choice_group/`（`choice_group=ok`，覆盖切换按钮点击/Space/Enter 与禁用、单选切换组释放、多选顺序、单选组方向键循环与跳过禁用、单 Tab 停靠、切换组仅移焦点、segmented 隐藏/禁用/徽标）与 `crates/lx/tests/lxui.rs::stage8_choice_group_ports_cpui_radio_and_toggle_assertions` 回归；
- 边界：本模块为纯状态机（与 `pagination.lx`/`accordion.lx` 同层），不依赖 `Widget`/`paint`；`Content::RadioGroup`/`ToggleGroup`/`Segmented` 现有容器与绘制保持不变，控件级接线（焦点环、Tab 序列、无障碍 toggled/description）留待后续批次。

### 7.145 可调整分栏状态机（拖拽把手 / 极限与其余面板留白 / 键盘方向键与 Home/End / 第二面板定尺寸 / 焦点环）

对照 cpui `resizable.rs`（6 个集成测试：`panes_sit_on_either_side_of_the_divider` / `dragging_the_divider_resizes_within_the_limits` / `the_limits_hold_and_leave_room_for_the_second_pane` / `the_keyboard_moves_a_focused_divider` / `the_second_pane_can_be_the_sized_one` / `a_divider_focused_from_the_keyboard_shows_the_focus_ring`），新增 `packages/lxui/resizable.lx`：

- **几何与把手**：`handle_size()` 返回 5（1px 分隔线 + 两侧各 2px 抓取区）；`divider_pos(extent)` 给出分隔线沿轴位置（第一面板定尺寸时等于显示尺寸，第二面板定尺寸时 `extent - 5 - shown`）；`second_pos(extent)` 为分隔线 + 把手厚度；`first_size`/`second_size` 返回两面板沿轴尺寸；
- **极限与其余面板留白**：`limit(extent) = max.min(extent - 5 - min_rest).max(min)`，`min_rest` 未设时同 `min`；`shown(extent)` 把应用持有的 `size` 夹到 `min..limit` 仅用于显示，不写回调用方值；窗口变窄时把手停在极限位置而 `size` 保持不变；
- **拖拽**：`begin_drag(pointer_along, handle_start)` 记录抓取偏移 `grab = pointer_along - handle_start` 并点击聚焦（不显示焦点环）；`drag_to(pointer_along, pane_start, extent)` 还原分隔线 `divider = pointer_along - pane_start - grab`，`sized_second` 时换算为 `extent - 5 - divider`，夹到极限后写回 `size`（仅变化时 `changes++` 并返回 true）；`end_drag()` 后移动指针不再改尺寸；
- **键盘**：`focus_from_keyboard()` 取得焦点并显示焦点环；`key_right`/`key_down` 朝远离定尺寸面板方向移动（第一面板定尺寸 +16，第二面板定尺寸 -16），`key_left`/`key_up` 反向；`key_home` 到 `min`、`key_end` 到 `limit`；
- **验证**：新增示例 `packages/lxui/examples/stage8_resizable/`（`resizable=ok`，覆盖两面板分居分隔线两侧与把手厚度、拖拽跟随指针且松开后忽略移动、拖到极限与窄窗口显示夹值不改调用方值、键盘 Right/Left/Home/End、第二面板定尺寸与 `min_rest` 留白及反向方向键、焦点环仅键盘聚焦显示）与 `crates/lx/tests/lxui.rs::stage8_resizable_ports_cpui_resizable_core_assertions` 回归；
- 边界：本模块为纯状态机（与 `pagination.lx`/`accordion.lx`/`choice_group.lx` 同层），不依赖 `Widget`/`paint`；`Content::Resizable` 现有容器与 `paint_resizable_grip` 保持不变，控件级接线（光标形状、拖拽事件路由、无障碍 Splitter numeric）留待后续批次。

### 7.146 步骤条状态机（已完成 / 当前 / 未到 / 失败态 / 水平与垂直排布 / 无障碍命名）

对照 cpui `steps.rs`（2 个集成测试：`steps_are_a_named_list_that_marks_the_current_step_and_those_done_or_failed` / `steps_go_across_a_row_or_down_a_column`），新增 `packages/lxui/steps.lx`：

- **三态与失败**：`StepState { Done, Current, Upcoming }`（辅助 `state_is_done`/`state_is_current`/`state_is_upcoming`）；第 `index` 步相对 `current` 判定，`current` 超过末步时全部算已完成；`set_failed(index, bool)` 标记失败，失败优先于完成（配色 `StepTone::Danger`、字形 `"cross"`、无障碍名 `"<title>, failed"`）；
- **标记与名称**：`marker_glyph(index)` 返回 `"check"`/`"cross"`/1 基编号；`marker_filled(index)` 失败或已到达为填充、未到为空心；`tone_of(index)` 给配色档（Danger/Accent/Muted）；`name_medium` 仅当前步、`name_muted` 仅未到步；`connector_accent(index)` 水平线看目标步是否未到、垂直线看前一步是否已完成；
- **无障碍**：`list_label()` 为 `"Steps"`、`size_of_set()` 为步数、`position_in_set(index)` 为 0 基位置（越界 -1）；`aria_current(index)` 仅当前步为 true；`a11y_label(index)` 完成为 `"<title>, done"`、当前/未到为原标题、失败为 `"<title>, failed"`；`a11y_description(index)` 返回描述；
- **排布**：`set_vertical()` 切到一列；`item_rect(index, item_w, item_h)` 水平依次向右、垂直依次向下，相邻项间隔 `spacing`；
- **验证**：新增示例 `packages/lxui/examples/stage8_steps/`（`steps=ok`，覆盖命名列表与三态/失败标记、未到步弱化与空心、当前步超过末步、失败优先于完成、水平与垂直排布及连接线强调色）与 `crates/lx/tests/lxui.rs::stage8_steps_ports_cpui_steps_assertions` 回归；
- 边界：本模块为纯状态机（与 `resizable.lx`/`choice_group.lx` 同层），不依赖 `Widget`/`paint`；`Content::Steps` 现有容器与 `paint_steps_guide` 保持不变，控件级接线（图标槽、本地化 done/failed 模板）留待后续批次。

### 7.147 面包屑状态机（链接与当前页 / 激活去重 / 图标前缀 / 导航地标）

对照 cpui `breadcrumb.rs`（2 个集成测试：`a_breadcrumb_is_a_named_landmark_of_links_and_the_current_page` / `an_icon_goes_before_the_text_of_a_part`），新增 `packages/lxui/breadcrumb.lx`：

- **链接与当前页**：`add`/`add_icon` 追加链接项，`current`/`current_icon` 追加当前页（纯文本，不是链接）；`is_link(index)`/`is_current(index)`/`link_count()`/`has_icon(index)`/`is_divided(index)`（首项无分隔箭头）；
- **激活**：`click(index)` 仅链接项报告激活并累加 `activations`、记录 `activated`；当前页点击无效；`focus_enter()` 聚焦首个链接，`focus_next()`/`focus_prev()` 在链接间移动并越过首尾离开（`focus = -1`）；`key_activate()` 激活当前聚焦链接（Enter/Space）；
- **图标前缀宽度**：`part_width(index, text_w)` = 文本宽 + 两侧内边距（`breadcrumb_pad() = 2`）+ 有图标时图标槽（`breadcrumb_icon_width() = 16`）与间距（`breadcrumb_icon_gap() = 4`）；
- **无障碍**：导航地标名 `label()` 为 `"Breadcrumb"`；`aria_current_page(index)` 仅当前页为 true；
- **验证**：新增示例 `packages/lxui/examples/stage8_breadcrumb/`（`breadcrumb=ok`，覆盖命名地标与链接/当前页、Tab 聚焦与 Enter 激活一次、点击链接再激活、当前页不可点、Tab 前进越过末尾与 Shift+Tab 返回、图标加宽项、带图标当前页仍非链接）与 `crates/lx/tests/lxui.rs::stage8_breadcrumb_ports_cpui_breadcrumb_assertions` 回归；
- 边界：本模块为纯状态机（与 `steps.lx`/`resizable.lx` 同层），不依赖 `Widget`/`paint`；`Content::Breadcrumb` 现有容器与 `paint_data_separators` 箭头保持不变，控件级接线（hover 样式、本地化地标名、图标绘制）留待后续批次。

### 7.148 骨架屏状态机（仅有动态效果时脉冲 / 默认一行文本高 / 圆角与全圆角）

对照 cpui `skeleton.rs`（2 个集成测试：`it_pulses_only_with_motion` / `it_is_one_line_of_text_high`），新增 `packages/lxui/skeleton.lx`：

- **脉冲与重绘**：`SkeletonState::new(motion)` 记录主题动态效果开关；`repaint()` 仅在 `motion` 时返回 true（持续请求下一帧）；`strength()` 在动态效果开启时按 `0.75 + 0.25*cos(elapsed*π)` 在 1 与 0.5 间 2 秒往返（`advance(ms)` 推进时间），关闭时恒为 1；`alpha(base)` 按强度缩放基础透明度；余弦用范围归约 + 8 阶泰勒近似，不依赖平台数学库；
- **默认尺寸与圆角**：`line_height` 默认 16（一行正文文本高），`height_for(h)` 在 `h <= 0` 时回退到行高；`radius` 默认 6（控件圆角），`set_rounded_full()` 后 `corner_radius(h)` 取实际高度一半（圆形头像占位）；
- **验证**：新增示例 `packages/lxui/examples/stage8_skeleton/`（`skeleton=ok`，覆盖开启动态效果持续重绘与强度 1→0.5→1 往返、alpha 缩放、关闭时静止不重绘、默认一行高与显式高度、默认圆角与全圆角）与 `crates/lx/tests/lxui.rs::stage8_skeleton_ports_cpui_skeleton_assertions` 回归；
- 边界：本模块为纯状态机（与 `breadcrumb.lx`/`steps.lx` 同层），不依赖 `Widget`/`paint`；`Content::Skeleton` 现有容器与 `paint_skeleton` 保持不变，控件级接线（主题 `motion` 读取与逐帧驱动）留待后续批次。

### 7.149 抽屉状态机（底部滑出 / 拖拽把手 / 阈值关闭 / 取消与 Escape / 遮罩变淡）

对照 cpui `drawer.rs`（集成测试 `a_drawer_closes_when_dragged_far_enough_down`），新增 `packages/lxui/drawer.lx`：

- **常量**：`drawer_width() = 480`、把手 `drawer_handle_w() = 36`/`drawer_handle_h() = 4`、拖拽条 `drawer_grip() = 20`、绝对关闭距离 `drawer_dismiss() = 120`；
- **开关与高度**：`show()` 打开并归零拖拽；`hide()` 应用主动关闭（不记用户 dismissed）；`set_height(content_h, pad)` 记录面板高度（内容 + 拖拽条 + 内边距）；`panel_y(window_h)` 打开时贴底并加当前下移量；
- **拖拽**：`drag_to(pointer_y)` 首次记录抓取偏移 `from = pointer_y - down` 并跟随指针（不小于 0，指针离开保持最后位置）；`release(cancel)` 仅在取消为 false 且下移超过 `threshold() = min(120, height/3)` 时关闭并累加 `dismissed`、置 `dismissed_now`（下一帧 `begin_frame()` 清除），否则弹回原位（无动画时立即归零）；取消的拖拽保持打开；
- **Escape 与遮罩**：`key_escape()` 打开时关闭并计入用户关闭；`scrim_alpha(base)` 随下移量线性变淡到 0；
- **验证**：新增示例 `packages/lxui/examples/stage8_drawer/`（`drawer=ok`，覆盖打开贴底与标题/高度、拖 10px 松手保持打开并弹回、拖 200px 未松手仍显示且遮罩清空、松手关闭计一次、取消的拖拽保持打开、Escape 关闭再计一次、阈值取绝对距离与高度三分之一较小者）与 `crates/lx/tests/lxui.rs::stage8_drawer_ports_cpui_drawer_assertions` 回归；
- 边界：本模块为纯状态机（与 `skeleton.lx`/`breadcrumb.lx` 同层），不依赖 `Widget`/`paint`；`Content::Drawer` 现有容器保持不变，控件级接线（滑入/弹回动画、焦点归还、无障碍 Dialog 命名）留待后续批次。

### 7.150 文件对话框请求/结果状态机（四种请求 / 过滤器与标题 / 按 key 回传 / 取消与不可用）

对照 cpui `file_dialog.rs` 与 `dialog.rs` 集成测试（`a_click_requests_the_dialog_once_and_the_result_comes_back_by_key`），新增 `packages/lxui/file_dialog.lx`：

- **请求类型与构建**：`FileDialogKind { OpenFile, OpenFiles, OpenFolder, SaveFile }`（辅助 `kind_is_open_files`/`kind_is_save`）；`FileDialogRequest::open_file/open_files/open_folder/save_file`，链式 `title`/`directory`/`file_name`/`filter(name, extensions)`；
- **标题**：`resolved_title(linux)` 在 Linux 且未显式设标题时按类型补 `"Open File"`/`"Open Folder"`/`"Save File"`，其余平台或已设标题时返回原值；
- **请求生命周期**：`show(key, request)` 入队（已有在途或待发对话框时忽略，保证一次点击只请求一次）；`end_frame()` 清上一帧回传结果并把待发请求转为在途、`requests++`；
- **结果回传**：`deliver(key, paths)`/`unavailable(key)` 仅在 key 与在途对话框一致时完成（key 不符保持原状）；空路径为取消、非空为选中、系统无法显示为不可用；`outcome_of(key)` 返回 `FileDialogOutcome { Chosen, Cancelled, Unavailable }`（辅助 `outcome_is_chosen`/`outcome_is_cancelled`/`outcome_is_unavailable`）；`has_result(key)`/`result_paths(key)` 仅在本帧选中时返回路径，`end_frame()` 后不再重复回传；
- **验证**：新增示例 `packages/lxui/examples/stage8_file_dialog/`（`file_dialog=ok`，覆盖请求排队与帧末发出、在途忽略新请求、类型/过滤器/Linux 标题、错误 key 拒绝、结果按 key 只回一次、取消与不可用区分且不产生选中结果、显式标题优先与目录保留）与 `crates/lx/tests/lxui.rs::stage8_file_dialog_ports_cpui_file_dialog_assertions` 回归；
- 边界：本模块为纯状态机（与 `drawer.lx`/`skeleton.lx` 同层），不依赖平台文件对话框 FFI；`Content`/`paint` 无对应控件，系统调用接线留待后续批次。

### 7.151 浮动面板状态机（标题栏拖动 / 八把手缩放 / 最小尺寸 / 键盘移动与 Shift 缩放 / 贴边随窗口收缩）

对照 cpui `floating_panel.rs`（3 个集成测试：`the_title_bar_moves_the_panel_inside_the_window` / `the_edges_resize_the_panel_down_to_its_minimum` / `a_panel_at_the_edge_stays_against_it_when_the_window_shrinks`），新增 `packages/lxui/floating_panel.lx`：

- **常量**：`floating_edge() = 4`（边缘抓取区向内深度）、`floating_corner() = 12`（角抓取区沿两边长度）、`floating_width() = 280`（未给宽度时）、最小尺寸 `floating_min_w() = 160`/`floating_min_h() = 96`、窗口边距 `floating_gap() = 4`、方向键步长 `floating_step() = 16`、标题栏高 `floating_title_h() = 32`；
- **把手**：`FloatingHandle { N, S, W, E, Nw, Se, Ne, Sw }` 与 `handle_sx`/`handle_sy`（-1 起始边、1 结束边、0 不缩放该轴）、`handle_name`、`handle_cursor`（`resize-vertical`/`resize-horizontal`/`resize-nwse`/`resize-nesw`）；`handle_at(pointer)` 按 cpui 区域命中（边在角之间、角沿两边各 12px，返回 0..7 或 -1）、`cursor_at(pointer)` 返回光标形状；
- **标题栏拖动**：`press_title(pointer)` 记录抓取偏移 `grab = pointer - at` 并聚焦；`drag_title(pointer)` 按 `pointer - grab` 移动并夹在 `[gap, window - gap - extent]` 内；`release()` 结束拖动/缩放；`click_title()` 仅聚焦；
- **缩放**：`press_handle(handle, pointer)` 记录起始 `(at, size, pointer)`；`drag_handle(pointer)` 结束边 `length = clamp(length + delta, min, max(window - gap - from, min))`，起始边 `start = clamp(from + delta, gap, max(end - min, gap))` 且对边固定；最小尺寸 160x96，被拖到窗口外也不会越界；
- **键盘**：`key_left/right/up/down(shift)` 仅在聚焦时生效；普通方向键按步长移动并夹在窗口内，Shift+方向键按结束边规则缩放尺寸（每步 16px）；
- **窗口变化与关闭**：`set_window(w, h)` 重新夹取位置（贴右边距的面板随窗口缩 1px 左移 1px）；`click_close()` 置 `open = false`、`closed_now = true` 并累加 `closed_count`，`begin_frame()` 清除 `closed_now`；`viewport_y()`/`viewport_h()` 给出标题栏下方的内容视口；
- **验证**：新增示例 `packages/lxui/examples/stage8_floating_panel/`（`floating_panel=ok`，覆盖标题栏拖动 `(40,30)+(100,50)→(140,80)`、视口在标题栏下方、拖到 `(-500,900)` 夹到 `(4,276)`、点 Close 关闭计一次、右下角拖 `(238,148)→(338,198)` 得 `(40,30),(300,170)`、左上角拖到 `(900,900)` 得 `(160,96)` 且 `at=(180,104)`、Shift+Right 宽 176、方向键移动、600 宽贴边 `at=396` 缩到 599 变 395）与 `crates/lx/tests/lxui.rs::stage8_floating_panel_ports_cpui_floating_panel_assertions` 回归；
- 边界：本模块为纯状态机（与 `file_dialog.lx`/`drawer.lx` 同层），不依赖 `Widget`/`paint`；`Content::FloatingPanel` 现有容器与 `floating_panel_title` 保持不变，控件级接线（焦点环绘制、关闭按钮命中、指针捕获）留待后续批次。

### 7.152 头像与头像组状态机（命名 / 尺寸 / 首字母 / 圆形裁切 / 组内重叠与计数）

对照 cpui `avatar.rs`（4 个集成测试：`an_avatar_is_named_and_as_large_as_asked` / `fallback_colors_paint_inside_the_circle_and_do_not_tint_the_photo` / `a_group_overlaps_and_counts_what_it_does_not_show` / `names_show_initials_or_the_given_name`），新增 `packages/lxui/avatar.lx`：

- **常量**：`avatar_overlap_ratio() = 0.25`、`avatar_ring() = 2`、默认直径 `avatar_size() = 32`、小 `avatar_size_small() = 24`、大 `avatar_size_large() = 40`；
- **单个头像**：`AvatarState::new(name)` 默认 32、无障碍角色 `"image"` 且标签为名字；`small()`/`large()`/`set_size(size)`（下限 1）；`set_image(has)` 有照片时 `shows_initials()`/`shows_gradient()` 为 false、不叠加背景/渐变/文字色；`set_bg`/`set_gradient`/`set_text_color`；首字母字号 `text_px() = size * 0.4`；`ring()` 独立为 0、组内为 2，`outer_size()` 含两侧环，`overlap()` 为直径的 25%；
- **圆形裁切**：`crop_side(src_w, src_h) = min(w, h)`、`crop_x`/`crop_y` 取居中偏移（4x2 照片取中间 2x2，左右各裁一列）；
- **首字母规则**：`avatar_initials(name)` 去首尾空白；全为汉字/谚文（0x3400–0x4DBF、0x4E00–0x9FFF、0xF900–0xFAFF、0x20000–0x3134F、0xAC00–0xD7A3）时取末两字（单字取自身）；否则取前两个词的首字符并转 ASCII 大写；
- **头像组**：`AvatarGroupState::new()`（`max = 0` 不限）、`set_max(n)`、`add(name, size)`；`shown_count()` 受上限约束、`rest()`/`has_count()`/`count_label()` 给出 `"+N"`（字号 `count_px() = 直径 * 0.36`）；`item_width() = 直径 + 2*ring`、`spacing() = item_width - overlap`（16px 头像占 20、间距 16）、`item_x(index)`、`total_width()` 含折叠计数项；
- **验证**：新增示例 `packages/lxui/examples/stage8_avatar/`（`avatar=ok`，覆盖默认/大/小/下限尺寸与命名、无照片首字母与渐变/文字色、有照片不叠加与圆形裁切、组内 16px 头像占 20 间距 16、上限 3 折叠 "+2" 与总宽、九组首字母规则）与 `crates/lx/tests/lxui.rs::stage8_avatar_ports_cpui_avatar_assertions` 回归；
- 边界：本模块为纯状态机（与 `floating_panel.lx`/`file_dialog.lx` 同层），不依赖位图/绘制；`Widget::avatar` 与 `dsl::avatar` 现有占位保持不变，控件级接线（圆形位图裁切缓存、渐变绘制、组布局）留待后续批次。

### 7.153 描述列表状态机（Term/Definition 成对无障碍 / 标签列与值列对齐 / 窄面板堆叠 / 键控焦点保持 / 裁剪命中）

对照 cpui `description_list.rs` 与 `layout.rs` 的 `PairLayout::List`（6 个集成测试：`accessibility_exposes_each_term_before_its_definition` / `horizontal_values_align_and_wrap_beside_their_labels` / `long_labels_and_unbroken_values_wrap_in_a_narrow_panel` / `custom_values_get_room_before_the_list_stacks` / `a_nearly_closed_panel_clips_pixels_and_pointer_hits` / `a_keyed_value_keeps_focus_when_an_earlier_item_disappears`），新增 `packages/lxui/description_list.lx`：

- **常量**：`dl_gap_x() = 16`（标签列与值列间距）、`dl_gap_y() = 2`（堆叠时标签与值间距）、`dl_list_gap() = 12`（项间距）、`dl_font_size() = 14`、`dl_char_em() = 0.55`（文本宽估算）、`dl_line_em() = 1.3`（行高）；
- **项**：`add(label, value)` 文本值项、`add_custom(key, label, value_name)` 自定义值项（按钮/链接，保留自身最小宽）；`set_label_width`/`set_value_min` 接受应用实测宽度；`label_of`/`value_of`/`key_of`/`count`；
- **无障碍**：`a11y_role() = "description-list"`、`term_role() = "term"`、`definition_role() = "definition"`；`a11y_children() = 2N`（每项 Term 紧跟 Definition）；`term_label(i)` 给标签文字，`definition_label(i)` 文本值给文本、自定义值给控件名，`definition_is_custom(i)` 区分；
- **横向与堆叠**：`columns_ok()` 按 `label = min(最宽标签, 可用/2, 可用 - 值最小宽) >= 最大标签最小宽（min(标签宽, 1em)）` 判定；`stacked()` 在 `vertical` 或列放不下时为 true；`label_col_w()`/`value_col_w()` 给出统一列宽；`label_x` 恒 0、`value_x` 横向为标签列 + 间距、堆叠为 0；`value_y` 横向同行顶、堆叠在标签下方；
- **换行高度**：`lines_in(text, w)` 按字符数与列宽估算行数（至少 1 行），`label_height`/`value_height`（自定义控件固定一行）/`row_height`/`item_y`/`total_height`；
- **键控焦点与激活**：`focus_next()`/`focus_prev()` 在自定义项间移动；`remove_key(key)` 移除前一项后 `focused_key()` 仍指向同一个键、`focused_name()` 不变；`activate()` 记录 `opened_key`；
- **裁剪命中**：`clip_width(x, w)` 按面板宽度裁剪可见宽；`hits(x)` 面板外不命中；`click_at(x, button_x, button_w)` 仅在面板内且命中控件时激活；
- **验证**：新增示例 `packages/lxui/examples/stage8_description_list/`（`description_list=ok`，覆盖六组断言）与 `crates/lx/tests/lxui.rs::stage8_description_list_ports_cpui_description_list_assertions` 回归；
- 边界：本模块为纯状态机（与 `avatar.lx`/`floating_panel.lx` 同层），文本宽按字符数估算（真实字形度量由 `font.lx` 提供）；`Content`/`paint` 无对应控件，控件级布局接线留待后续批次。

### 7.154 侧边面板状态机（四边停靠 / 8px 边距与 48px 留白 / 滑入偏移 / 遮罩与 Escape 与自身按钮关闭 / 阻止下层点击 / 焦点归还 / 底部留白）

对照 cpui `popup.rs` 的 `sheet_panel`/`Sheet::children`/`modal` 与集成测试 `sheet.rs`（5 个测试：`a_sheet_floats_beside_its_edge` / `escape_the_scrim_and_its_own_button_close_it` / `what_is_under_an_open_sheet_takes_no_clicks` / `a_spacer_pushes_the_buttons_to_the_bottom` / `closing_returns_focus_to_the_button_that_opened_it`），新增 `packages/lxui/sheet.lx`：

- **常量**：`sheet_gap() = 8`（面板与窗口边间距）、`sheet_margin() = 48`（面板最多占窗口对应边长减 48，保证遮罩可点）、`sheet_default_w() = 384`（左/右默认深）、`sheet_default_h() = 320`（上/下默认深）、`sheet_padding() = 20`（内容内边距）、`sheet_gap_inner() = 16`（内容列间距）；
- **停靠与尺寸**：`SheetSide { Left, Right, Top, Bottom }`（默认 Right）；`set_side`/`set_size(size)`（0 表示按边取默认）；`resolved_depth()` 把深度夹到 `max(min(depth, 对应边长 - 48), 0)`；`panel_x/y/w/h()`：600x400 窗口 200 深时 Right `(392, 8, 200, 384)`、Left `(8, 8, 200, 384)`、Top `(8, 8, 584, 200)`、Bottom `(8, 192, 584, 200)`；
- **滑入**：`slide_offset(shown)` 为 `away = 1 - shown` 乘 `深度 + 8`，左/上取负、右/下取正（`shown = 0` 时完全在窗外 208px）；`set_shown(shown)` 夹到 0..1；
- **开关与关闭**：`show(opener)` 打开并完全停靠、记录打开它的控件；`key_escape()`、`click_at(x, y)`（面板外即遮罩上关闭，面板内返回 false 交给内容）、`click_done()` 关闭；关闭置 `open = false`、`shown = 0`、`closed_now = true`、累加 `closed_count` 并 `focus_returned = true`；`begin_frame()` 清 `closed_now`；
- **遮罩与下层**：`blocks_underlying()` 在打开时为 true（下层按钮被遮罩挡住，点同一位置只关面板不重开）；`on_scrim(x, y)`/`inside_panel(x, y)`；
- **无障碍与焦点**：`a11y_role() = "dialog"`、`a11y_label()` 为标题；`focus_target()` 打开时为面板标题、关闭后回到 `opener`；
- **内容底部**：`padding() = 20`、`content_bottom() = panel_y + panel_h - 20`、`bottom_gap() = 20`（spacer 把按钮推到底部，距面板底边 20 < 30）；
- **验证**：新增示例 `packages/lxui/examples/stage8_sheet/`（`sheet=ok`，覆盖四边位置、滑入偏移、Escape/遮罩/自身按钮关闭、面板内点击不关闭、遮罩下点击不穿透不重开、底部留白、关闭后焦点回到 "Open"）与 `crates/lx/tests/lxui.rs::stage8_sheet_ports_cpui_sheet_assertions` 回归；
- 边界：本模块为纯状态机（与 `drawer.lx`/`floating_panel.lx` 同层），不依赖 `Widget`/`paint`；遮罩绘制、面板内容列布局与控件级接线留待后续批次。

### 7.155 下拉菜单状态机（触发器开合 / 按住松开选中 / 选项与 Escape 关闭归还焦点 / 方向键跳过禁用 / 勾选项保持打开 / 高亮滑动动画与变高行）

对照 cpui `menu.rs`（`menu_body`/`menu_scope`/`menu_row`）、`popup.rs`（`DropdownMenu`/`menu_toggle`/`menu_released_on`）、`indicator.rs`（高亮滑动）与集成测试 `dropdown_menu.rs`（9 个测试：`a_click_opens_it_and_a_choice_closes_it` / `a_second_click_or_escape_closes_it` / `arrows_move_between_items_and_enter_chooses` / `a_checked_item_switches_and_leaves_the_menu_open` / `a_disabled_item_cannot_be_chosen` / `letting_go_on_an_item_after_pressing_the_trigger_chooses_it` / `the_highlight_follows_the_focused_item_and_enter_chooses_it_at_once` / `reversing_retargets_the_highlight_from_where_it_is` / `the_highlight_fits_rows_of_different_heights_without_motion`），新增 `packages/lxui/dropdown_menu.lx`：

- **常量**：`menu_min_width() = 192`、`menu_row_h() = 28`（普通行）、`menu_row_desc_h() = 48`（带描述两行）、`menu_motion() = 0.12`、`menu_reveal() = 5/3`、`menu_slide_seconds() = 0.2`（整段滑动时长）、`menu_switch_delay() = 0.3`、`menu_travel_limit() = 0.6`；`menu_ease_out(t) = 1 - (1 - t)^2`（二次缓出，0.5 → 0.75）；
- **选项**：`add(label)` 普通项、`add_description(label, description)` 带描述项、`add_toggled(label, description, on)` 可勾选开关项、`add_checked(label, on)` 选择项；`set_danger(i)`/`set_disabled(i)`；`count`/`label_of`/`description_of`/`toggled_of`（-1/0/1）/`checked_of`/`is_disabled`/`is_danger`；`row_h(i)`（48 或 28）、`row_y(i)`、`row_x`/`row_w`、`panel_h()`；
- **开合**：`press_trigger()` 按住即打开（`held`），`release_trigger()` 松开时若按下前已打开则关闭（点击开合），`click_trigger()` 等价于一次按下+松开；`release_on_item(i)` 按住后移到可用项松开即选中并关闭；`click_item(i)`/`a11y_click(i)` 激活：禁用项无效并保持打开，可勾选项翻转 `toggled` 并保持打开，普通项选中（`last_chosen`/`chosen_count`）并关闭；`key_escape()` 关闭；`dismiss()` 置 `open = false`、清焦点与高亮、`closed_count++`、`focus_returned = true`；
- **键盘**：`key_down()`/`key_up()` 在可用项间循环移动（跳过禁用项，无焦点时 Down 到首个、Up 到末个可用项）；`key_enter()` 立即选中当前焦点项（不等高亮滑到）；`hover_item(i)` 指针悬停让焦点跟随；
- **高亮滑动**：`update_highlight()` 首次直接出现（`highlight_valid`）；换行且 `motion` 开启时从当前显示位置滑向目标行（`hl_from`/`hl_to`/`hl_progress`），`advance(dt)` 按 `dt / 0.2` 推进进度并以缓出插值，`needs_redraw` 标记动画中；反向时以当前显示位置为新起点继续滑；同一行布局移动或无动效时直接落位；`highlight_x/y/w/h`、`highlight_sliding()`；
- **无障碍与焦点**：`a11y_role() = "menu"`、`a11y_label()` 为触发器名；`item_role(i)` 为 `"listboxoption"`/`"menuitemcheckbox"`/`"menuitem"`；`item_supports_focus(i)`、`item_check_mark(i)`（已选或已开）；`focused_name()` 打开时为焦点项名、关闭后为触发器名；
- **验证**：新增示例 `packages/lxui/examples/stage8_dropdown_menu/`（`dropdown_menu=ok`，覆盖九组断言：点击开合与选择关闭归还焦点、二次点击与 Escape、方向键跳过禁用与 Enter 选中、勾选项切换保持打开与无障碍、禁用项不可选、按住松开选中、高亮首次直落与 Enter 立即选中、50ms 中途反向从当前位置继续、无动效变高行落位）与 `crates/lx/tests/lxui.rs::stage8_dropdown_menu_ports_cpui_dropdown_menu_assertions` 回归；
- 边界：本模块为纯状态机（与 `sheet.lx`/`submenu.lx` 同层），不依赖 `Widget`/`paint`；面板锚定翻转、子菜单三角区延时与指针移动高亮（`menu_hover_acts`）留待后续批次。

### 7.156 选择器状态机（长列表虚拟化 / 焦点项越界保留 / 按下松开选中 / 宽度随标签 / 禁用项跳过保留 / 列表无障碍计数）

对照 cpui `select.rs`、`list.rs` 的 `Culled` 与集成测试 `select.rs`（7 个测试：`a_long_select_builds_the_options_near_view_and_its_ends` / `scrolling_a_long_select_builds_the_options_it_reaches` / `a_press_opens_the_select_and_letting_go_on_an_option_chooses_it` / `the_width_follows_the_labels_as_they_change` / `the_focused_option_keeps_its_place_when_scrolled_out_of_view` / `assistive_technology_hears_how_many_options_there_are` / `disabled_choices_are_passed_over_and_kept`），新增 `packages/lxui/select.lx`：

- **常量**：`select_chevron_w() = 10`、`select_chevron_h() = 6`、`select_gap() = 8`、`select_row_h() = 28`、`select_field_h() = 32`、`select_padding() = 12`（spacing * 1.75 * 12/14）、`select_border() = 2`、`select_font() = 14`、`select_char_em() = 0.55`、`select_cull_margin() = 300`；
- **选项**：`add(label)`、`set_label(i, label)`、`set_disabled(i, on)`、`set_selected(i)`（允许选中禁用项，禁用只约束交互）；`count`/`label_of`/`is_disabled`/`selected_label`；
- **宽度**：`field_width()` 固定宽度优先，否则 `最长标签估算宽 + 2*12 + 2*8 + 10 + 2`（标签变化后随之变化）；`set_field(x, y, w)`（w < 0 恢复自动）、`set_view(h)`、`set_window_h(h)`；`list_y() = field_y + 32 + 4`、`list_h()`；
- **开合与选择**：`press_field()` 按住即打开，`release_field()` 松开（按下前已打开则关闭），`click_field()` 开合切换；`release_on_option(i)` 按住后移到可用项松开即选中并关闭；`click_option(i)`/`choose(i)` 选中可用项、记录 `last_changed`/`changed_count` 并关闭；禁用项无效并保持打开；`dismiss()` 清焦点、`closed_count++`、`focus_returned = true`；
- **键盘**：关闭时 `key_down()`/`key_up()` 从当前选中项跳过禁用项切换选择；打开时 `key_down()`/`key_up()` 在列表内移动焦点（首次从首/尾可用项进入，之后循环、跳过禁用项）；`key_enter()` 打开时选中焦点项（即使已滚出视口）、关闭时打开列表；`key_escape()` 关闭并归还焦点；
- **虚拟化**：`scroll_by(dy)` 夹在 `[0, max(0, count*28 - view_h)]`；`cull_top() = scroll - window_h`、`cull_bottom() = scroll + view_h + window_h`；`built(i)` 在裁剪窗口内或为当前选中项、首/尾可用项、焦点项及其前后相邻可用项时为 true；`built_count()`、`built_labels()`、`built_has(label)`；
- **无障碍**：`field_role() = "combobox"`、`field_label()` 为选中项文本、`list_expanded()`、`list_role() = "listbox"`、`option_role() = "listboxoption"`、`list_size() = count`（含未构建行）、`option_position(i) = i`、`option_checked(i)`；
- **验证**：新增示例 `packages/lxui/examples/stage8_select/`（`select=ok`，覆盖七组断言：1000 项只构建 <60 且含 0/1/500/999、Up 从首项回绕到 999；滚动 5600px 后含 Option 210 且 <60；按住打开松开 Option 3 选中；标签变长后字段宽增 >50；焦点项滚出视口仍保持且 Enter 选中；列表总数 1000 与位置 500；禁用项跳过、可保留、点击无效）与 `crates/lx/tests/lxui.rs::stage8_select_ports_cpui_select_assertions` 回归；
- 边界：本模块为纯状态机（与 `combobox.lx`/`dropdown_menu.lx` 同层），不依赖 `Widget`/`paint`；`tabs`/`multi_combobox` 的禁用项行为分别由 `choice_group.lx`/`combobox.lx` 覆盖，弹出锚定翻转与真实字形测量留待后续批次。

### 7.157 粘性滚动状态机（粘性起始在末尾 / 跟随新增内容 / 滚离停止跟随 / 滚回或 scroll_to_end 恢复 / 不足一像素逐帧滚离 / 内容不足一屏视为在末尾 / 横向同轴 / 请求幂等不重绘）

对照 cpui `context.rs` 的 `ScrollState`（`offset`/`laid`/`detached`/`seen`/`at_end`）与布局结算逻辑（`to_end`/`moved_away`/`moved_toward`/`END_SLACK`）及集成测试 `stick_to_end.rs`（9 个测试：`a_sticky_area_starts_at_its_end_and_follows_new_lines_in_the_same_frame` / `scrolling_away_stops_following_and_scrolling_back_follows_again` / `an_area_that_does_not_stick_keeps_its_place` / `scroll_to_end_reaches_lines_added_in_the_same_frame` / `content_that_fits_is_at_its_end` / `a_sticky_list_builds_and_shows_its_last_rows` / `a_horizontal_area_sticks_to_its_right_end` / `scrolling_away_by_less_than_a_pixel_a_frame_stops_following` / `the_offset_reads_how_far_an_area_is_scrolled_and_sets_it_in_the_same_frame`），新增 `packages/lxui/stick_to_end.lx`：

- **常量**：`end_slack() = 1.0`（偏移在 `max - 1` 以内视为在末尾）；
- **状态**：`new_stick_to_end_state(sticky)` 新建；字段含 `offset`/`viewport`/`extent`/`laid`/`detached`/`seen` 及本帧请求（`asked`/`asked_offset`/`end_requested`）；`set_sticky(on)`、`is_sticky()`；`offset()`/`viewport()`/`extent()`/`laid()`/`is_detached()`/`seen()`/`max_offset()`/`overflows()`；
- **请求**：`set_offset(v)` 请求偏移（负值按 0 处理）并清除滚到末尾请求；`scroll_to_end()` 请求滚到末尾并清除偏移请求；`wheel(dy)` 在当前偏移上累加 `dy`（正数朝末尾）；请求在下次 `layout` 结算，同帧生效；
- **布局结算**：`layout(viewport, extent)` 先按旧状态算 `at_end()`（`!detached && !backed_up && offset >= max - 1`，未布局视为在末尾），再算 `moved_away = !first && wanted < laid`、`moved_toward = !first && wanted > laid`；`to_end = end_requested || (sticky && !moved_away && was_at_end)`；有偏移请求取 `min(asked, max)`，否则 `to_end` 取 `max`、其余夹在 `[0, max]`；`detached` 在 `to_end || offset >= max` 时清 false，`moved_away` 时置 true，`moved_toward && offset >= max - 1` 时清 false，否则保持；`laid` 更新为本次偏移、`seen++`、清本帧请求；
- **重绘**：`needs_repaint()` 在偏移或脱离状态变化、或尺寸变化且可滚动/曾溢出时为 true；已在末尾时重复 `scroll_to_end`/`set_offset` 不触发重绘；
- **验证**：新增示例 `packages/lxui/examples/stage8_stick_to_end/`（`stick_to_end=ok`，覆盖九组断言：粘性起始在末尾并跟随 21/30/31 行、滚离停止跟随与滚回恢复、非粘保持原位、scroll_to_end 到达同帧新增行且重复请求不重绘且粘性恢复跟随、内容不足一屏在末尾、粘性长列表 10000/10050/10060 行、横向粘在右端、每帧 -0.5 滚离停止跟随与滚回恢复、偏移读取与设置同帧生效及超末尾夹紧）与 `crates/lx/tests/lxui.rs::stage8_stick_to_end_ports_cpui_stick_to_end_assertions` 回归；
- 边界：本模块为纯状态机（与 `select.lx` 同层），不依赖 `Widget`/`paint`；虚拟列表按行高滚动跟随（`ListRows`/`follow`）已做；惯性甩动与吸附（`inertia`/`snap_start`）、滚动条显隐与留白（`Scrollbar`/`scrollbar_gutter`）已由 §7.163 `scrollbars.lx` 覆盖。

### 7.158 模态焦点状态机（打开提名一次 / 默认按钮与 Tab 循环 / 遮罩与内边距点击保持焦点 / Enter 确认与取消区分 / 嵌套对话框逐层归还 / 关闭后显式 focus 生效 / 背景 autofocus 等待模态关闭 / 无障碍树保留）

对照 cpui 集成测试 `modal_focus.rs`（6 个测试：`presses_on_an_alert_dialogs_blank_space_keep_its_button_focused` / `a_dialog_inside_an_accordion_or_a_table_stays_in_the_access_tree` / `focus_requested_right_after_closing_a_dialog` / `nested_dialogs_return_focus` / `a_background_autofocus_request_waits_for_the_modal_to_close` / `a_dialog_nominates_focus_once_per_opening`），新增 `packages/lxui/modal_focus.lx`：

- **控件与对话框**：`new_modal_focus_state()` 新建；`add_control(name, dialog)` 注册可聚焦控件（`dialog` 为空串表示背景）并返回下标；`set_disabled`/`set_autofocus`/`set_role`（`"confirm"`/`"cancel"`/`"close"`/空）/`set_text_input`；`open_dialog(key, opener_name)` 压栈并记录打开者；`focus_on_open(name)`/`set_default_focus(name)` 设置最上层对话框的提名目标与默认按钮；`reopen(key, opener_name)` 同帧关闭再打开并保留提名目标；
- **提名**：`layout()` 对每个未提名的对话框提名一次——`focus_on_open` 优先，其次默认按钮，其次首个可用控件；目标禁用或不在该对话框内时焦点置无且不重试（启用后也不补）；无模态时落地背景 autofocus（首个可用背景 autofocus 控件）；`nominated_count` 记录提名次数；
- **焦点移动**：`tab()`/`shift_tab()` 在当前作用域（有模态时为最上层对话框，否则背景）内循环跳过禁用项；`focus(name)` 显式请求仅在目标属于当前作用域且可用时生效；`click_background()` 在模态打开时返回 true 且不改变焦点；
- **关闭与归还**：`close_dialog(key)` 弹出对话框并归还焦点给打开者（记录 `focus_returned`、`closed_count++`），随后落地待处理的背景 autofocus；`escape()` 关闭最上层并 `dismissed++`；`confirm()` 关闭最上层并 `confirmed++`（应用答案，不计入 dismissed）；`press_enter()` 按焦点控件角色触发确认/取消并返回控件名；
- **无障碍**：`in_access_tree(name)` 对背景与已打开对话框内的控件返回 true（嵌套布局中的对话框仍保留）；`a11y_dialog_count()` 为打开对话框数；
- **验证**：新增示例 `packages/lxui/examples/stage8_modal_focus/`（`modal_focus=ok`，覆盖六组断言：警告对话框默认按钮与 Tab 循环、遮罩点击保持焦点、Enter 取消/确认区分与焦点归还；嵌套布局对话框无障碍树；关闭后显式 focus；嵌套对话框逐层归还；背景 autofocus 等待模态关闭；每次打开只提名一次、显式覆盖、禁用与越界提名不重试）与 `crates/lx/tests/lxui.rs::stage8_modal_focus_ports_cpui_modal_focus_assertions` 回归；
- 边界：本模块为纯状态机（与 `sheet.lx`/`file_dialog.lx` 同层），不依赖 `Widget`/`paint`；对话框绘制、遮罩层与滚动视口可见性（`focus_on_open` 滚动跟随）留待后续批次。

### 7.159 数字输入状态机（步进按钮三种位置 / 按住重复 400ms 后每 80ms / 移开不补步 / 松开停止 / 触摸取消不步进抬起步进一次 / 两端禁用 / 方向键止于边界 / 内容宽度估算 / 无按钮仍可键盘步进）

对照 cpui `number.rs`（`REPEAT_AFTER = 400ms`、`REPEAT_EVERY = 80ms`、`stepper_steps`、`Steppers::{Start,End,Around,None}`、`widest().min(font * 6.0)`）与集成测试 `number.rs`（7 个测试：`the_buttons_sit_where_asked` / `a_button_before_the_field_steps_it` / `holding_a_button_steps_at_once_then_again_and_again_until_let_go` / `a_button_is_disabled_at_the_end_it_steps_toward` / `arrow_keys_still_stop_at_the_ends` / `a_field_in_a_row_sized_to_its_content_fits_its_values` / `a_number_input_without_steppers_keeps_typing_and_arrow_stepping`），新增 `packages/lxui/number_input.lx`：

- **常量**：`number_repeat_after() = 0.4`、`number_repeat_every() = 0.08`、`number_button_w() = 32`、`number_gap() = 4`、`number_padding() = 12`、`number_font() = 14`、`number_char_em() = 0.55`；
- **配置**：`new_number_input_state(value, lo, hi)` 初值夹在范围内；`set_step(s)`（非正值忽略）、`set_decimals(d)`、`set_steppers(StepperPlace)`（`Start`/`End`/`Around`/`None`）、`set_width(w)`（固定宽度）、`set_touch(on)`、`set_value(v)`；`value()`/`text()`/`is_touch()`/`has_steppers()`/`is_held()`；
- **布局**：`field_width()` 固定宽度优先，否则 `widest() + 2*12`，`widest()` 取 `min(最宽取值字符数 * 14 * 0.55, 14 * 6)`；`button_w()`；`minus_x()`/`field_x()`/`plus_x()` 按位置给出左边缘（无按钮为 -1）；
- **步进**：`click_minus()`/`click_plus()` 直接点击（端点禁用时无效）；`press_minus(t)`/`press_plus(t)` 按下即步进并置 `hold_next = t + 0.4`（触摸只记录按住）；`advance(dt)` 累计时间，按住且指针在按钮上时在每个到点（间隔 0.08）步进，返回步进次数；`move_off()` 停止重复且不补步，`move_on()` 若已到点只步进一次并重置节拍；`release()` 停止按住（触摸在按钮上抬起时步进一次）；`cancel()` 触摸取消不改变值；
- **禁用与键盘**：`minus_disabled() = value <= min`、`plus_disabled() = value >= max`；`focus()`/`blur()`/`is_focused()`；`key_up()`/`key_down()` 仅在聚焦时步进并夹在范围内；
- **无障碍**：`a11y_role() = "spinbutton"`、`a11y_value()` 为当前文本；
- **验证**：新增示例 `packages/lxui/examples/stage8_number_input/`（`number_input=ok`，覆盖七组断言：三种按钮位置、字段前按钮步进与文本即时刷新、按住重复/移开不补步/移回单步/松开停止/触摸取消与抬起、两端禁用、方向键止于边界、内容宽度估算、无按钮仍可键盘步进与 spinbutton 语义）与 `crates/lx/tests/lxui.rs::stage8_number_input_ports_cpui_number_assertions` 回归；
- 边界：本模块为纯状态机（与 `select.lx` 同层），以整数取值建模，小数位仅影响文本格式与宽度估算；半输入文本解析、`interpolate` 滑块映射与真实控件绘制留待后续批次。

### 7.160 颜色选择器状态机（hex 3/6/8 位解析与大写格式化 / HSV 往返 / 面板开合与 Escape 不改色 / 区域点击与方向键 1% 与 Shift 10% / Hue 0..360 / 可选 Opacity 0..100 / 预设按钮与 Tab 顺序 / changed 仅变色时置真）

对照 cpui `ui/color_picker.rs`（`AREA = (224, 140)`、`BAR = 10`、`KNOB = 8`、`SWATCH = 20`、`FLOAT_GAP = 4`、`Hsv::of`/`hsv()`/`key()`、`Hex` 大写 `#RRGGBB` 与带透明度的 `#RRGGBBAA`、`parse` 支持 3/6/8 位）与集成测试 `color_picker.rs`（7 个测试：`opening_changes_nothing` / `a_hex_code_typed_into_the_field_sets_the_color` / `a_press_in_the_area_sets_saturation_and_brightness` / `escape_closes_the_panel` / `the_area_and_the_hue_bar_are_sliders_moved_by_arrows` / `a_preset_is_a_button_chosen_with_the_keyboard` / `the_opacity_bar_steps_by_a_percent`；单元测试 `colors_survive_the_trip_through_hue_saturation_and_brightness` 与 `hex_codes_are_read_in_three_six_and_eight_digits`），新增 `packages/lxui/color_picker.lx`：

- **常量与纯函数**：`color_picker_float_gap() = 4`、`color_picker_panel_pad() = 13`、`color_picker_area_w() = 224`、`color_picker_area_h() = 140`、`color_picker_bar() = 10`、`color_picker_knob() = 8`、`color_picker_swatch() = 20`；`Rgba`/`Hsv`/`ParsedHex` 拷贝结构；`color_byte(c)`、`rgb_key(r,g,b)`、`hsv_to_rgb(h,s,v)`、`rgb_to_hsv(r,g,b)`、`format_hex_rgb`/`format_hex_rgba`（大写）、`parse_hex(text)`（`RGB`/`RRGGBB`/`RRGGBBAA`，可带 `#` 与空白，8 位才带透明度，非法返回 `None`）；
- **状态与配置**：`new_color_picker_state(rgb)` 初始不透明且 HSV 由颜色算出；`set_alpha(on)` 启用透明度条与 8 位按钮 hex；`add_preset(rgb)`/`preset_count()`/`preset_color(i)`/`preset_name(i)`；`set_color(rgb)`/`set_color_rgba(r,g,b,a)` 外部改色并重置 HSV（非输入中时刷新输入框）；`color_key()`/`rgba()`/`alpha_value()`/`hex_code()`；
- **开合与变化计数**：`open_panel()`/`close_panel()`/`click_button()`/`escape()`/`is_open()`；打开与 Escape 都不改色且 `changed()` 为 false；`changed()` 仅在选中且颜色（含透明度字节）真的变化时为 true，`changes()` 累计变化次数；
- **区域与滑块**：`panel_x() = 13`、`panel_y() = 17`；`click_area(x, y, w, h)` 取 `s = clamp(x/w)`、`v = clamp(1 - y/h)`；`click_hue(at, w)` 取 `at/w * 360`；`click_opacity(at, w)` 取 `at/w`；`area_value()` 形如 `"84%, 92%"`，`saturation_percent()`/`brightness_percent()` 四舍五入；`hue_value()`/`hue_max() = 360`、`opacity_value()`/`opacity_max() = 100`；
- **焦点与键盘**：Tab 顺序为区域 → 色相 →（启用透明度时）透明度 → hex 输入框 → 预设按钮，`tab()`/`shift_tab()` 循环，`focus(name)` 显式聚焦，`focused()`/`focus_index()`/`focus_slot_count()`；`press_key(key, shift)` 处理 Escape、Tab、Space/Enter（激活焦点预设）、方向键（区域 1%/Shift 10%，色相条 1 度/Shift 10 度，透明度条 1%/Shift 10%，色相条与透明度条 Down/Up 同 Left/Right）与 Home/End（色相条 0/360、透明度条 0/1）；
- **hex 输入与预设**：`type_hex(text)` 聚焦输入框、保留半截文本，能解析就立即改色并规范化为大写；`hex_text()`/`is_typing_hex()`；`select_preset(i)` 或焦点预设上 Space/Enter 选中（启用透明度时预设不透明）；`focused_preset()`；
- **无障碍**：`button_role() = "ComboBox"`；`focused_role()` 为 `Slider`（区域/色相/透明度）、`TextInput`（hex）、`Button`（预设）或空；`focused_label()` 为 `"Saturation and brightness"`/`"Hue"`/`"Opacity"`/输入框文本/预设 hex；`focused_value()` 为区域 `"s%, v%"`、色相整数度、透明度整数百分比、输入框文本；
- **验证**：新增示例 `packages/lxui/examples/stage8_color_picker/`（`color_picker=ok`，覆盖八组断言：打开不改色、输入 hex 改色与半截文本保留、区域左上角近白、Escape 关闭不改色、区域与色相条方向键/Shift/Home/End、预设 Tab 与 Space、透明度条 1% 步进与 Home、外部改色重置 HSV 与 HSV 往返及 3/6/8 位解析）与 `crates/lx/tests/lxui.rs::stage8_color_picker_ports_cpui_color_picker_assertions` 回归；
- 边界：本模块为纯状态机（与 `number_input.lx` 同层），不依赖 `Widget`/`paint`；面板绘制、圆角裁切与色块预览、浮层动画与真实指针拖拽留待后续批次。

### 7.161 表格选择与列宽状态机（点击单选 / Command 切换 / Shift 从锚点扩展 / 键盘移动与扩展 / SelectAll 幂等 / 行消失清理 / 次要点击保留 / 拖出源 / 列宽拖拽与最小 40 / 双击恢复 / 键盘 16px 与 Enter / 绑定宽度 -1 / Splitter 无障碍）

对照 cpui 集成测试 `table_selection.rs`（11 个测试：`clicks_select_one_row_toggle_with_command_and_extend_with_shift` / `a_row_is_a_drag_out_source_and_the_table_keeps_its_clicks` / `the_keyboard_moves_extends_and_selects_all` / `rows_that_are_gone_leave_the_selection` / `a_secondary_click_keeps_a_selection_it_lands_on` / `dragging_a_header_edge_resizes_the_column` / `column_widths_can_be_bound_to_the_application` / `a_column_after_a_filling_one_narrows_as_far_as_the_pointer_moves` / `columns_wider_than_the_table_scroll_across_with_their_headers` / `without_a_selection_keys_start_from_the_end_they_point_to` / `the_keyboard_resizes_a_column_from_its_edge`），新增 `packages/lxui/table_selection.lx`：

- **常量**：`table_min_column_w() = 40`、`table_max_column_w() = 2000`、`table_resize_step() = 16`、`table_border_pad() = 13`（边框 1 + 内边距 12）、`table_gap() = 12`、`table_handle_w() = 7`、`table_handle_half() = 6.5`、`table_drag_threshold() = 6`；
- **行选择**：`new_table_selection_state(rows)`；`click_row(row, command, shift)`——普通点击只选该行、Command 切换并移动锚点、Shift 从锚点扩展到目标（锚点不存在时只选目标并重设锚点）；`secondary_click_row(row)` 落在已选行上保持选择、否则只选该行；`set_rows(n)` 清理越界选中与锚点并计一次变化；`clear_selection()`；`picked_rows()`/`picked_count()`/`is_selected(row)`/`anchor()`/`active_row()`/`changes()`/`changed()`；
- **键盘**：`key(key, shift)` 处理 Down/Up/Home/End/PageDown/PageUp（无选中时朝末尾的键从首行开始、朝开头的键从末行开始；有选中时按 `set_page_size` 翻页）与 SelectAll（重复不报告变化）；Shift 从锚点扩展；`activate()` 在无选中时返回 -1；
- **行拖出**：`press_row(row)`/`move_row(dx)`/`release_row()`——水平拖动超过阈值成为拖出源（`is_dragging_out()`、`drag_out_files() = 1`、`drag_out_label() = "1 file"`），松开不算点击；未过阈值松开按普通点击选中；
- **列宽**：`add_column(name, declared_w, resizable)`；`column_width(i)` 取绑定宽（≥0）否则声明宽；`set_bound_width(i, w)`（负值恢复声明宽）；`column_x(i) = 13 + Σ(前序列宽 + 12)`；`handle_x(i) = column_x(i) + 列宽 + 6.5`；`content_width() = Σ列宽 + 12*(n-1) + 24`、`scroll_extent(viewport)` 取内容宽与视口宽较大者；
- **拖拽与键盘调宽**：`press_handle(i, x)` 开始拖拽（按下本身不记录宽度）、`move_handle(x)` 宽度跟随指针并夹在 `[40, 2000]`、`release_handle()`、`double_click_handle(i)` 恢复声明宽；`resize_key(i, key)` Left/Right 步进 16px、Enter 恢复；`is_resizing()`/`resizing_column()`；
- **无障碍**：`splitter_value(i)`/`splitter_min()`/`splitter_max()`/`splitter_label(i)`/`splitter_role() = "Splitter"`；
- **验证**：新增示例 `packages/lxui/examples/stage8_table_selection/`（`table_selection=ok`，覆盖十一组断言：点击/Command/Shift 与 selected 状态、行拖出源、键盘移动与 Shift 与 SelectAll 幂等、行消失清理与 Enter 不激活、次要点击、拖拽表头与最小宽与双击恢复、列宽绑定与外部写入、填充列之后的列收窄、内容宽与横向滚动范围、无选中按键起始端、键盘调宽与 Splitter 语义）与 `crates/lx/tests/lxui.rs::stage8_table_selection_ports_cpui_table_selection_assertions` 回归；
- 边界：本模块为纯状态机（与 `select.lx` 同层），不依赖 `Widget`/`paint`；表头/行绘制、横向滚动条与真实指针事件、填充列宽分配与列排序/过滤留待后续批次。

### 7.162 焦点归还与展开动画状态机（弹出层归还触发器 / 触发器移除清空 / Escape 只关最上层 / 遮罩关闭 / Reveal 淡出惰性 / 淡出中重开续进度 / 隐藏后不构建 / 无动效立即关闭 / 内部归还外部保留）

对照 cpui 集成测试 `focus_return.rs`（8 个测试：`escape_from_a_select_list_entered_with_the_arrows_returns_to_the_select` / `escape_from_a_popover_returns_to_its_trigger` / `a_dialog_returns_focus_to_its_trigger_however_it_closes` / `a_dialog_whose_trigger_is_gone_leaves_focus_alone` / `an_alert_dialog_and_a_drawer_return_focus_to_their_triggers` / `a_reveal_closes_inert_while_drawn_and_resumes_from_its_progress` / `a_reveal_restores_focus_inside_and_preserves_it_outside` / `a_reveal_without_motion_closes_at_once`），新增 `packages/lxui/focus_return.lx`：

- **常量**：`reveal_duration() = 0.15`（秒）；
- **焦点归还栈**：`new_focus_return_state()`；`add_control(name, layer_key)`（空串为背景）与 `remove_control(name)`（触发器被拿掉，若正聚焦则清空）；`has_control(name)`、`layer_of(name)`；`focus(name)`/`focused()`；`open_layer(key, opener, restore)`、`is_open(key)`、`layer_count()`、`top_key()`；`close_layer(key)` 弹出该层及其上嵌套层，焦点在被关层内时按 `restore` 且触发器仍在则归还触发器、否则清空，焦点在外部则保留；`escape()` 只关最上层；`click_scrim()` 同样关闭并归还；
- **展开区域**：`new_reveal_state(motion)`；`set_trigger(name)`/`remove_trigger()`、`add_outside(name)`、`add_inside(name)`、`set_restore(on)`；`set_open(open)` 关闭时处理内部焦点（`restore` 且触发器存在归还触发器，否则清空；外部焦点保留；无动效立即把进度置 0/1）；`advance(dt)` 有动效时按比例逼近目标（淡出中重开从当前进度继续，单步 ≥ 时长直接到位）；`frame()` 绘制时 `builds++`，`settle()` 推进到结束并构建一帧；`shown()` 完全隐藏返回 `None`；`is_drawn()`/`is_inert()`（绘制中且已关闭）；`builds()`/`clicks()`；
- **惰性与可达性**：`focus(name)`/`click(name)`/`a11y_click(name)` 对内部控件在关闭时（含淡出惰性）一律不可达，`click` 仅打开时计数内部点击；`tab()` 在触发器 → 外部控件 →（打开时）内部控件间循环，惰性时跳过内部；
- **验证**：新增示例 `packages/lxui/examples/stage8_focus_return/`（`focus_return=ok`，覆盖八组断言：选择列表 Escape 归还、弹出框归还、对话框 Escape/按钮/遮罩三种关闭归还、触发器移除后清空、警告框与抽屉归还、嵌套弹出层逐层关闭、展开淡出惰性与续进度与隐藏不构建、还原焦点规则与无动效立即关闭）与 `crates/lx/tests/lxui.rs::stage8_focus_return_ports_cpui_focus_return_assertions` 回归；
- 边界：本模块为纯状态机（与 `modal_focus.lx` 同层），不依赖 `Widget`/`paint`；淡出绘制、透明度与真实动画曲线、无障碍树节点移除留待后续批次。

### 7.163 滚动条显隐与吸附状态机（Hover 悬停显示并保留 1s / Scroll 滚动后保留 0.9s 与贴边显示 / Auto 溢出常显 / Never 不显示但滚轮仍滚 / gutter 预留 14px / 贴边报告变化与按下抓取 / 吸附延迟 0.3s 对齐行 / 代码设置偏移不吸附 / 触摸甩动单调前进并落到行上 / 换行区域偏移与视口裁剪及隐藏后 None）

对照 cpui 集成测试 `scrollbars.rs`（3 个测试：`scrollbars_show_as_asked_and_a_gutter_keeps_the_far_edge_clear` / `snapping_areas_and_lists_rest_on_a_row_after_scrolling_and_a_fling_lands_on_one` / `an_area_that_wraps_its_rows_scrolls_down`），新增 `packages/lxui/scrollbars.lx`：

- **常量**：`scrollbar_hover_hold() = 1.0`、`scrollbar_scroll_hold() = 0.9`、`scrollbar_edge() = 12`、`scrollbar_width() = 14`、`scrollbar_snap_delay() = 0.3`、`scrollbar_fling_friction() = 0.95`、`scrollbar_fling_stop() = 20`；
- **模式与配置**：`ScrollbarMode::{Hover, Scroll, Auto, Never}`；`new_scrollbar_state(mode, viewport_w, viewport_h, content_h)`；`set_gutter(on)`/`has_gutter()`/`content_width()`（gutter 时 `viewport_w - 14`）；`set_snapping(on)`/`snaps()`/`set_row_height(h)`；
- **显隐与抓取**：`pointer_move(x, y)`/`pointer_leave()`/`pointer_over()`/`at_edge()`；`is_shown()`——Hover 在区域内或进入后 1 秒内显示；Scroll 贴边或滚动后 0.9 秒内显示；Auto 内容高于视口常显；Never 从不显示；`hover_changed()`/`clear_hover_changed()` 在贴边/离开变化时置真；`press(x, y)` 仅在显示中且落在右侧 14px 条上返回 true 并置 `is_dragging()`，`release()` 松开；
- **滚动与吸附**：`scroll_event(dy, dt, touch)` 更新偏移（不小于 0）、刷新滚动显示期限、记录触摸速度并安排吸附；`set_offset(v)` 由代码设置偏移并取消吸附与甩动；`release_touch()` 有正速度即开始惯性；`advance(dt)` 推进惯性（每帧衰减 0.95，低于 20px/s 停止）并在停止 0.3 秒后吸附——普通滚动四舍五入到最近行，甩动向上取整到下一行（绝不后退）；`offset()`/`is_flinging()`；
- **滚动区域**：`ScrollAreaState`/`Viewport`；`new_scroll_area_state(w, h)`；`set_offset(v)`/`offset()`；`set_window(w, h)`/`resize(w, h)` 使视口按窗口裁剪而 frame 不变；`frame_w()`/`frame_h()`；`content_y(base)` 给出内容与 overlay 滚动后的位置；`hide()`/`is_present()`；`viewport()` 在区域消失后返回 `None`；
- **验证**：新增示例 `packages/lxui/examples/stage8_scrollbars/`（`scrollbars=ok`，覆盖六组断言：Hover 悬停与离开保留、Scroll 滚动保留与贴边变化与抓取、Auto 常显与 Never 不抓取但滚轮滚动及视口裁剪、gutter 预留与显隐不移动、吸附等待与代码偏移保持与甩动单调落到行上、换行区域偏移与 overlay 跟随及隐藏后 None）与 `crates/lx/tests/lxui.rs::stage8_scrollbars_ports_cpui_scrollbars_assertions` 回归；
- 边界：本模块为纯状态机（与 `stick_to_end.lx` 同层），不依赖 `Widget`/`paint`；滚动条绘制、滑块拖拽位置映射、平台滚轮/触控板事件与真实布局换行留待后续批次。

### 7.164 文本光标闪烁与失焦按键状态机（聚焦即显示 / 0.53s 亮暗交替且不逐帧重绘 / 输入与移动重启半周期 / IME 组合持续显示 / 窗口失焦隐藏 / 焦点恢复立即显示 / 失焦清空按键并结束拖动 / 恢复后移动不再拖动）

对照 cpui 集成测试 `caret.rs`（5 个测试：`the_caret_shows_and_hides_in_turn_while_focus_stays` / `typing_and_moving_the_caret_show_it_at_once` / `an_input_method_shows_the_caret_through_a_composition_and_after_it` / `a_window_that_loses_focus_shows_no_caret` / `a_window_that_loses_focus_keeps_no_press_or_drag`），新增 `packages/lxui/caret.lx`：

- **常量**：`caret_blink() = 0.53`（秒，亮/暗半周期）；
- **光标状态**：`new_caret_state()`；`focus()` 立即显示并从亮半周期开始、`blur()` 隐藏；`set_window_focused(on)` 失焦隐藏且不闪烁、恢复时若输入仍聚焦立即显示；`compose(active)` 组合期间持续显示、结束时立即显示并重启亮半周期；`touch()` 输入字符或移动光标立即显示并重启亮半周期；`advance(dt)` 推进时间并返回显隐是否变化（组合中或失焦时不变）；`is_shown()`/`is_composing()`/`is_focused()`/`window_focused()`；`needs_repaint()` 恒为 false（闪烁按截止时间跳变，不逐帧请求重绘）；
- **按键与选区**：`new_input_press_state()`；`press(at)` 置按下/按下中/拖动并设选区起点与末端；`move_to(at)` 仅拖动中更新选区末端；`release(at)` 结束拖动并置抬起；`window_blur()` 清空按下/按下中/抬起并结束拖动（选区保留）；`is_down()`/`was_pressed()`/`was_released()`/`is_dragging()`/`anchor()`/`caret()`/`has_selection()`；
- **验证**：新增示例 `packages/lxui/examples/stage8_caret/`（`caret=ok`，覆盖五组断言：聚焦亮暗交替与不逐帧重绘、输入与移动重启半周期、IME 组合持续显示与结束后闪烁、窗口失焦隐藏与恢复立即显示、失焦清空按键并结束拖动且恢复后移动不改变选区）与 `crates/lx/tests/lxui.rs::stage8_caret_ports_cpui_caret_assertions` 回归；
- 边界：本模块为纯状态机（与 `focus_return.lx` 同层），不依赖 `Widget`/`paint`；光标绘制、主题 accent 像素、真实文本布局与 IME 预编辑内容留待后续批次。

### 7.165 控件局部状态存储状态机（按 key 跨帧保留 / 同帧读取同值 / 帧内声明 / 未声明帧末丢弃并计守卫 / 不重复丢弃 / 多实例互不干扰）

对照 cpui 集成测试 `local.rs`（2 个测试：`each_instance_keeps_its_own_state_across_frames` / `state_is_dropped_once_it_is_no_longer_declared`），新增 `packages/lxui/local_state.lx`：

- **存储**：`new_local_store()`；`begin_frame()` 把所有条目置为未声明；`local(key, init)` 读取局部值（不存在时以 `init` 创建）并标记本帧已声明；`local_guard(key, init)` 声明带 Drop 守卫的局部值；`set(key, value)` 更新已存在条目；`local_add(key, init, delta)` 读取加增量后写回；`end_frame()` 丢弃本帧未声明的条目，带守卫的条目 `drops++`；
- **查询**：`count()`/`has(key)`/`value(key)`（不存在返回 -1）/`drops()`；
- **验证**：新增示例 `packages/lxui/examples/stage8_local_state/`（`local_state=ok`，覆盖三组断言：两个计数器实例各自跨帧计数且互不干扰、同帧重复读取同值与 set/local_add、守卫在不再声明时只丢弃一次）与 `crates/lx/tests/lxui.rs::stage8_local_state_ports_cpui_local_assertions` 回归；
- 边界：本模块为纯状态机（与 `caret.lx` 同层），不依赖 `Widget`/`paint`；真实控件树中的局部状态挂载、类型擦除与 Drop 守卫对象留待后续批次。

### 7.166 应用请求状态机（焦点请求同帧先于文本生效 / 禁用目标丢弃 / Tab 下一可用 / 复制文本与图片只写一次且后者覆盖 / 同帧读回 / 定时重绘取最早截止 / 聚焦滚动入视口 / inset 收缩重新入视口 / 指针按下不滚动）

对照 cpui 集成测试 `requests.rs`（7 个测试：`focus_moves_to_the_widget_within_the_same_frame` / `copy_text_reaches_the_frame_output` / `a_timed_redraw_waits_for_the_earliest_request` / `the_clipboard_returns_what_was_copied_earlier_in_the_frame` / `focusing_a_widget_scrolls_it_into_view` / `a_shrinking_window_keeps_the_focused_input_in_view` / `a_pointer_press_does_not_scroll`），新增 `packages/lxui/requests.lx`：

- **焦点请求**：`new_request_state()`；`begin_frame()`/`end_frame()`；`request_focus(name)` 排队，`declare_widget(name, enabled)` 在声明时处理——目标可用则焦点立即移过去（同帧后续 `type_text` 投递到新焦点），禁用则请求丢弃；`tab()` 移到下一个可用控件（循环）；`focused()`/`widget_text(name)`/`type_text(s)`；
- **剪贴板**：`copy_text(s)`/`copy_image(name)` 写入本帧剪贴板（后复制的覆盖前者）；`has_clipboard_text()`/`clipboard_text()`/`has_clipboard_image()`/`clipboard_image()` 同帧读回；`end_frame()` 把本帧写入作为输出交给宿主（`output_text()`/`output_image()`/`output_has_image()`），下一帧清空（只写一次）；
- **定时重绘**：`request_repaint_after(secs)` 保留最早截止时间；`wake_in()` 返回剩余秒数（无请求 -1）；`advance(dt)` 到点置 `wants_repaint()` 并清除截止时间；
- **聚焦滚动**：`new_focus_scroll_state(view_h)`；`push_item(y, h)`；`set_insets(top, bottom)`；`item_y(i)`/`item_bottom(i)`/`is_visible(i)`（扣除 inset）；`focus_item(i)` 聚焦并滚动入可见区；`press_item(i)` 只聚焦不滚动；`reveal_focused()` 在 inset 变化后重新滚入；`focused()`/`offset()`；
- **验证**：新增示例 `packages/lxui/examples/stage8_requests/`（`requests=ok`，覆盖五组断言：焦点请求同帧生效与禁用目标保持焦点、复制文本只写一次、定时重绘取最早截止且到点前不重绘、剪贴板同帧读回与图片覆盖文本、聚焦滚动入视口与 inset 收缩重新入视口及指针按下不滚动）与 `crates/lx/tests/lxui.rs::stage8_requests_ports_cpui_requests_assertions` 回归；
- 边界：本模块为纯状态机（与 `local_state.lx` 同层），不依赖 `Widget`/`paint`；真实快捷键分发、系统剪贴板桥接、平台定时器与布局滚动留待后续批次。

### 7.167 嵌套弹层与焦点隔离状态机（弹出框内选择只关列表 / 外部点击关闭弹出框 / Escape 只关最上层 / 菜单切换焦点不落同位置 / 无障碍聚焦表格而非行 / 长选择列表留在窗口并滚动揭示）

对照 cpui 集成测试 `nesting.rs`（5 个测试：`choosing_from_a_select_inside_a_popover_keeps_the_popover_open` / `escape_closes_only_the_topmost_popup` / `switching_menus_does_not_carry_focus_to_the_same_position` / `assistive_technology_focuses_the_table_not_a_row` / `a_long_select_list_stays_inside_the_window`），新增 `packages/lxui/nesting.lx`：

- **嵌套弹层**：`new_nested_popup_state()`；`open_popover()`/`is_popover_open()`、`open_dialog()`/`is_dialog_open()`、`open_select_list()`/`is_list_expanded()`；`choose(i)` 选中选项（越界返回 false）并只关闭选择列表，外层弹出框/对话框保持打开；`escape()` 先关展开的列表、否则关最上层弹层；`click_outside()` 关闭全部弹层；`value()`/`option_name(i)`/`option_count()`；
- **菜单切换**：`new_menu_switch_state()`；`tab()` 聚焦菜单栏；`key_down()` 未打开时打开第一个菜单并聚焦首项、之后逐项下移；`key_right()` 切到下一个菜单并把焦点重置到新菜单首项（不落到同位置的项）；`open_menu_name()`/`focused()`；
- **表格无障碍**：`new_table_a11y_state(rows)`；`a11y_focus(target)` 仅 `"table"` 返回 true（行不接受焦点）；`a11y_click_row(row)` 选中该行；`key_down()` 表格聚焦后选择下移（无选中从首行）；`selected()`/`is_table_focused()`；
- **长选择列表**：`new_long_list_state()`（40 项、行高 28、窗口高 300、列表顶边 10、高度夹在窗口内）；`open_list()`/`is_open()`；`list_top()`/`list_bottom()`/`list_height()`；`key_up()` 焦点在列表外时移到末项、否则上移一项并滚动揭示；`focused_item()`/`scroll()`/`is_item_visible(i)`/`option_name(i)`；
- **验证**：新增示例 `packages/lxui/examples/stage8_nesting/`（`nesting=ok`，覆盖五组断言：弹出框内选择保持弹出框打开与外部点击关闭、Escape 逐层关闭、菜单切换焦点重置、无障碍聚焦表格与行点击及方向键移动、长列表留在窗口内并滚动揭示末项）与 `crates/lx/tests/lxui.rs::stage8_nesting_ports_cpui_nesting_assertions` 回归；
- 边界：本模块为纯状态机（与 `focus_return.lx` 同层），不依赖 `Widget`/`paint`；真实弹层定位、无障碍节点树与滚动条绘制留待后续批次。

### 7.168 数值控件奇范围与大整数状态机（SetValue 夹范围与 NaN 拒绝 / 反向范围归一 / 大整数未改前不动与整数步进 / 滑块两端可达与步进吸附 / 越界值保留 / 按住不重复报告变化 / 更高滑块扩大命中区不改墨迹）

对照 cpui 集成测试 `values.rs`（9 个测试），新增 `packages/lxui/values.lx`：

- **整数/浮点/大整数输入**：`new_int_input_state(value, a, b)`、`new_float_input_state(value, a, b)`、`new_big_input_state(value, lo, hi)`；反向范围（`a > b`）归一为 `[min, max]`；浮点 NaN 边界退化为另一端；`set_value`/`set_numeric`/`set_value_f64` 夹进范围并拒绝 NaN（返回 false 且不改变化计数）；`key_up`/`key_down`/`key_home`/`key_end` 步进或到端点；`frame()` 恒返回 false（越界值与 2^53+1 这类大整数在用户改动前保持原值，变化计数为 0）；`BigInputState::key_up()` 按 `u64` 整数加一并止于 `u64::MAX`；
- **滑块**：`new_slider_state(value, a, b, step)`（`step <= 0` 连续）；`press_at_fraction(f)`/`move_to_fraction(f)`（仅拖动中更新）/`release()`/`key_home`/`key_end`；步进吸附把 `lo + k*step` 与 `hi` 作为候选取更近者（0..=10 step 3 在 0.94 处为 9、0.97 处为 10；0..=1 step 0.3 在 0.94 处为 0.9），两端点可达；按住不动不重复报告变化（`changes` 不变）；`new_big_slider_state(value, lo, hi)` 用 `u64` 端点按分数吸附（`< 0.5` 为 `lo`，否则 `hi`），区分 2^53 与 2^53+1；
- **滑块命中区**：`new_slider_hit_state(value, lo, hi)`；`ink_height()` 恒为 16、`center_y()` 恒为 24；`set_min_h(h)` 只扩大 `hit_height()`（8 与非有限值仍为 16，40 变 40）；`press_at(x, y)` 仅在命中区内且未禁用时开始拖动并更新值（按轨道 8px 内缩折算分数），`move_to(x, y)` 拖动捕获后可在滑块外继续更新，`release()` 结束；`row_click()` 计数行点击（禁用时仍计数），禁用滑块不响应按下；
- **验证**：新增示例 `packages/lxui/examples/stage8_values/`（`values=ok`，覆盖九组断言）与 `crates/lx/tests/lxui.rs::stage8_values_ports_cpui_values_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；真实绘制墨迹与无障碍节点绑定留待后续批次。

### 7.169 行高统一与线宽缩放状态机（侧栏/树/折叠/手风琴/表格/选择选项行高统一取主题 row_height / 同宽线在各缩放 1.0/1.25/1.5/1.75 为 1px、2.0 为 2px 厚度一致）

对照 cpui 集成测试 `design.rs`（2 个测试：`rows_take_the_row_height` / `lines_of_one_width_are_as_thick_wherever_they_are`），新增 `packages/lxui/design.lx`：

- **行高统一**：`design_row_height()` 返回主题默认行高（28，与 `theme.lx` 的 `row_height` 对齐）；`new_row_height_state(row_height)`；`RowKind` 枚举覆盖 `Sidebar`/`Tree`/`Collapsible`/`Accordion`/`Table`/`SelectOption`/`Menu`/`List`；`height_for(kind)` 与 `heights()` 对所有行类型返回同一 `row_height`；`all_equal()` 检查统一；`set_row_height(h)` 修改后所有行同步；
- **线宽缩放**：`line_thickness(width, scale)` 按 `floor(width * scale)` 计算并至少 1px；`new_line_state(width)`（默认缩放 1.0）；`set_scale(s)`、`thickness()`、`thickness_at(s)`；`runs(count)` 返回 `count` 条同宽线在当前缩放下的厚度列表，`uniform(count)` 检查全部一致（15 条方框边/圆角框边/分隔线在 1.0/1.25/1.5/1.75 下为 1px、2.0 下为 2px）；
- **验证**：新增示例 `packages/lxui/examples/stage8_design/`（`design=ok`，覆盖两组断言）与 `crates/lx/tests/lxui.rs::stage8_design_ports_cpui_design_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；真实绘制像素采样留待后续批次。

### 7.170 内置文本与语言标签状态机（默认英文 / 按语言标签选内置 locale / 对话框按钮与提示关闭按钮随 locale / 单条文本可替换 / 内置模式保留占位符）

对照 cpui 集成测试 `locale.rs`（5 个测试：`alert_dialog_buttons_follow_the_locale` / `single_texts_can_be_replaced` / `the_toast_close_button_is_named_by_the_locale` / `language_tags_choose_a_built_in_locale` / `every_built_in_locale_keeps_the_placeholders_of_its_patterns`），新增 `packages/lxui/locale.lx`：

- **内置文本表**：`LocaleKind`（`En`/`ZhCn`/`ZhTw`/`Ja`/`Ko`）；`new_builtin_locale(kind)` 默认英文、`builtin_locale(kind)` 按预设构造；`reset(kind)` 切换预设；`ok()`/`cancel()`/`close_text()`/`month_heading()`/`create()` 读取，`set_ok`/`set_cancel`/`set_close_text` 替换单条文本；
- **控件文本**：`alert_buttons()` 返回排序后的 `[确定, 取消]`（英文 `["Cancel", "OK"]`，中文 `["取消", "确定"]`，替换 `ok` 后随之变化）；`toast_close()` 返回提示关闭按钮名（英文 `Close`、中文 `关闭`）；
- **语言标签**：`locale_for_language(tag)` 取主语言并小写化：`en*` → En；`zh` 含 `hans` → ZhCn，含 `hant`/`tw`/`hk` → ZhTw，其余 → ZhCn；`ja*` → Ja、`ko*` → Ko；未知或空标签得 `None`（覆盖 `en-GB`、`zh-Hans-HK`、`zh_HK.UTF-8`、`KO-kr`、`fr-FR`）；
- **占位符**：`has_placeholders()` 检查 `month_heading` 含 `{month}` 与 `{year}`、`create` 含 `{text}`，五个内置 locale 全部保留；
- **验证**：新增示例 `packages/lxui/examples/stage8_locale/`（`locale=ok`，覆盖五组断言）与 `crates/lx/tests/lxui.rs::stage8_locale_ports_cpui_locale_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；与 `i18n.lx` 的消息表/复数规则互补，真实控件的 `set_locale` 绑定留待后续批次。

### 7.171 控件变体状态机（不确定态复选框 Mixed 与全选/单项切换 / 线式标签页同高同切换 / 双滑块范围滑块更近拇指与顺序约束与键盘 / 侧栏项 current 与徽标描述与禁用 / 无框输入零内边距）

对照 cpui 集成测试 `variants.rs`（8 个测试：`an_indeterminate_checkbox_reports_mixed_and_checks_when_clicked` / `line_tabs_switch_like_the_default_ones_and_are_as_tall` / `a_range_slider_moves_the_nearer_thumb_and_keeps_them_in_order` / `each_thumb_of_a_range_slider_takes_the_keyboard` / `a_range_slider_names_its_thumbs_and_takes_its_own_name_as_a_whole` / `sidebar_items_select_their_value_and_fill_the_width` / `sidebar_items_are_links_not_tabs` / `an_unframed_input_puts_its_text_at_its_edge_and_stays_an_input`），新增 `packages/lxui/variants.lx`：

- **不确定态复选框**：`CheckToggle`（`True`/`False`/`Mixed`）；`new_indeterminate_check_state(items)`；`toggled()` 全选为 True、部分为 Mixed、全不选为 False；`toggle_all()` 混合或全不选时全选、全选时全不选并计变化；`toggle_item(i)` 单项翻转（越界返回 false）；`item(i)`/`changes()`；
- **线式标签页**：`new_line_tabs_state(line)`（One/Two/Three）；`height()` 与 `text_middle()` 对默认与线式一致（32 / 16）；`click(label)`、`tab()`、`key_left()`/`key_right()` 切换、`is_selected(label)`；
- **范围滑块**：`new_range_slider_state(low, high, lo, hi)`；`thumbs()` 返回两个 `ThumbInfo { value, min, max }`（低拇指上限为高拇指、高拇指下限为低拇指）；`names()` 为 `["Minimum", "Maximum"]`；`set_min_h(h)` 扩大命中区（16 起，非有限值仍 16），`group_height()` 跟随；`press_at(f, y)` 禁用或命中区外只计行点击，否则抓取更近的拇指（重合时右侧抓高拇指、左侧抓低拇指）；`move_to(f)` 仅拖动中更新且不越过另一拇指；`release()`；键盘 `tab()`/`focus_low()`/`key_left`/`key_right`/`key_home`/`key_end` 在两个拇指间切换并止于边界；`frame()` 不报告变化；
- **侧栏导航**：`SidebarNavState`（Inbox 徽标 12、Archive、禁用 Spam）；`is_current(label)` 为 current 语义、`is_selected(label)` 恒 false；`description(label)` 返回徽标文本；`click(label)` 跳过当前项与禁用项；`tab()` + `key_enter()` 用键盘激活；`role()` 为 `"Link"`、`has_tabs()` 为 false、`width()` 200 且 `fills_width()`；`supports_click(label)` 反映禁用；
- **无框输入**：`new_unframed_input_state()`；`padding()` 为 0、`caret_at_input_origin()` 为 true（光标与输入原点重合）；`click()` 聚焦、`type_text(s)` 追加文本；`is_multiline_input()` 为 true、`framed()` 为 false；
- **验证**：新增示例 `packages/lxui/examples/stage8_variants/`（`variants=ok`，覆盖八组断言）与 `crates/lx/tests/lxui.rs::stage8_variants_ports_cpui_variants_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；真实绘制与无障碍节点绑定留待后续批次。

### 7.172 动作与键位映射状态机（按键/按钮触发一次 / 禁用忽略 / 聚焦文本输入保留字符与全选 / 模态隔离 / 同帧报告 / 快捷键解析与显示 / keymap 文本往返与问题报告 / 后绑定覆盖 / 减号键往返 / 未知键保留旧键 / BOM 忽略）

对照 cpui 集成测试 `actions.rs`（15 个测试：`a_key_triggers_its_action_once` / `a_bound_button_triggers_its_action_once` / `a_disabled_action_ignores_keys_and_disables_its_buttons` / `a_focused_text_input_keeps_its_keys` / `ui_shortcut_skips_keys_the_focused_widget_handles` / `a_modal_dialog_keeps_keys_from_actions_outside_it` / `trigger_reports_the_action_within_the_same_frame` / `key_for_gives_the_first_key_of_this_platform` / `shortcuts_parse_and_show` / `keymap_text_round_trips_and_reports_problems` / `a_later_binding_takes_the_key` / `state_changed_by_a_clicked_action_shows_in_the_same_frame` / `a_minus_key_followed_by_more_keys_round_trips` / `a_line_of_unknown_keys_keeps_the_old_keys` / `a_byte_order_mark_is_ignored`），新增 `packages/lxui/actions.lx`：

- **命令与快捷键**：`CommandKind`（`Save`/`Rescan`/`SelectAll`/`Next`，`command_name`/`command_from_name`/`all_commands`）；`Mods`、`NamedKey`、`KeyCode`、`ActionShortcut`；`command_shortcut`/`named_shortcut`/`char_shortcut`/`with_shift`/`shortcut_eq`；
- **解析与显示**：`parse_shortcut(text)` 支持 `mod`/`cmd`/`ctrl`/`alt`/`shift` 修饰与字符/具名键（`f1`–`f12`、`up`/`down`/`left`/`right`/`home`/`end`/`pageup`/`pagedown`/`escape`/`esc`/`enter`/`tab`/`space`/`backspace`/`delete`），`mod--` 与 `-` 正确解析，空串/`mod-`/`f13`/`super-s`/`mod-shift-enterr`/空格得 `None`；`shortcut_to_text` 写回文本（字符小写，`SelectAll`/空格得 `None`）；`display_shortcut(s, apple)` 在 macOS 输出 `⇧⌘⇞`/`⌃⌥F2`，其它平台输出 `Ctrl+Shift+PageUp`/`Ctrl+Alt+F2`；
- **keymap**：`Keymap`（`bind`/`keys`/`key_for`/`action_for`/`to_text`）；`keymap_with_overrides(base, text)` 解析逐行覆盖文本，跳过空行与 `#` 注释，去掉开头 BOM；报告 `KeymapProblem`（`Taken`/`Syntax`/`UnknownAction`/`UnknownKey`，带 1 起始行号）；后绑定从先前命令手里拿走键；一行里未知键报告后保留有效键，整行都无效时保留旧键；空值清空该命令；`platform_key_for(km, cmd, apple)` 在非 apple 平台跳过带 Command 的键；
- **动作分发**：`ActionState`——`begin_frame` 清空本帧报告并计一次构建；`key_pressed` 与 `click_button` 经 `trigger` 报告（禁用或模态外忽略）；`focused_text_input` 为真时 `text_input_handles` 吃掉字符键与全选，但放行 ⌘S；`open_modal`/`allow_modal_action`/`close_modal` 隔离模态外动作；`deliver` 每帧只交付一次并累计计数；`trigger` 同帧报告、下一帧不重复；
- **验证**：新增示例 `packages/lxui/examples/stage8_actions/`（`actions=ok`，覆盖十五组断言）与 `crates/lx/tests/lxui.rs::stage8_actions_ports_cpui_actions_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；真实按键事件与菜单/按钮绑定接入 `dispatch` 留待后续批次。

### 7.173 自定义控件与绘制区状态机（画布 Tab 停靠与按键 / 画布无障碍自描述 / 自定义区域聚焦与禁用 / 提示延迟与跟随指针 / 布局与绘制文本度量一致 / 跟踪指针请求重绘）

对照 cpui 集成测试 `custom_widgets.rs`（6 个测试：`a_canvas_is_a_tab_stop_and_takes_its_keys` / `a_canvas_describes_itself` / `a_custom_area_takes_focus_and_keys_unless_disabled` / `a_tooltip_can_follow_the_pointer` / `layout_measures_text_as_the_frame_draws_it_at_any_scale` / `an_area_that_tracks_the_pointer_asks_for_a_frame_on_every_move`），新增 `packages/lxui/custom_widgets.lx`：

- **自绘星标画布**：`StarsState`（`new_stars_state(value, max)`、`set_max` 链式上限、`width`/`height`/`rounded`、`role` 为 `"Slider"`、`aria_value_text` 为 `"N of M stars"`、`aria_min`/`aria_max`、`focus`/`blur`/`is_focused`、`key_right`/`key_left` 仅聚焦时吃掉并止于边界、`changed`/`take_changed`）；
- **提示跟随**：`TooltipFollowState`（`new_tooltip_follow_state(x, y, w, h)`，默认延迟 300ms；`move_pointer` 进入区域开始计时、提示已显示时立即跟随更新、移出隐藏；`advance(ms)` 超过延迟后显示 `"Point N"`，N 为 `floor((x - chart_x) / 20)`；`tooltip_text` 未显示得 `None`）；
- **自定义区域**：`CustomAreaState`（`new_custom_area_state(label, x, y, w, h)`、角色 `"Image"`、`set_disabled` 禁用后清焦点且不是 Tab 停靠、`key_right` 仅聚焦且启用时吃掉）；
- **页面编排**：`CustomWidgetsPage`——Tab 顺序为 Quality → Price → Map（Chart 不是停靠、禁用的 Map 跳过并循环）；窗口右键先给聚焦控件，没人吃才落到窗口；点击空白清焦点；`quality_*`/`price_*`/`chart_*`/`map_*` 读取无障碍与几何；
- **文本度量**：`TextMeasures`、`measure_text(scale, drawn)`、`measures_equal`、`TextMeasureState`——布局与绘制两处度量在 1.0/2.0 缩放下一致，光标索引停在分段起点，末簇到达文本末尾；
- **跟踪指针**：`TrackPointerState`（`new_track_pointer_state(tracked, x, y, w, h)`、`set_tracked`、`move_to` 在区域内且开启跟踪时请求重绘、`pointer_moved`）；
- **验证**：新增示例 `packages/lxui/examples/stage8_custom_widgets/`（`custom_widgets=ok`，覆盖六组断言）与 `crates/lx/tests/lxui.rs::stage8_custom_widgets_ports_cpui_custom_widgets_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；真实自绘与指针事件接入 `dispatch` 留待后续批次。

### 7.174 控件集成状态机（开关扩大命中区不拉伸轨道 / 单选 / 折叠仅展开构建与高度动画 / 数字输入步进解析夹取 / 表格可见行与点击与方向键与翻页与滚动可见 / 禁用作用域 / 填充宽度 / 双击与 Enter 激活 / 次要点击菜单 / 行悬停提示 / 列表悬停与菜单）

对照 cpui 集成测试 `controls.rs`（16 个测试），新增 `packages/lxui/controls.lx`：

- **开关**：`SwitchState`（`new_switch_state(label)`、`set_large` 44×20→72×40、`has_ink_at` 轨道墨迹固定半宽 18/半高 10 不随命中区拉伸、`press_at`/`release_at`/`click_at` 按下在内部且松开在内部才切换、`key_space`、`set_disabled` 禁用忽略、`aria_label`、`changes`/`row_clicks`）；
- **折叠面板**：`CollapsingState`（`new_collapsing_state`、`click_header` 开合、`step(ms)` 200ms 线性高度动画、`open` 在收起动画结束前保持为真、`body_built` 只在展开或动画期间每帧加一、`height`/`below_y` 末帧无跳变）；
- **数字输入**：`NumberInputState`（`new_number_input_state(value, min, max, step)`、`increase`/`decrease`/`key_down`/`key_up`、`set_text` 解析十进制非法保留旧值、越界夹取、`value_text`/`numeric_value`/`min_numeric`/`max_numeric`、`changes`）；
- **表格**：`TableState`（`new_table_state(rows)`、`visible_count` 由视口 120 减表头 20 与线 1 除以行高 20、`visible_rows`/`cells_contain` 只构建可见行两列、`click_row` 同行连续点击第二次激活、`selection_changes` 只记选中变化、`secondary_click_row` 选中并开菜单不算点击、`click_menu_item` 记录 `removed` 并关菜单、`key_down`/`key_up`/`key_home`/`key_end`/`key_page_down`/`key_page_up` 滚动保持可见、`key_enter` 激活且 `enter_leaked` 为假、`set_picked` 应用设置选择也保持可见）；
- **行悬停提示**：`TableState` 的 `move_to_row`/`leave`/`advance(ms)`——延迟 300ms 后显示 `"第 N 行"`，已显示时移到下一行立即跟随，离开后等待恢复；
- **页面编排**：`ControlsPage`（`new_controls_page`：单选 免费/专业/团队、折叠、数字输入 5∈0..10、100 行表格）；
- **禁用作用域**：`LockedScopeState`（`new_locked_scope_state`、`set_off` 后 7 个槽位均禁用且无 Tab 停靠、点击/空格/输入全部忽略、单独停用的复选框始终禁用；启用后复选框与单选响应、`boxes_disabled` 为 `[false, true]`）；
- **填充宽度**：`FillWidthsState`（按钮/文本/滑块/选择器 300、数字输入 260）；
- **列表**：`ListMenuState`（`new_list_menu_state`、高 200、`move_to` 行内按钮也算悬停、`secondary_click_at` 打开菜单）；
- **验证**：新增示例 `packages/lxui/examples/stage8_controls/`（`controls=ok`，覆盖 16 组断言）与 `crates/lx/tests/lxui.rs::stage8_controls_ports_cpui_controls_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；真实布局/绘制接入留待后续批次。

### 7.175 基础控件集成状态机（滑块跟随指针并吸附步长 / 标签页点击与同帧导航键顺序 / 进度条分数与未知长度移动 / 位图尺寸校验与未变不重绘 / 位图缩小平均像素与滚动保持平均 / 位图图标等比缩放 / 可关闭标签页滚动到选中与关闭 / 标签变化保持选中可见）

对照 cpui 集成测试 `widgets.rs`（11 个测试），新增 `packages/lxui/widgets.lx`：

- **滑块**：`SliderState`（`new_slider_state(min, max, step)`、`press_at`/`move_to`/`release` 仅在按下拖动时跟随指针、按 `(x - rect_x - 8) / (rect_w - 16)` 映射并吸附步长、`changed_count` 只记值变化）；
- **标签页**：`TabsState`（`new_tabs_state(tab)`、`click_at(frac)` 按三等分选标签、`key_home`/`key_left`/`key_right`/`key_end` 按调用顺序生效、`changes`）；
- **进度条**：`ProgressState`（`new_progress_state(fraction)`、`new_indeterminate_progress_state`、`advance(ms)` 未知长度每帧移动并 `repaint`/`damaged` 为真、已知分数静止、`numeric_value` 未知得 `None`、`is_accent_at` 左侧填充）；
- **位图**：`BitmapData`、`bitmap_from_rgba` 长度不符返回 `None`、`bitmap_draw_nearest` 最近邻缩放、`bitmap_draw_averaged` 按覆盖面积平均并合成到白底（不透明通道四舍五入、半透明截断）、`BitmapState` 同一位图帧间 `frame_damaged` 为 0、`scroll_averaged_ok` 6×6 棋盘缩到 3×3 后每步像素既非全黑也非全白；
- **图标**：`icon_scaled_extent(bw, bh, side)` 等比缩放进方框不拉伸；
- **可关闭标签页**：`ClosableTabsState`（`new_closable_tabs_state`：8 个文件、选中 1、视口 240；`key_end` 滚动到选中且右边缘不超视口、`key_delete` 请求关闭选中、`remove_id` 移除选中后前一个接替、`close_button_x`/`click_at` 点关闭按钮只请求关闭不改变选中）；
- **标签变化可见性**：`TabsChangeState`（`new_tabs_change_state`：A..F 选中 4；`rename`/`remove_id`/`set_selected` 后 `ensure_visible` 保持选中右边缘在视口内）；
- **验证**：新增示例 `packages/lxui/examples/stage8_widgets/`（`widgets=ok`，覆盖 11 组断言）与 `crates/lx/tests/lxui.rs::stage8_widgets_ports_cpui_widgets_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；真实位图与标签布局接入留待后续批次。

### 7.176 帧流程与交互状态机（同帧标题 / 连续点击与双击 / 辅助点击计一次 / 悬停文本光标 / 次要点击菜单 / 中键在按下控件上松开 / 方向键与 Enter 选菜单 / 置顶请求同帧到达 / 焦点与注意请求 / 标题与徽标变化才送达 / 拖放文件与全屏请求 / 滚动条拖拽滚动 / 唤醒退出与标题 / 横向滚轮两轴滚动）

对照 cpui 集成测试 `frame.rs`（14 个测试），新增 `packages/lxui/frame_flow.lx`：

- **计数按钮**：`ClickCounterState`（`new_click_counter_state`、`advance(ms)` 推进时间、`click_at` 间隔 ≤400ms 续计数否则重置为 1、`runs`/`double` 双击计数、`assistive_click`/`key_space` 总是计一次且重置序列、`middle_press_at`/`middle_release_at` 只在按下控件上松开才计、`heading` 为 `"计数 N"` 同帧反映状态）；
- **光标**：`CursorState`（`new_cursor_state`、`hover_text_input` 得 `"Text"`、`hover_other` 得 `"Default"`、`pointer_grabbed` 为假）；
- **菜单**：`MenuState`（`new_menu_state`、`secondary_click_at` 在指针处打开、`menu_y1` 高 48、`click_at` 按 24px 行高选 `"复制"`/`"删除"` 并关闭、`key_down`/`key_enter` 方向键与 Enter 选择、`is_open`/`highlight`/`choice`）；
- **置顶请求**：`AlwaysOnTopState`（`new_always_on_top_state`、`set_always_on_top`、`frame` 同帧到达只发一次、`last_sent`）；
- **焦点与注意**：`AttentionState`（`new_attention_state`、`request_attention`/`cancel_attention`/`focus_window`、`frame_attention`/`frame_focus` 同帧到达只发一次、`last_attention`/`last_focus`）；
- **标题与徽标**：`TitleBadgeState`（`new_title_badge_state`、`set_title`/`set_badge`/`clear_badge`、`frame_title`/`frame_badge` 只在变化时送达，清空徽标发 `Some(None)` 一次）；
- **拖放**：`DropState`（`new_drop_state`、`set_file_hover`、`drop_file`/`drop_text`、`frame` 文件与文本只报告一帧且拖入文件请求全屏、`app_hovering`/`app_files`/`app_text`/`last_fullscreen`）；
- **滚动条**：`ScrollbarState`（`new_scrollbar_state`：1000 行、行高 20、视口 100、轨道 96、拇指 24、行程 72；`move_to` 在轨道上 grabbed、`press`/`release` 拖拽按 `delta / travel * max_scroll` 滚动、`first_row` 保持对应行）；
- **唤醒与退出**：`WakerState`（`new_waker_state`、`wake` 计数、`quit` 只报告一帧、`frame` 标题 `"第 N 帧"` 变化才出、`woken`/`frame_quit`/`frame_title`）；
- **横向滚轮**：`StripScrollState`（`new_strip_scroll_state`、`scroll_at(dx, dy)` 任一轴非零都横向滚动并夹在 0..690、`first_x` 为 `20 - scroll_x`）；
- **验证**：新增示例 `packages/lxui/examples/stage8_frame_flow/`（`frame_flow=ok`，覆盖 14 组断言）与 `crates/lx/tests/lxui.rs::stage8_frame_flow_ports_cpui_frame_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；真实窗口层请求与菜单绘制接入留待后续批次。

### 7.177 窗口与标题栏状态机（窗口打开与关闭请求 / 宿主报告与窗口自身界面 / 位置与尺寸与点击穿透请求 / 标题栏内边距与控件避让 / 拖动空白标题栏移动窗口 / 双击与右键菜单 / 仅移动窗口保留点击 / 禁用标题栏 / 最小化最大化与焦点 / 装饰请求末次生效）

对照 cpui 集成测试 `windows.rs`（11 个测试），新增 `packages/lxui/window_flow.lx`：

- **窗口请求**：`WindowRequestState`（`new_window_request_state`、`host_set_windows`/`host_focus_window` 宿主报告与当前构建窗口、`frame` 派发一次性的打开/关闭请求、`click_open_settings` 请求打开 `"settings"` 标题 `"设置"` 尺寸 300×200、`click_done` 请求关闭当前窗口、`built_window`/`settings_open`/`frame_open`/`frame_close`/`frame_open_name`/`frame_open_title`/`frame_open_w`/`frame_open_h`/`open_requests`）；
- **位置与尺寸**：`WindowPlaceState`（`new_window_place_state`、`host_set_position` 宿主报告位置、`lock` 请求点击穿透并设置位置/尺寸、`frame` 输出本帧请求、`has_seen_position`/`seen_x`/`seen_y`/`frame_click_through`/`frame_has_move`/`frame_move_x`/`frame_move_y`/`frame_has_size`/`frame_size_w`/`frame_size_h`）；
- **标题栏**：`TitleBarState`（`new_title_bar_state`：内边距 78/12/28、按钮 Sidebar 位于 x 78..150；`title_bar_widget_at` 按钮占位空白不占、`press_at`/`move_to` 空白处移动超过 2px 请求拖动一次、按钮保留拖动、`release`/`click_at` 按钮计点击且 400ms 内空白双击请求双击一次、`secondary_click_at` 空白显示窗口菜单按钮不显示、`set_disabled` 禁用后不处理双击与拖动、`advance` 推进时间、`frame` 派发一次性请求）；
- **主体拖动**：`BodyDragState`（`new_body_drag_state`、`press_at`/`move_to` 2px 内不算拖动、超过 2px 请求拖动一次且松开不算点击、`release`/`frame`/`secondary_click_at` 右键归主体且无窗口菜单）；
- **标题栏按钮**：`WindowButtonsState`（`new_window_buttons_state` 默认聚焦未最大化、`host_set_maximized`/`host_set_focused`、`maximize_label` 在 `"Maximize"`/`"Restore"` 间切换、`maximize_button_x`/`y` 与 Snap Layout 位置一致、`click_maximize`/`click_minimize`、`frame` 输出一次性请求）；
- **装饰请求**：`DecorationState`（`new_decoration_state`、`set_decorations` 同帧多次设置取末次、`frame` 输出 `bool?`、`last`）；
- **验证**：新增示例 `packages/lxui/examples/stage8_window_flow/`（`window_flow=ok`，覆盖 11 组断言）与 `crates/lx/tests/lxui.rs::stage8_window_flow_ports_cpui_windows_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；真实窗口层与平台标题栏接入留待后续批次。

### 7.178 交互与滚动状态机（点击计数与松开目标 / 输入聚焦与按字素编辑 / 点击他处失焦 / 虚拟列表可见行与滚动夹取 / 滚动到行 / 变高行与键控列表保持位置 / 列表重开位置 / 滚动入视口 / 甩动与接住 / 滚轮滑行与按下停止 / 关闭滑行 / 边缘停止 / 手势区域与斜向 / 触控板窗格与手势丢弃 / 捏合 / 覆盖层指针优先 / 同帧点击计数 / 重复聚焦空闲 / 消失滚动区忘偏移 / 锚定覆盖层跟随与边缘）

对照 cpui 集成测试 `interaction.rs`（29 个测试），新增 `packages/lxui/interaction.lx`：

- **点击与焦点**：`ClickState`（`new_click_state`：按下与松开须在同一目标才计一次、`press_at`/`release_at`/`press_release_same_frame` 同帧按下松开算一次、`release_then_press` 同帧松开再按下计两次、`clicks`）；`FocusState`（`new_focus_state`：`click_input`/`tap_input` 聚焦并开启 IME 与输入区、`click_elsewhere`/`tap_elsewhere` 失焦、`type_text` 按字素簇插入、`key_left`/`key_backspace` 按字素退格、`key_enter` 提交、`key_escape` 失焦、`text`/`ime_enabled`/`ime_area_present`/`submitted`/`focused`）；
- **虚拟列表**：`ListScrollState`（`new_list_scroll_state`：只构建可见行与前后一行、`scroll_by` 夹取滚动、`scroll_to_row` 已可见不重绘/上方顶部对齐/下方底部对齐/比视口高的行顶部对齐/越界停末尾、`built_first`/`built_count`/`built_last`/`built_contains`/`row_top`/`row_bottom`/`offset`/`repaint`/`focus_changed`）；
- **变高与键控列表**：`VariableListState`（`new_variable_list_state`：行高按 id 1..4 行、`jump_to_row`、`scroll_by`、`set_offset`、`set_top_row` 重开位置与越界夹取、`top_row_index`/`top_row_offset`、`message_top`/`message_bottom`、`host_set_ids` 增删行保持顶部键控行位置且粘性列表跟随末尾、空列表空闲、`id_at`/`id_count`/`built_count`/`offset`/`repaint`）；
- **滚动动力学**：`ScrollPhysicsState`（`new_scroll_physics_state`：`touch_drag_step` 触摸拖动、`release_touch` 甩动滑行、`press` 接住/停止、`wheel_notches` 滚轮刻度滑行与迟到刻度、`step`/`step_repaint` 推进帧、`set_motion` 关闭动效时滑行落地并直接滚动、边缘停止、`offset`/`first_row`/`repaint`）；
- **手势路由**：`NestedGestureState`（`new_nested_gesture_state`：内层滚到边缘不外溢、停顿后新手势移动外层、`scroll_began` 从最内层有空间处开始）；`SheetGestureState`（`new_sheet_gesture_state`：双轴斜向拖动与滑行）；`PaneGestureState`（`new_pane_gesture_state`：触控板手势跨兄弟窗格保持、滚轮刻度按指针路由、窗格关闭或被覆盖丢弃剩余手势、`set_left_open`/`set_cover`）；`PinchState`（`new_pinch_state`：命令+滚轮在画布上捏合 `factor = exp(-scroll*0.005)` 且不滚动页面、别处滚动页面）；
- **层与锚定**：`LayerHitState`（`new_layer_hit_state`：浮层先于底层命中、`set_scrim` 遮罩挡住下层）；`IdleFocusState`（`new_idle_focus_state`：每帧聚焦已聚焦控件不重绘）；`ScrollAreaLifecycleState`（`new_scroll_area_lifecycle_state`：消失后忘掉偏移）；`UnrelatedAnchorState`（`new_unrelated_anchor_state`：无关锚点滚动每帧只构建一次）；`AnchorFollowState`（`new_anchor_follow_state`：锚定覆盖层跟随程序滚动与滚轮滑行且间隙恒定、越界不动且每帧只构建一次）；
- **验证**：新增示例 `packages/lxui/examples/stage8_interaction/`（`interaction=ok`，覆盖 29 组断言）与 `crates/lx/tests/lxui.rs::stage8_interaction_ports_cpui_interaction_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；真实布局、滚动条与平台手势接入留待后续批次。

### 7.179 API 与文本布局状态机（条件标签不抢输入焦点 / 键控项重排保持焦点 / 画布记录绘制与未变跳过 / 半透明画布混合 / 长标签换行 / 列表行单行省略 / 行高设置 / 行数限制 / 换行对齐 / 按需帧计时 / 焦点检查器历史与原因 / 检查器绘制与关闭覆盖）

对照 cpui 集成测试 `api.rs`（14 个测试），新增 `packages/lxui/api.lx`：

- **焦点与键控**：`HintFocusState`（`new_hint_focus_state`：控件 id 按种类计数，条件标签出现不抢输入焦点、`frame`/`click_input`/`type_text`/`name`/`ime`/`focused`/`show_hint`）；`KeyedFocusState`（`new_keyed_focus_state`：`frame` 更新键集合、`click_index` 聚焦、`swap` 重排仍跟随键、`type_text` 写入聚焦项、`text_of_key`/`focused_key`）；
- **画布与混合**：`CanvasRecordState`（`new_canvas_record_state`：首帧记录布局尺寸与真实尺寸且不请求重绘、未变帧损坏面积为 0、值变化时损坏面积有界、`pixel` 返回填充/背景色、`sizes_len`/`size_w`/`size_h`/`repaint`/`damaged`）；`faded_canvas_pixel`（透明度小于 1 时 `opaque` 不起作用，实心时起效）；
- **文本布局**：`paragraph_after_y`（换行后至少多两行）；`LongRowState`（`new_long_row_state`：单行省略、按钮留在行内、文本不溢出、固定行高 30）；`line_height_of`（一行/富文本 30、自带行高 12、长文本多行 90、标题与侧栏标签保留自己的）；`clamped_height`（按宽 160 与行高 20 夹到指定行数）；`last_line_start`（Start/Center/End 最后一行最左墨迹位置递增）；
- **帧计时与焦点检查器**：`FrameTimingState`（`new_frame_timing_state`：默认关闭、打开计时的当帧不计、之后每帧保留且 total ≥ 各阶段之和、trace JSON 输出、关闭即清空）；`FocusInspectorState`（`new_focus_inspector_state`：默认关闭、记录每次聚焦的控件与原因 Other/Tab/BackTab、Shift+Tab 回到前一个、`frame_hash` 在开启时画在聚焦控件之上且关闭后重画覆盖）；
- **验证**：新增示例 `packages/lxui/examples/stage8_api/`（`api=ok`，覆盖 14 组断言）与 `crates/lx/tests/lxui.rs::stage8_api_ports_cpui_api_assertions` 回归；
- 边界：本模块为纯状态机，不依赖 `Widget`/`paint`；真实布局与像素渲染接入留待后续批次。

### 7.180 增量重绘与并行光栅状态机（复用像素重建位图重绘 / 部分帧与全量帧一致 / 透明部分帧保持 alpha / 挤压文本溢出全清 / 紧排文字变色全清 / 移动阴影无残留 / 自定义绘制仅重画脏区 / 滚动与虚拟列表与对角与半像素复制 / 串行与多线程条带像素一致）

对照 cpui 集成测试 `partial.rs`（11 个测试）与 `parallel.rs`（2 个测试），新增 `packages/lxui/partial_parallel.lx`：

- **画布与复用**：`Canvas`（`new_canvas`/`fill`/`rect`/`px_at`/`dup`/`equals`/`diff_count`/`has_clear_pixel`）；`ReusedBitmapState`（`new_reused_bitmap_state`：像素内容变化必须重绘，`frame`/`pixel`/`repaint`）；
- **部分重绘场景**：`PartialSceneState`（`new_partial_scene_state(transparent)`：按钮/复选框/输入框/列表四块，按变化计算脏矩形与损坏面积，首帧与主题变化全量，其余从上一帧复制后只重画脏区；`frame(hover, click, check, add_char, scroll_dy, dark)` 返回后 `damaged`/`matches_full`/`count`/`agree`/`name_len`/`has_clear_pixel`，覆盖不透明与透明部分帧、滚动、虚拟列表、对角与半像素滚动）；
- **文本与阴影**：`SqueezedTextState`（`new_squeezed_text_state`：换文本时按新旧墨迹宽度清除，`stale_pixels` 为 0）；`TightTextState`（`new_tight_text_state`：变色时清除超出行的墨迹，`stale_pixels` 为 0）；`ShadowMoveState`（`new_shadow_move_state`：悬停移动阴影、滚出裁剪、隐藏阴影，损坏面积小于半窗且与全量一致，`left_px`/`above_px` 随移动与扩散变化）；
- **自定义绘制**：`CustomPaintState`（`new_custom_paint_state`：只有 revision 变化、方块进入或离开区域时才重画，`painted`/`reset_painted`）；
- **并行条带**：`StripParallelState`（`new_strip_parallel_state(rows, cols, threads)`：按行切条带，串行与多线程像素逐点一致，条带不重叠且覆盖全部行，`identical`/`covered_rows`/`strips`）；
- **验证**：新增示例 `packages/lxui/examples/stage8_partial_parallel/`（`partial_parallel=ok`，覆盖 13 组断言）与 `crates/lx/tests/lxui.rs::stage8_partial_parallel_ports_cpui_partial_and_parallel_assertions` 回归；
- 边界：本模块最初以纯状态机模拟像素缓冲与脏区/条带划分；阶段 0 已补格式适配与盘点（见 §7.181），阶段 1 已把六个增量重绘状态改走真实 `Bitmap`/`raster`/`damage`（见 §7.182），阶段 4 已把 `StripParallelState` 条带并行改走真实 `Bitmap` 分条带光栅（见 §7.185）；阶段 5 补离屏 `render_frame_cached` 与 `present_frame_rgba` 窗口端到端冒烟（见 §7.186）。

### 7.181 真实渲染接入阶段 0 基线（模拟像素格式 ↔ 预乘 RGBA8 转换 / 像素 diff / 模拟模块盘点）

真实渲染栈已具备（`bitmap` 预乘 RGBA8、`raster`、`paint`、`damage`，Linc 已走 `render_frame_cached → render_widget → present_frame_rgba`），阶段 8 中仍用模拟像素/脏区的模块如下：

| 模块 | 模拟内容 | 像素格式 | 真实化阶段 |
| --- | --- | --- | --- |
| `partial_parallel.lx` | `Canvas`、`ReusedBitmapState`、`PartialSceneState`、`SqueezedTextState`、`TightTextState`、`ShadowMoveState`、`CustomPaintState` | `u32`（不透明 `0xRRGGBB` / 透明 `0xAARRGGBB`） | 阶段 1（已完成，见 §7.182） |
| `partial_parallel.lx` | `StripParallelState` 条带并行光栅 | 同上 | 阶段 4（已完成，见 §7.185） |
| `widgets.lx` | `BitmapData`/`BitmapState` 位图缩放（最近邻/覆盖面积平均） | `u32` 打包 `0xRRGGBBAA`，输出 `0xRRGGBB` | 阶段 2（已完成，见 §7.183） |
| `api.lx` | `CanvasRecordState` 画布记录与 `faded_canvas_pixel` 半透明混合 | 硬编码 560×100 画布 `i64` 像素 | 阶段 3（已完成，见 §7.184） |
| `damage.lx` / `lxpf::present` | 离屏帧缓存与窗口呈现端到端冒烟 | 真实预乘 RGBA8 `Bitmap` → `present_frame_rgba` | 阶段 5（已完成，见 §7.186） |

- **格式适配**：`bitmap.lx` 新增 `bitmap_from_argb`（`0xAARRGGBB` 直线 alpha → 预乘 RGBA8）、`bitmap_from_rgb`（`0xRRGGBB` 不透明）、`bitmap_to_argb`、`bitmap_to_rgb`（预乘 RGBA8 → 直线/不透明 `u32`）、`bitmap_diff_count`（差异像素数，尺寸不同按较大面积计）、`bitmap_diff_rect`（差异包围矩形，尺寸不同按整张变化）；
- **画布互转**：`partial_parallel.lx` 新增 `Canvas::to_bitmap(opaque)` 与 `canvas_from_bitmap(bmp, opaque)`，不透明画布走 `0xRRGGBB`、透明画布走 `0xAARRGGBB`；
- **验证**：新增示例 `packages/lxui/examples/stage8_render_baseline/`（`render_baseline=ok`，覆盖预乘/往返/diff/尺寸不一致/Canvas 互转）与 `crates/lx/tests/lxui.rs::stage8_render_baseline_converts_pixels_and_diffs_bitmaps` 回归；
- 后续阶段按上表逐模块把模拟像素/脏区断言改走真实 `Bitmap`/`raster`/`paint`/`damage`。

### 7.182 真实渲染接入阶段 1 增量重绘真实化（真实 Bitmap + raster 绘制 / 像素 diff 脏区 / 透明 alpha 保持）

把 `partial_parallel.lx` 中六个增量重绘状态从模拟 `Canvas` 改为真实预乘 RGBA8 `Bitmap` + `raster::fill_rect` 绘制：部分帧复制上一帧后只重画脏矩形，全量帧独立渲染，逐像素比较走 `bitmap_diff_count`/`bitmap_diff_rect`。

- **辅助能力**：`bitmap.lx` 新增 `bitmap_clone`（独立像素缓冲复制）；`damage.lx` 新增 `bitmap_damage(prev, cur)`（差异像素数）与 `bitmap_damage_rect(prev, cur)`（差异包围矩形）；
- **状态真实化**：`ReusedBitmapState`（1×1 真实位图，`pixel` 读真实像素）；`PartialSceneState`（`prev`/`cur` 为真实 `Bitmap`，脏区清除/重画走 `fill_rect`，透明背景用 `set_pixel(Color::transparent())` 保持 alpha；新增 `pixel`/`alpha`/`damage_rect`/`has_damage_rect`，`matches_full` 走 `bitmap_damage == 0`）；`SqueezedTextState`/`TightTextState`（真实位图 + `bitmap_damage` 计残留，新增 `pixel`）；`ShadowMoveState`（真实位图 + `bitmap_damage`，`left_px`/`above_px` 读真实像素，新增 `pixel`）；`CustomPaintState`（真实 8×6 位图，脏时 `fill_rect` 重绘，`pixel` 读真实像素）；
- **保留**：`Canvas`/`new_canvas`/`Canvas::to_bitmap`/`canvas_from_bitmap` 保留供阶段 0 示例使用；`StripParallelState` 属阶段 4 未改；
- **验证**：`examples/stage8_partial_parallel/` 保留原有 13 组语义断言，并新增真实像素值（按钮/复选框/输入框/深色/透明 alpha/阴影/文字/自定义绘制）、脏区包围矩形（悬停帧 `(4,4,12,5)`）与透明 alpha 断言；`crates/lx/tests/lxui.rs::stage8_partial_parallel_ports_cpui_partial_and_parallel_assertions` 回归通过。

### 7.183 真实渲染接入阶段 2 位图缩放真实化（真实 Bitmap + paint 采样 / 最近邻与面积平均语义保持）

把 `widgets.lx` 的 `BitmapData`/`BitmapState` 位图缩放从手写模拟采样改为真实预乘 RGBA8 `Bitmap` + `paint` 图像采样路径，最近邻与覆盖面积平均的输出像素与现有断言保持一致。

- **采样入口**：`paint.lx` 新增 `paint_bitmap_scaled(src, out_w, out_h, sampling)`——白底真实位图，按 `ImageFit::Fill` 走 `paint_decoded_image` 的 `ImageScale::Nearest`/`Area` 等采样；
- **位图数据**：`BitmapData` 在保留 `0xRRGGBBAA` 像素打包（`pixel` 语义不变）的同时持有真实 `Bitmap`（`bitmap_from_rgba` 逐像素写入 `Color::from_u8` 预乘位图）；
- **缩放**：`bitmap_draw_nearest` 走 `paint_bitmap_scaled(..., ImageScale::Nearest)`、`bitmap_draw_averaged` 走 `ImageScale::Area`，结果经 `bitmap_to_rgb` 转回 `0xRRGGBB`；`BitmapState::scaled_colors` 沿用最近邻真实路径；
- **验证**：`examples/stage8_widgets/` 保留原有位图尺寸校验/未变不重绘/最近邻红绿分布/3→2 平均 `0x55`/4×4 棋盘 `0x80`/半透明红合成白底 `0xff7f7f`/滚动平均断言，并补充最近邻逐像素位置断言；`crates/lx/tests/lxui.rs::stage8_widgets_ports_cpui_widgets_assertions` 回归通过。

### 7.184 真实渲染接入阶段 3 画布记录真实化（Widget::canvas + on_paint + render_widget / 未变跳过重绘）

把 `api.lx` 的 `CanvasRecordState` 与 `faded_canvas_pixel` 从硬编码 `i64` 像素/公式改为真实 `Widget::canvas` + `on_paint` + `render_widget` 与真实 `Bitmap` 半透明合成：

- **画布记录**：`CanvasRecordState` 持有真实渲染位图（600×140 窗口，画布在 `(20,20)` 起 560×100，`on_paint` 回调先铺 `0x101418` 背景再按当前值填绿色进度）；`pixel(x,y)` 读取真实位图像素（越界回退背景色）；
- **未变跳过重绘**：首帧渲染一次（`repaint=false`、`damaged=0`）；值未变帧跳过 `render_widget` 且 `damaged=0`；值变化帧重新渲染并以 `bitmap_damage_rect` 的真实差异包围矩形面积计 `damaged`；新增 `render_count()` 供断言；
- **半透明混合**：`faded_canvas_pixel` 在 1×1 真实位图上用 `blend_pixel` 把红色按 `opacity` 合成到 `0x101418` 背景，再经 `bitmap_to_rgb` 读回；`opaque` 仅在满不透明时保留低位标记，0.5 混合得 `0x870a0c`、满不透明得 `0xff0000`/`0xff0001`；
- **验证**：`examples/stage8_api/` 保留原有 14 组断言，并补充首帧/未变/变化帧渲染次数、半透明真实像素值断言；`crates/lx/tests/lxui.rs::stage8_api_ports_cpui_api_assertions` 回归通过。

### 7.185 真实渲染接入阶段 4 并行条带真实化（真实 Bitmap 分条带 spawn_thread 光栅 / 共享缓冲约束）

把 `partial_parallel.lx` 的 `StripParallelState` 从模拟 `Canvas` 改为真实预乘 RGBA8 `Bitmap` 分条带并行光栅，串行与并行结果逐像素一致：

- **串行基线**：`serial` 为真实 `Bitmap`，按行逐像素走 `raster::fill_rect`（`fill_px`）绘制；
- **并行条带**：按 `rows * t / strips` 切条带，每条 `spawn_thread` 线程各自渲染独立条带 `Bitmap`（只写自己的缓冲），主线程 `await` 后用 `Bitmap::composite` 拼进整张 `parallel` 位图；`covered_rows` 累计条带行数，`identical` 走 `bitmap_damage == 0`；
- **lx 共享缓冲约束**：`spawn_thread` 按值捕获、可变捕获报 E0503，不能把同一个 `&mut Bitmap` 交给多条线程并发写；因此采用「每线程独立条带位图 + 主线程拼接」，不共享可变像素缓冲；
- **新增 getter**：`diff_pixels()`（真实 `bitmap_damage` 差异像素数）、`pixel(row, col)`（并行真实像素 `0xRRGGBB`）、`serial_pixel(row, col)`（串行真实像素）；
- **验证**：`examples/stage8_partial_parallel/` 保留原有条带覆盖/一致性断言，并补充串行与并行 `diff_pixels == 0`、条带边界行（row 10）真实像素 `72` 与首尾像素一致断言；`crates/lx/tests/lxui.rs::stage8_partial_parallel_ports_cpui_partial_and_parallel_assertions` 回归通过。

### 7.186 真实渲染接入阶段 5 窗口端到端冒烟（离屏 render_frame_cached + present_frame_rgba）

补 lxui 离屏帧缓存入口与 lxpf 窗口呈现的端到端冒烟，不依赖 linc 即可回归「渲染 → 像素 → 送帧」主路径：

- **离屏帧缓存**：`damage.lx` 新增 `render_frame_cached(root, width, height, theme, scale, state, bmp)`——按逻辑尺寸与倍率计算像素尺寸，尺寸变化时重建 `Bitmap::filled(..., theme.background)`，求解布局后调用 `render_frame` 走既有 damage 跳过逻辑，返回 `FrameOutput`；
- **lxui 冒烟**：新增示例 `packages/lxui/examples/stage8_window_e2e/`（`window_e2e=ok`），覆盖首帧全量重绘并输出真实像素、未变帧 `redrawn=false`/`damaged=0` 且 `bitmap_damage == 0`、控件变色增量重绘更新像素、窗口尺寸变化全量重绘并重建位图；
- **窗口呈现冒烟**：新增示例 `packages/lxpf/examples/window_e2e/`（`window_e2e=ok`），把 `render_frame_cached` 产出的 `bmp.pixels` 经 `present_frame_rgba` 送入真实窗口（macOS 返回 0，其余平台 stub 返回 -1），并验证 null 窗口/缓冲不足/stride 过小均返回 -1、`clear_frame`/`window_destroy` 返回 0；
- **验证**：`crates/lx/tests/lxui.rs::stage8_window_e2e_cached_frames_draw_and_skip` 与 `lxpf_window_e2e_presents_lxui_frame` 回归通过；`packages/lxpf/present.lx` 注释指向端到端示例。

### 7.187 平台字体族、比例字宽与 em 口径字形（Linc 对齐 Winc 默认字体）

为让 Linc 的界面比例字体（SF Pro 13）与编辑区等宽字体（SF Mono 13）既清晰又与 Winc 字距/字号一致，lxui 在既有字形注册接口上补齐三件事（未注册时行为与原实现完全一致）：

- **比例前进宽度表**（`font.lx`）：新增 `ProportionalAdvanceEntry` 与 `register_proportional_advance(cp, ratio)`/`proportional_advance_ratio`/`clear_proportional_advance_table`/`proportional_advance_table_len`（ratio = 该码点 advance / em），以及全局口径 `set_text_mono_metrics`/`get_text_mono_metrics`；`grapheme_advance` 在非等宽口径且表命中时返回 `size * scale * ratio`，否则保持原 0.6em/1.0em。`widget.lx::text_intrinsic` 对 `.mono()` 样式用 `defer` 临时切到等宽口径，结束恢复；`paint_text_styled`/`paint_rich_text` 按 mono 语义切换，`paint_codepoint` 末尾新增 `mono: bool`。
- **字形族**（`paint.lx`）：`GlyphEntry` 增 `family`（0 共享 / 1 界面比例 / 2 等宽）；新增 `register_glyph_family(cp, family, weight, italic, width, height, alpha)`、`has_platform_glyph_family`、`find_glyph_family`（按族精确查找，1/2 缺失回退共享族 0）。`paint_text` 默认按族 1 查字形，`paint_text_styled`/`paint_rich_text`/`paint_codepoint` 按 mono 选族 2 或 1。
- **em 口径字形与基线对齐**：`GlyphEntry` 增 `em_px`/`baseline_px`，新增 `register_glyph_em_family`/`register_em_glyph`。`em_px > 0` 时绘制按 `目标字号 / em_px` 缩放位图，并以 `0.86em` 为该字体的目标基线（`draw_y = y + cell_h*0.86 - baseline_px*scale`），使 13px 文本按真实 13px em 渲染，而不是把 ascent+descent 整条行盒压进 13px；`em_px == 0` 的旧字形仍走整图映射字号的原逻辑。
- **采样**：`paint_glyph_bitmap` 由最近邻改为 4×4 超采样 + 双线性插值，缩放后的平台字形边缘更平滑；`lookup_glyph` 在缓存缺失且无内置字形时触发宿主注入的 `glyph_provider`。
- **验证**：既有 `lxui` 118 项回归全绿（未注入比例表/em 字形时像素行为不变）；Linc `interaction_check=ok`；`lx run packages/linc -- --headless` 960×600 快照确认侧栏 SF Pro 比例字距、行高 24、编辑区 SF Mono Regular 13px 基线对齐，中文注释与字符串无白块。

### 7.188 局部重绘与裁剪快路径（脏矩形裁剪绘制 / 子树裁剪 / clip 直绘）

针对 Linc 插入符闪烁等「单节点变化触发整窗重绘」的慢帧，lxui 在既有 damage 判定之上补齐真正的局部重绘：

- **Bitmap 裁剪**（`bitmap.lx`）：`Bitmap` 增加半开裁剪矩形 `clip_x0/clip_y0/clip_x1/clip_y1`，`set_raw`/`blend_pixel`/`fill_solid_rect`/`composite` 全部遵守裁剪；提供 `in_clip`/`clip_empty`/`intersect_clip`/`reset_clip`。
- **裁剪绘制**（`paint.lx`）：新增 `paint_widget_clipped(bmp, root, tree, theme, scale, cx0, cy0, cx1, cy1)` 只绘制物理裁剪矩形内像素（节点树 + 覆盖层）；`paint_node` 对裁剪矩形外的子树按 `subtree_paint_bounds`（含阴影、文本溢出、祖先缩放/平移，Overlay 重置变换）整棵跳过；`style.clip && opacity>=1 && 无圆角` 走 `clip_direct` 直接收紧位图裁剪绘制，跳过离屏图层分配/合成，圆角或半透明裁剪仍走图层并与当前裁剪求交。
- **局部重绘**（`damage.lx`）：非全量帧收集变化节点新旧 ink 并集为脏矩形，外扩 2px 转设备像素，先以 `theme.background` 清脏区再 `paint_widget_clipped`；背景半透明时回退全量。`node_ink` 并入覆盖层（组合框候选/子菜单/菜单栏下拉/悬停提示）包围盒；`node_look`/`hash_style`/`hash_content` 补齐绘制相关 Widget 字段、字体字重/斜体/字族/缩放平移与 `Content::Menu` 标签。
- **验证**：`stage8_window_e2e=ok`、`stage8_demo` 输出不变、`interaction_check=ok`、`lxui` 118 项全绿；Linc 960×600 scale=2 每帧绘制 0~1ms、整帧 1~4ms，`慢图层` 与 `慢绘制明细` 不再出现。

### 7.189 窗口标题栏交通灯布局 API（`window_chrome.lx`）

为让宿主（Linc）把 macOS 系统交通灯与自绘顶栏按钮对齐，并把位置口径放进 UI 框架而非平台私有实现，新增纯 lx 模块 `packages/lxui/window_chrome.lx`（不依赖 lxpf）：

- **坐标口径**：内容区左上角为原点（x 向右、y 向下，逻辑点）；`x`/`y` 为关闭按钮外框左上角，`spacing` 为相邻按钮中心水平间距；按钮外框 `TRAFFIC_LIGHT_W=14`、`TRAFFIC_LIGHT_H=16`。默认布局 `x=7`、`y=6`、`spacing=20`（按钮中心 y=14）。
- **布局 API**：`TrafficLightLayout { x, y, spacing }`、`default_traffic_light_layout()`、`new_traffic_light_layout(x,y,spacing)`（spacing <= 0 或 NaN 回退 20）、`traffic_light_layout_centered_y(center_y)`（y = center_y - 8）、`traffic_light_layout()`（当前记录布局）；几何查询 `traffic_light_left(&layout,index)`、`traffic_light_center_x(&layout,index)`、`traffic_light_center_y(&layout)`、`traffic_light_aligned(&layout,center_y)`。
- **应用 API**：`set_traffic_light_applier(fn(f32,f32,f32): i32)`、`clear_traffic_light_applier()`、`has_traffic_light_applier()`、`set_traffic_light_layout(x,y,spacing): i32`、`set_default_traffic_light_layout(): i32`、`center_traffic_lights(center_y): i32`、`center_traffic_lights_at(x, center_y, spacing): i32`。applier 与 `log.lx` 同款宿主注入；未注入时仍记录目标布局并返回 -1，便于纯 UI 测试与跨平台占位。applier 不携带窗口句柄（lx 的 `Ptr<()>` 非 Copy，纯 lx 层跨层传句柄会 move/借用冲突），宿主以 `lxpf::window::window_set_traffic_lights_current` 这类单主窗口入口桥接。
- **示例与回归**：新增 `packages/lxui/examples/stage8_window_chrome/` 覆盖默认布局坐标（left 7/27/47，center x 14/34/54，center y 14）、`traffic_light_layout_centered_y(18)`、`traffic_light_aligned(18)`、未注入返回 -1 但记录布局、mock applier 收到 (x,y,spacing) 与返回码、`center_traffic_lights(18)`、`center_traffic_lights_at(12,36,22)`、spacing 0/负数回退 20、默认恢复、清空 applier 后返回 -1；输出 `window_chrome=ok`，由 `crates/lx/tests/lxui.rs::stage8_window_chrome_layout_and_applier` 回归。
### 7.190 字形预缩放缓存按字形身份建键与失效（等宽 `i`/`l` 实心粗条修复）

PROGRESS 293 引入 `glyph_scaled_cache` 时键只有（码点, 目标字号桶），而同一码点在不同字体族/字重/斜体下是不同字形：Linc 侧栏/标签先渲染 `main.lx` 会把界面比例字体（SF Pro，family 1）的 `i`/`l` 预缩放位图写入缓存，编辑区等宽文本（SF Mono，family 2）随后命中同一缓存，把窄比例字形按整格宽度拉伸，`i`/`l` 的细竖笔变成实心高亮条（`i` 的圆点被并进竖条）；`clear_glyph_cache` 与字形覆盖注册/淘汰也未失效预缩放缓存，斜体快路径还未应用 `shear`。

- **缓存键**（`paint.lx`）：`ScaledGlyph` 与 `glyph_scaled_index`/`rasterize_scaled_glyph` 增 `family`/`weight`/`italic`，`paint_glyph_bitmap` 增 `family`/`weight` 参数并由 `paint_text_styled`/`paint_text`/`paint_codepoint`/`draw_glyph_at` 传入实际 `GlyphEntry` 的族/字重/斜体。
- **失效**：`clear_glyph_cache` 同时清空 `glyph_scaled_cache`；新增 `drop_scaled_glyph(cp, family, weight, italic)`，在 `register_glyph_em_family`/`register_color_em_glyph` 覆盖旧条目、`GLYPH_CACHE_MAX` 淘汰最旧条目时丢弃对应预缩放条目。斜体（`italic` 为真）不进入预缩放快路径（该路径不做切变），仍走 2×2 双线性 + 切变。
- **回归**：`packages/linc/examples/interaction_check/main.lx` 新增 `check_mono_glyph_families`（渲染 `iiiiiiii llllllll`，统计编辑行强亮像素，修复约 160、坏时约 328，阈值 240；旧缓存键下该断言失败）。同步 lxui README、PROGRESS 301、踩坑记录 `docs/pitfalls/linc-glyph-scaled-cache-family-v1.md`。
- **验证**：`interaction_check=ok`、无头快照 `main.lx` 编辑区 `i`/`l` 与慢路径视觉一致；`lxui` 118 项与六条门禁全绿。

### 7.191 `ui` DSL 绑定层补全与 `view.lx` 全量迁移（100% DSL）

为达成「UI 代码 100% 用 `ui` DSL 实现」（不手写 `Widget::*`/`Style::*`），补齐 `packages/lxui/dsl.lx` 绑定层并把 `packages/linc/view.lx` 全量迁移。

- **绑定层（`dsl.lx`）**：
  - 新增 `direction_base(direction?: str)`（`row` → `Style::row()`、`stack` → `Style::stack()`、其余 `Style::default()` 竖排基底）、`style_attrs(base, ...)`（通用样式属性：`w`/`h`/`w_fill`/`h_fill`/`bg`/`absolute`/`rounded`/`p`/`pl`/`pr`/`gap`/`left`/`top`/`right`/`offset_x`/`offset_y`/`justify_center`/`justify_self_center`/`items_center`/`overflow_hidden`/`mono`/`font_semibold`/`style`）、`widget_attrs(w, ...)`（`text_color`/`scroll_both`/`scroll_x`/`scroll_y`/`on_paint`）。`style` 作为逃生舱直接替换基底后再叠加其余属性。
  - 新增 `<container direction="row|stack" ...>`（通用容器盒，保留 `gap`/`p`）与 `<boxed .../>`（对应 `Widget::boxed(style)`，绝对定位背景片/插入符）；`row`/`column`/`stack`/`scroll`/`rich-spans`/`text`/`icon`/`canvas`/`painter` 统一接入上述通用属性。修复 `row`/`column`/`container` 的 `p`/`gap` 未透传；修复 `icon` 基底为 `Style::default().w(size).h(size)`（原 `w_fill()` 导致 widget 树 `w=Grow(10)` 与手写 `Widget::icon` 不一致）。
  - `<canvas w=... h=... on_paint="${fn}"/>` 直接挂自绘回调（`Widget::canvas(w,h)` + `on_paint`）；新增 `pub fn single(frag: Vec<Widget>): Widget` 把单根 `ui` 片段解包成 `Widget`。
  - 布尔属性仍支持无值裸形式（`<container w_fill h_fill overflow_hidden>` 等）；`custom` 仍为占位逃生舱。
- **迁移（`packages/linc/view.lx`）**：51 处 `Widget::*` + 39 处 `Style::*` 全部改写为 `ui` 模板（`single(ui`...`)` 返回单根 / `ui` 片段 spread 作为子节点）；移除 `Style` 导入，仅保留 `boxed`/`canvas`/`container`/`icon`/`single` 等标签函数导入；`grep -E 'Widget::|Style::' packages/linc/view.lx` 仅剩注释。
- **语义保持验证**：端到端渲染 default/palette/light 三场景与迁移前 PNG 逐像素对比仅 324–348 像素差异，包围盒均为底部状态栏右侧 git 分支/时间戳区 `(560,381)-(639,392)`（非布局回归）；临时导出 widget 树指纹迁移前后完全一致（diff=0）。
- **示例与回归**：`packages/lxui/examples/dsl/main.lx` 增加 `<container direction="row" ...>`（含 `bg`/`rounded`/`p`/`pl`/`gap`/`overflow_hidden`/`absolute`/`left`/`top`/`offset_x`/`offset_y`/`mono`/`font_semibold` + `<boxed>` + `<icon text_color>`）、`<container style="${custom}">` 逃生舱与 `<canvas on_paint>`，新增 4 行输出（`dsl style dir=row ...` / `dsl style boxed ...` / `dsl style_escape ...` / `dsl canvas on_paint=true w=true`）；`crates/lx/tests/lxui.rs::dsl_demo_declarative_tags_bindings_and_layouts` 同步断言。

### 7.192 `style` 逃生舱覆盖全部 86 个 DSL 标签

§7.191 之后 `style` 只有 11 个通用样式标签支持，其余 75 个构造器标签（`button`/`text-input`/`list`/`dialog` 等）没有 `style` 形参，且 `<canvas>`/`<painter>` 算出的 `style_attrs` 未写回。本小节补齐并修复：

- **全部标签支持 `style`**：`dsl.lx` 新增 `select_style(style?: Style): Style`（未传回落 `Style::default()`）与 `with_style(w: Widget, style?: Style): Widget`（传了覆盖 `widget.style`，未传保持构造器默认）；75 个构造器标签全部补 `style?: Style` 形参。`radio`/`switch`/`image`/`custom` 直接把 `select_style(style = style)` 作为构造器样式实参；其余经 `with_style(w = Widget::xxx(...), style = style)`。至此 86 个标签（`span`/`single` 除外）全部支持 `style`。
- **语义**：通用样式标签（`container`/`row`/`column`/`stack`/`boxed`/`scroll`/`rich-spans`/`text`/`icon`/`canvas`/`painter`）沿用 §7.191——`style` 作为基底，其余标签属性逐项叠加；构造器标签（`button`/`text-input`/`radio` 等）——`style` 直接覆盖构造器的默认样式（如 `button` 默认 `w_fill/rounded(6)/h(32)`），未传时完全保持默认。需要保留构造器默认尺寸时在自定义 `Style` 里显式写回即可。
- **`<canvas>`/`<painter>` 修复**：此前函数内 `let st = style_attrs(...)` 未用到，`bg`/`rounded`/`style` 等属性被静默丢弃；现改为基底 `Style::default().w(w).h(h)`（保留默认尺寸）并通过 `Widget { style: st, ..Widget::canvas(w, h) }` 写回，通用样式属性与 `style` 均生效。
- **示例与回归**：`packages/lxui/examples/dsl/main.lx` 新增 `<button>`/`<text-input>`/`<radio>` 带 `style` 覆盖（输出 `dsl style_tags button=true/true input=true radio=true`），`<canvas>` 增加 `bg`/`rounded` 断言（输出 `dsl canvas on_paint=true w=true bg=true rad=3`）；`crates/lx/tests/lxui.rs::dsl_demo_declarative_tags_bindings_and_layouts` 同步断言。

### 7.193 HUD 实时 FPS 组件（`hud.lx`）

为让应用壳在不挤压布局的前提下显示实时帧率，新增纯 lx 模块 `packages/lxui/hud.lx`（不依赖 lxpf/平台层）：

- **统计（`HudState`）**：`hud_state_new()` 默认 500ms 统计窗口 + 12ms 最小帧间隔（`hud_state_with(window_ms, min_frame_ms)` 可调，`window_ms <= 0` 回退 500、`min_frame_ms < 0` 回退 0），`hud_reset` 回到未采样；`hud_tick(state, now_ms)` 每帧记录一次宿主单调时间戳（`now_ms >= last_frame_ms + min_frame_ms` 才计帧，避免高频输入事件把事件循环轮次虚算成帧；时钟回退直接重开窗口不产生负值）；窗口满时 `fps = window_frames * 1000 / elapsed`，刷新整数文本 `"N FPS"`（`hud_format_fps`，NaN/负数按 0、上限 9999），并**仅当显示整数变化时返回 true** 供宿主触发重绘；首窗口完成前显示 `-- FPS`（`HUD_PENDING_TEXT`），`hud_measured` 表示是否已有实测值；`hud_tick_now` 以 `monotonic_ms()` 为时间戳的快捷入口。
- **内嵌（`hud_embed`/`hud_embed_state`）**：返回流式胶囊节点，直接放进任意容器的 children 像普通子节点一样参与排布（占据自身位置）；胶囊样式 `hud_style(theme)`：行向、垂直居中、高 `HUD_HEIGHT=22`、水平内边距 `HUD_PAD_X=8`、圆角 `HUD_RADIUS=6`、等宽 `HUD_FONT_SIZE=11` 文字、主题适配半透明底色（`background.mix(foreground, 0.10).alpha(0.92)`）+ 细边框 `border.alpha(0.9)`。
- **悬浮（`hud_overlay`/`hud_overlay_state`/`hud_overlay_top_right`）**：胶囊样式叠加 `absolute().right(right).top(top)` 并 `ignores_pointer(true)`，放进 stack/overlay 容器即按距父容器右/上边缘定位（默认 `HUD_DEFAULT_RIGHT=8`/`HUD_DEFAULT_TOP=7`）：不参与流式布局、不挤压其他区域、不拦截下方控件的指针命中。
- **示例与回归**：新增 `packages/lxui/examples/hud_demo/` 覆盖初始占位/格式取整与钳制、50 FPS（20ms 间隔、1s 窗口 50 帧 → `50 FPS` 且窗口满返回变化、稳态不变不标记变化）、20 FPS 掉帧、每 1ms 高频调用被节流在 82–84fps、时钟回退非负、内嵌容器占位且兄弟节点下移、stack 内右上角悬浮底层内容保持整窗不被挤压/忽略指针/像素绘制且远端背景不变；输出 `hud_demo=ok`，由 `crates/lx/tests/lxui.rs::hud_demo_covers_fps_embed_and_overlay` 回归。Linc 侧接入见 Winc 复刻设计稿 §46。

### 7.194 `<hud>` DSL 标签绑定（`dsl.lx`）

- **标签**：`packages/lxui/dsl.lx` 新增 `pub fn hud(...)`，`ui` 模板 `<hud>...</hud>` 映射到此函数；标签总数由 86 增至 87（84 基础标签 + 2 富文本扩展 + 1 HUD 扩展），全部标签继续支持 `style` 逃生舱。
- **属性**：`text`（`text?: str`）优先，否则取纯文本子节点（`content~: str`），都为空时显示 `HUD_PENDING_TEXT`（`-- FPS`）；`theme?: Theme` 缺省 `Theme::dark()`；`overlay~: bool = false` 默认内嵌流式排布（调 `hud_embed`），为 true 时调 `hud_overlay` 并叠加 `.absolute().right(right).top(top)` 悬浮（`right`/`top` 默认 8/7，与 `HUD_DEFAULT_RIGHT`/`HUD_DEFAULT_TOP` 一致，忽略指针、不挤压布局）；其余通用样式属性 `w/h/w_fill/h_fill/bg/absolute/rounded/p/pl/pr/gap/left/offset_x/offset_y/justify_center/justify_self_center/items_center/overflow_hidden/mono/font_semibold` 与 `style` 叠加生效。
- **用法**：在 `ui` 模板中写 `<hud>40 FPS</hud>` 放在任意容器作为普通子节点；写 `<hud text="60 FPS" theme="${t}" overlay right="12" top="5"/>` 放在 stack/overlay 容器，或直接 `use lxui::dsl::hud` 后按自由函数调用。默认值直接用字面量 8/7 与 `"-- FPS"`，不在跨模块默认参数/函数体中引用 `@hud` 常量（见 `docs/pitfalls/lx-imported-const-default-param-v1.md`）。
- **示例与回归**：`packages/lxui/examples/hud_demo/main.lx` 新增 DSL 断言：`<hud>40 FPS</hud>` 放进 column 后占位高度为 `HUD_HEIGHT=22` 且宽度 > 0；`<hud text="60 FPS" theme=... overlay right="12" top="5" rounded="8"/>` 放进 stack 后底层内容保持整窗 320×200 不被挤压、HUD 位于 `y=5` 且右边缘 `=320-12`、高度 22、`ignores_pointer=true`；输出 `hud_demo=ok`，由 `crates/lx/tests/lxui.rs::hud_demo_covers_fps_embed_and_overlay` 回归。Linc `view.lx::build_shell_hud` 改用 `<hud .../>` 编写，行为与像素回归不变（`interaction_check::check_hud_overlay` 通过）。同步 lxui/linc README 与 Winc 复刻设计稿 §46。

### 7.195 `<transition>` 声明式属性过渡（`transition.lx` + `motion.lx` + DSL 标签）

为让 `ui` DSL 能声明式表达属性过渡（如面板展开/收起、淡入、滑动，参见 Winc 复刻设计稿 §41 的侧栏折叠动画），新增 lxui 属性过渡内核与 `<transition>` 包裹标签；不改编译器的 `ui` 模板实现（标签即 `dsl.lx` 自由函数，零编译器改动）。

- **DSL 语法（`packages/lxui/dsl.lx::transition`）**：`<transition prop="width" duration="180ms" easing="ease-in-out">单子节点</transition>`。`prop` 为逗号/空白分隔的可动画属性白名单（`all` 全部，`none`/缺省/全未知名 = 无过渡），支持 `width`/`height`/`p`/`pl`/`pr`/`gap`/`left`/`top`/`right`/`offset_x`/`offset_y`/`rounded`（别名 `radius`）/`opacity`/`bg`（别名 `background`）/`scale`/`translate_x`/`translate_y`；`duration` 为毫秒数字或 `ms`/`s` 后缀（缺省 180ms，负数按 0）；`easing` 为 `linear`/`ease-in`/`ease-out`/`ease-in-out`（缺省且未知回落 `ease-out`）；`key` 给出子节点稳定 `Widget.key`（路径 id 随兄弟位置变化时保住动画身份）。标签只给子节点挂 `Widget.transition: TransitionSpec?`，不产生额外布局节点；多子节点按默认竖排容器包一层（推荐单子节点）；空子节点兜底 `boxed`。标签总数 87→88，全部标签继续支持 `style` 逃生舱。
- **纯计算内核（`packages/lxui/transition.lx`）**：`TransitionSpec { props: u32, duration_ms: f32, easing: TransitionEasing }`（copy）、属性位常量 `TRANSITION_PROP_*` 与 `TRANSITION_ALL = 131071`（17 个属性位）；`transition_parse`/`transition_duration_parse`/`transition_easing_parse`/`transition_easing_apply`；`transition_style_props_equal(a, b, props)` 只比较白名单字段；`transition_blend_style(from, to, target, t, props)` 以本帧目标 `target` 为底、白名单字段按 `from→to` 插值（颜色四通道线性混合含 alpha 淡入淡出、圆角四角、padding 四边、inset 经 `Inset.dup` 改写、offset 元组分量）。非数值形态直接到期：`width`/`height` 仅两端 `Sizing::Fixed` 才插值（`Fit`/`Grow`/`Percent` 取目标）、`left`/`top`/`right` 仅两端都显式值才插值否则取目标。缓动三条三次曲线：`linear=t`、`ease-in=t³`、`ease-out=1-(1-t)³`、`ease-in-out` 与 Linc 侧栏折叠同式（`t<0.5 ? 4t³ : 1-(-2t+2)³/2`）。
- **跨帧状态与推进（`TransitionState`/`TransitionTrack` + `motion.lx::apply_transitions`）**：`TransitionState { tracks, last_ms, has_time, dt_ms, frame }` 由宿主持有；`apply_transitions(state, root, now_ms, motion) -> bool` 先按 `now_ms` 算帧间隔（首帧 0，时间回退不产生负 dt；同帧重复调用不重复推进），先序遍历 Widget 树并按与 `layout.lx` 相同规则派生节点 `Id`（`Id::root()` → 子节点 `Widget.key` 或兄弟序号），对挂了 transition 的节点按 `(id)` 维护 `from`/`to` 样式快照与 `progress`：
  - 首帧登记轨道并直接落终态（不播入场动画）；
  - 白名单字段目标值与上一目标不同 → 从**当前显示值**（按旧缓动/旧进度混合结果）起步重新补间（支持中途反向打断），改值那帧保持旧值，下一帧起按 dt 推进；
  - 中间态用 `transition_blend_style` 改写 `Widget.style`（因 `width`/`gap`/`offset` 等影响布局，必须在 layout **之前**调用并改写值树；区别于 `apply_states` 在布局后混合 hover 外观）；终态不写值树（根样式即目标值，避免多余重排）；
  - 返回 `true` 表示仍有 `progress < 1` 的轨道，宿主据此继续请求下一帧（如 `state.repaint = true` 或 Linc 的 `render_needed`）；`motion=false` 或 `duration_ms <= 0` 立即落到目标且不活跃；
  - 本帧未出现的轨道（节点被移除、条件分支消失或不再声明 transition）帧末删除；节点在兄弟间移动时路径 id 改变会重建轨道，需要保身份时写 `key`；
  - 未挂 `transition` 的节点不查表零开销；`transition_is_active`/`transition_track_count` 供宿主与测试查询。
- **与既有状态动画的分工**：`dispatch.lx::apply_states` + `InputState.anims` 继续负责 hover/active/focus/span-hover 的 `Look` 外观混合（布局后、受 `MotionEffect::Feedback` 控制）；`<transition>` 负责声明值变化驱动的属性补间（布局前、由宿主传 `motion`）。同一字段不要在两边重复声明；`apply_states` 仍叠加在过渡结果之上。本版不自动接入 `run_stable`/`run_stable_themed`，宿主按 `build → apply_transitions → layout → dispatch → 绘制` 顺序调用（示例 `transition_demo`、`crates/lx/tests/lxui.rs::transition_demo_covers_dsl_implicit_animation` 即此流程）。
- **示例与回归（`packages/lxui/examples/transition_demo/`）**：覆盖 prop/duration/easing 解析与默认值、`none`/未知属性/普通标签无过渡、200ms linear 宽度过渡（首帧 100、改值帧保持 100、中点 150、终点 200、同帧重复调用幂等）、中途反向打断（200→100 到 150 时改回 200 → 150→175→200）、背景色 100ms 线性过渡（改值帧黑、中点 50% 灰、像素采样 0.4..0.6、终点白）、属性白名单过滤（只过渡 width 时 bg 立即生效且只改 bg 不启动动画）、opacity/scale/translate_x（经 `style` 逃生舱）、gap/offset/rounded/padding/inset left/top/right、height 经布局 rect 验证、`motion=false` 与 `duration=0` 立即到位、节点移除后轨道清零、多子节点包装/空子节点/`key` 换位后复用同一轨道；输出 `transition_demo=ok`，由 `crates/lx/tests/lxui.rs::transition_demo_covers_dsl_implicit_animation` 回归。
- **边界与后续**：不做节点进入/退出（条件渲染增删）动画、`delay`、同节点按属性分别配置时长/缓动（可嵌套多个 `<transition>`）；无内置主题 `MotionEffect` 新类别（`motion` 布尔由宿主按主题/系统减动效开关传入）；`opacity`/`scale`/`translate_*` 需经 `style` 逃生舱设置（DSL 通用属性未暴露）；Linc 侧栏折叠是"一个 progress 同步驱动多节点多属性 + 阈值淡出"的复合联动，暂保持 `sidebar_progress` 驱动不迁移（见 Winc 复刻设计稿 §41），单节点场景可直接用 `<transition>`。

### 7.196 `<canvas revision>` 画布内容修订号（`drawing_revision`）

`<canvas on_paint>` 生成的 `Content::Drawing { width, height, revision }` 此前 `revision` 恒为 0，`damage.lx::hash_content` 只按宽高与 `revision` 计算节点哈希，回调内部数据变化不会产生 damage（帧缓存判定无变化跳过绘制与送帧），Linc 终端自绘因此无法随输出刷新。

- **API**：`packages/lxui/widget.lx` 新增 `Widget::drawing_revision(r: u64): Widget`，仅改写 `Content::Drawing.revision`（非画布内容为无操作）；`packages/lxui/dsl.lx::canvas` 新增可选参数 `revision?: u64`（缺省 0），构造 `Widget { style: st, ..Widget::canvas(w, h).drawing_revision(rev) }`。
- **语义**：修订号由宿主/回调维护，内容变化时递增即可触发 damage 重绘；内容未变保持同值则帧缓存继续跳过绘制（空闲帧零开销）。值不参与绘制本身，只参与 damage 哈希。
- **回归**：Linc `interaction_check::check_terminal_island` 断言可见终端首帧 `damaged>0`、空闲帧 `damaged==0`、`terminal_feed` 后 `damaged>0`。

### 7.197 `<transition>` 入场/退场动画（方案甲：`prev` 交接 + 退场幽灵）

§7.195 v1 边界遗留的节点进入/退出（条件渲染增删）动画在 v2 补齐。方案比较：甲 = 宿主保留上一帧根值树 `prev`，`apply_transitions(state, prev, root, now_ms, motion)` 在布局前从 `prev` 取出消失节点整棵子树插回当前树原位当幽灵；乙 = 在 `TransitionState` 里保存上帧节点快照（需克隆样式/子树）；丙 = 靠宿主传「上一帧是否存在」标记手工转发。用户选甲：零克隆、无跨帧快照，交互语义由 `Widget.ghost` 一线贯通。改动 8 个文件（`transition.lx`/`widget.lx`/`layout.lx`/`dsl.lx`/`motion.lx`/`dispatch.lx`/`accessibility.lx` + 示例）。

- **声明与解析（`packages/lxui/transition.lx`）**：`TransitionSpec` 由 `copy struct` 改为普通 struct（含 `Style`，新增 `dup()`），增加 `enter_mask`/`enter_style`/`exit_mask`/`exit_style`/`enter_duration_ms`/`exit_duration_ms`/`appear`，保留 `props`/`duration_ms`/`easing`。新增 `TRANSITION_KIND_PROP=0`/`TRANSITION_KIND_ENTER=1`/`TRANSITION_KIND_EXIT=2`；`TransitionTrack` 增加 `kind`（轨道类别）与 `mask`（实际参与插值的位图：入场用 `enter_mask`、退场用 `exit_mask`、普通用 `props`）。
- **`属性=值` 覆盖语法**：`transition_edge_parse(raw) -> (u32, Style)` 解析空白/逗号分隔的 `属性=值`，属性名复用可动画白名单（`width`/`height`/`p`/`padding`/`pl`/`pr`/`gap`/`left`/`top`/`right`/`offset_x`/`offset_y`/`rounded`/`radius`/`opacity`/`scale`/`translate_x`/`translate_y`），`bg`/`background` 接受 `#RGB`/`#RRGGBB`/`#RRGGBBAA`（`#` 可省，新增 `transition_edge_color_parse` 及十六进制半字节/字节解析辅助）；数值非法或未知属性忽略，`p`/`padding` 作用于四边、`rounded`/`radius` 作用于四角。`transition_edge_apply(base, edge, mask) -> Style` 把 `edge` 中被 `mask` 选中的字段叠到 `base` 上（入场起点/退场终点计算共用）。`transition_parse` 扩为 8 参 `(props, duration, easing, enter, exit, enter_duration, exit_duration, appear)`：`enter_duration`/`exit_duration` 未写回落 `duration`，`prop`/`enter`/`exit` 三者全空返回 `None`。
- **DSL 标签（`packages/lxui/dsl.lx::transition`）**：新增 `enter`/`exit`/`enter_duration`/`exit_duration`/`appear`（默认 `""`/`""`/`""`/`""`/`false`），与既有 `prop`/`duration`/`easing`/`key` 一起传给 `transition_parse`；标签数仍 88，不产生额外布局节点。
- **调用约定（`packages/lxui/motion.lx::apply_transitions(state, prev, root, now_ms, motion)`）**：宿主每帧 `build → apply_transitions(state, prev, root, now, motion) → layout → dispatch → 绘制`，帧末 `prev = root` 把当前根树移交给下一帧。`prev` 即上一帧根值树；同一逻辑帧只调用一次（函数会从 `prev` 摘除退场子树）。返回 `true` 表示仍有在途动画（含退场幽灵与未完成属性过渡），宿主据此续帧。
- **退场幽灵（`Widget.ghost` → `LayoutNode.ghost`）**：`transition_collect_exits` 扫描 `prev` 子节点，对当前树已不存在且声明了 `exit`（`exit_mask != 0`）的非幽灵节点，以 `Vec.remove(i)` 把整棵子树摘出（零拷贝、不 clone），记原父节点 id 与原下标；随后按原父节点 id/原下标用 `Vec.insert` 插回当前树（父节点已不在则丢弃幽灵并清理轨道），得到一个 `Widget.ghost=true` 的幽灵（`transition_mark_ghost` 递归置 `ghost=true`、`focusable=false`、`modal=false`、`closable=false`、`drag_payload=""`、`drop_target=false`）。幽灵正常参与 layout 与 paint，因此消失节点原占高度/间距随退场平滑收缩、兄弟节点随布局重排；布局节点带 `LayoutNode.ghost`。交互层把幽灵按禁用处理而不置 `disabled` 字段（避免叠加 `theme.disabled_opacity` 把渐隐做两次）：`dispatch.lx` 六处 `disabled = inh_disabled || w.disabled || w.ghost`、`hit_at`/`hit_at_pointer` 遇幽灵节点返回 `None`（整棵子树跳过）、`find_modal` 跳过幽灵、`dispatch` 在 `update_hover` 后用 `tree_id_is_ghost` 清除落在幽灵上的 `state.focus`；`accessibility.lx::extract_rec`/`extract_modal_rec` 对幽灵返回空树。
- **语义**：
  - **入场**：状态非首帧（`frame != 1`）或 `appear=true` 时，声明了 `enter` 且 `motion && enter_duration_ms > 0` 的首次出现节点，以 `from = transition_edge_apply(target, enter_style, enter_mask)`、`to = target` 建 `KIND_ENTER` 轨道（`mask = enter_mask`），起始帧把 `w.style` 置为 `from`；否则建稳态轨道直接落终态。状态首帧（`frame == 1`）默认不播入场（`appear` 缺省 false）。
  - **属性过渡**：沿用 §7.195；轨道目标比较用 `cmp_mask = props | old_mask`（在途）或 `props`（稳态），目标变化时从当前显示值（旧 `from`/`to`/旧进度/旧缓动按 `old_mask` 混合）重新起步，`kind=PROP`；入场中改目标保留 `| old_mask`，避免仍在插值的入场属性跳变。
  - **退场**：新退场从幽灵当前显示样式 `start` 补间到 `transition_edge_apply(start, exit_style, exit_mask)`（`from=start`、`to=终点`、`mask=exit_mask`、时长 `exit_duration_ms`、`kind=EXIT`），起点帧显示 `start`；推进中 `progress += dt / dur`，到 1 移除轨道并丢弃幽灵（不再插回），否则改写 `g.widget.style` 并刷新 `last_seen=frame`。`motion=false` 或 `exit_duration_ms <= 0` 不停留，直接移除不留幽灵；`motion=false` 时 `transition_collect_exits` 根本不摘幽灵。
  - **退场中途重入**：`prev` 中幽灵节点在当前树重新出现时，记录其当前显示样式 `TransitionReentry { id, style }` 并移除幽灵；当前树该新节点走「重入」分支：从该样式补间到新目标，`mask = props | enter_mask`，`enter_mask != 0` 用 `enter_duration_ms` 否则 `duration_ms`，`kind=PROP`，重入帧保持幽灵显示值不跳变；`mask == 0`/`motion=false`/时长 0 直接稳态。
  - **入场中途消失转退场**：入场在途节点消失时由 `prev` 摘出为幽灵，起点取该节点 `prev.style`（当前显示值，如 opacity 0.5），再按上面退场逻辑补间到 `exit` 终态。
  - **父子同带退场**：外层消失时整棵子树摘出为外层幽灵，`transition_walk_live` 对 `ghost` 返回 false 不再推进内层节点，内层轨道在帧末因 `last_seen != frame` 清理；仅最外层一条 EXIT 轨道，不产生嵌套幽灵。
  - **动效关闭与零时长**：`motion=false` 时在途入场/属性轨道当帧落终态并归还稳态轨道（不新建 ENTER，已有 EXIT/幽灵直接移除），`duration_ms <= 0` 同理；退场零时长直接移除不留幽灵。
  - **轨道清理**：帧末删除 `last_seen != frame` 的轨道；保留轨道若 `progress < 1` 也算 active。
- **示例与回归（`packages/lxui/examples/transition_demo/main.lx`，22 组断言）**：13 `enter`/`exit` 全覆盖解析（位图、`bg=#ff0000` alpha≈0.502、`enter_duration`/`exit_duration`、`appear`、回落 `duration`、全空 `None`、`bogus=1` 忽略、`transition_edge_parse("padding=4 rounded=6 bg=#abc")`）；14 入场（出现帧 opacity 0 / translate_y 8、200ms 中点 0.5 / 4、终点 1 / 0、保留一条轨道、新状态首帧直落终态）；15 `appear=true` 首帧入场；16 `bg` 入场红→紫→蓝；17 退场幽灵（3 节点、`nodes[1].ghost`、起点 rect 40/兄弟 y=40、中点高 20/opacity 0.5/兄弟 y=20、终点 2 节点/兄弟 y=0/轨道 0）；18 退场中途重入（保持 0.5 → 0.75 → 1、重入帧无 ghost）；19 入场中途消失转退场（0.5 → 0.25 → 移除、轨道 0）；20 父子同退（3 节点全幽灵、轨道 2→1、中点 0.5、终点 1 节点）；21 `motion=false` 入场立即到位、退场不留幽灵、`exit_duration="0ms"` 直接移除；22 幽灵不触发 `on_click`（dispatch Move/Press/Release 在 (10,10)，计数 0）。输出 `transition_demo=ok`，由 `crates/lx/tests/lxui.rs::transition_demo_covers_dsl_implicit_animation` 回归。
- **边界与已知问题**：仍不做 `delay`、同节点按属性分别配置时长/缓动（靠嵌套多个 `<transition>`）；退场依赖宿主按约定交接 `prev`（不交接等价于直接移除）；只有「父节点仍在当前树」的消失节点才出幽灵（整棵父节点消失则子树一并移除）；幽灵参与布局/绘制但交互按禁用、无障碍隐藏、命中测试跳过；`transition_demo` 在旧的默认缓存根 `~/.cache/lx` 下可能因跨包命名参数签名变化命中陈旧缓存导致生成 C 实参错位（本次验证用全新 `LX_CACHE_ROOT`，与 `docs/pitfalls/lx-imported-const-default-param-v1.md` 同类但触发在缓存层，排查结论待补充踩坑记录）。

### 7.198 非阻塞后台任务标准（`async_job.lx`）与 Linc Git 日志面板异步化

用户提出「耗时操作是否应该用异步或新线程避免卡死 UI」，比较三种方案：A = 事件循环中使用非阻塞子进程轮询（`proc_read(timeout=0)` + `proc_is_alive` 状态机）；B = `lxpf` 后台线程 + 结果队列；C = 继续同步仅加缓存。用户确认 **方案 A**，并要求把「UI 线程不做耗时操作」定为 `lxui` 标准（见 Winc 复刻设计稿 §59）。

- **标准模块（`packages/lxui/async_job.lx`，纯 lx、平台解耦）**：`AsyncJob { slot, generation, handle, output }`、`AsyncJobDone { slot, generation, state, output, error, exit_code }`、`AsyncJobs { jobs }`；常量 `ASYNC_JOB_RUNNING=0`/`ASYNC_JOB_DONE=1`/`ASYNC_JOB_FAILED=2`、`ASYNC_JOB_READS_PER_POLL=16`、`ASYNC_JOB_OUTPUT_LIMIT=8388608`。宿主通过 `set_process_backend(spawn_fn, read_fn, alive_fn, close_fn, terminate_fn)` 注入五个非阻塞钩子（`clear_process_backend`/`has_process_backend` 配套）；`async_jobs_submit(jobs, slot, generation, command)` 先取消同槽旧任务再非阻塞启动；`async_jobs_poll(jobs)` 每帧最多读 16 次非阻塞块，输出超限终止并标失败，子进程退出后 `close` 取退出码并产出一次完成事件；`async_jobs_cancel_slot`/`async_jobs_cancel_all` 取消不产生完成事件；`async_job_text(&done)` 完成时统一 UTF-8 解码，避免分块截断多字节。
- **标准约定**：UI 线程禁止阻塞等待子进程、大目录遍历、同步网络请求或休眠；每类耗时工作分配稳定 slot，每次请求递增 generation，UI 只应用代次匹配的结果；每帧 poll、有变化才重绘、有在途任务时缩短事件等待；退出时取消全部任务。宿主接入范式见 `packages/linc/async_proc.lx` + `editor.lx::poll_async_jobs` + `app.lx` 主循环。
- **平台适配（`packages/lxpf`）**：`process.lx` 新增 `proc_exit_code(proc): i32`（`platform.c::lxpf_proc_exit_code`：POSIX 在已 `reaped` 时返回 `exit_code`，未回收/Windows 返回 -1）；`read` 用现有 `proc_read(..., timeout_ms=0)` 非阻塞读取，`proc_is_alive` 非阻塞回收。
- **示例与回归**：`packages/lxui/examples/async_job_demo/`（假后端，含 `lx.toml`/`lx.lock`）覆盖中文分块 UTF-8、多帧存活、同槽覆盖取消、显式取消、非零退出码、`cancel_all`、无后端/spawn 失败，输出 `async_job_demo=ok`；`crates/lx/tests/lxui.rs::async_job_demo_covers_nonblocking_standard` 回归。
- **Linc 接入（Winc 复刻设计稿 §59）**：Git 日志面板分支/提交列表与提交详情改为异步（`git.lx` 提供命令构造与输出解析，`editor.lx` 管理 loading/error/generation 与 `poll_async_jobs`，`view.lx` 显示「正在加载提交…/正在加载提交详情…」）；打开面板立即返回、不再阻塞 UI 线程。

### 7.199 `<segmented-slider>` DSL 标签与 lxui 控件 DSL 强制规则

用户要求为分段滑块补充 `<segmented-slider>` DSL 标签，并给 `lxui` 增加规则：**只要是 UI 控件，都必须支持 `ui` DSL 使用方式**。

- **强制规则**：任何新增或对外暴露的 lxui UI 控件（凡构造/返回 `Widget` 或可直接放进界面树）必须与控件本体同一笔提交提供 `ui` DSL 用法——在 `dsl.lx` 提供同名 snake_case 自由函数（`kebab-case` 标签自动映射），覆盖常用配置并提供 `style` 逃生舱；带子项的控件提供对应 kebab-case 子标签与 `${vec}`/spread 动态列表支持；示例与回归覆盖 DSL 写法并同步文档。仅纯状态机/纯逻辑模块例外，一旦附带 `Widget` 构造必须补齐。规则已写入 `packages/lxui/README.md`「控件 DSL 规则（强制）」、`dsl.lx` 文件头与 `AGENTS.md`。
- **`<segmented-slider-item>` 子标签（`dsl.lx::segmented_slider_item`）**：`icon~`/`label~`/`content~` 默认空串，返回 `SegmentedSliderItem`；`label` 非空用 `label`，否则用纯文本子节点注入的 `content` 兜底，支持 `<segmented-slider-item icon="files"/>`、`<segmented-slider-item icon="git_branch" label="Git"/>`、`<segmented-slider-item>Git</segmented-slider-item>`。
- **`<segmented-slider>`（`dsl.lx::segmented_slider`，标签总数 88 → 90）**：`selected~` 缺省 0、`hover~` 缺省 -1、`items~`/`children~` 均为 `Vec<SegmentedSliderItem>` 且按「`items` 在前、子标签在后」拼接；几何属性 `item_w`/`item_h`/`gap`/`pad`/`icon_size`/`font_size`/`radius`/`thumb_radius`/`duration_ms` 传给 `segmented_slider_geom_new` 后逐项覆写（缺省 24/24/2/2/15/12/8/6/200），`geom?: SegmentedSliderGeom` 传入时忽略这些几何属性；`colors?: SegmentedSliderColors` 缺省由 `theme?: Theme`（缺省暗色）生成；`key~: u64` 缺省 0；`w`/`h`/`w_fill`/`h_fill`/`absolute`/`left`/`top`/`right`/`offset_x`/`offset_y` 经 `style_attrs` 叠加在基底上，`style` 未传时基底为控件默认外轨样式、传入时整体覆盖默认外层样式（与其他构造器标签口径一致）。
- **Linc 接入**：`packages/linc/view.lx` 左上“文件 / Git”切换从手写模块调用改为 `<segmented-slider>` DSL 标签（`selected`/`hover`/`items`/`item_w`/`item_h`/`gap`/`pad`/`theme`/`absolute`/`left`/`top`/`key` 均经标签属性传入，不再手工改写 Widget.style），行为与几何与原实现一致。
- **示例与回归**：`packages/lxui/examples/segmented_slider_demo/main.lx` 增补 DSL 断言（子标签图标/图标+文字/纯文本项、三项总宽 80/hover 层/滑块位置、`items="${vec}"`、几何属性、绝对定位、`geom`/`colors`/`style` 覆盖、默认空标签），输出 `segmented_slider_demo=ok`，仍由 `crates/lx/tests/lxui.rs` 回归。
- **边界**：DSL 属性中的 `Vec`/结构体表达式按值传入（如 `items="${vec}"` 会移动非 copy 的 `Vec`，复用需重新构造或传入辅助函数返回值）；`theme` 传入 `&Theme` 时需写 `${*theme}` 解引用以匹配 `Theme?`。


### 7.200 配置化表单控件（`form_control.lx`）与 Linc 设置面板接入

用户要求检查 Linc 设置面板的 input/select 是否已有 lxui 通用控件，若无则补充并支持配置化样式、让 Linc 直接引用，同时盘点 lxui 现有 UI 控件。

- **既有能力与缺口**：lxui 已有 `text-input`/`textarea`/`number-input`/`select`/`combobox`/`time-input` 等可编辑控件与对应状态机（`select.lx`/`combobox.lx`/`number_input.lx`/`controls.lx`），但其绘制走主题默认固定样式（`paint_input_box`/`paint_select`），没有面向宿主配置的样式结构，也没有把 select 下拉菜单作为通用控件输出；Linc 设置面板此前是手写搜索框、字体/方案下拉按钮与菜单项。
- **新增模块（`packages/lxui/form_control.lx`，纯函数视觉控件，不改动原有可编辑控件 dispatch）**：
  - `InputConfig`（`w`/`h`/`radius`/`border_w`/`pad_left`/`pad_right`/`gap`/`font_size`/`icon_size`/`bg`/`hover_bg`/`focus_bg`/`border`/`hover_border`/`focus_border`/`text_color`/`placeholder_color`/`icon_color`）与 `input_config_theme(theme)`；`input_box(config, text, placeholder, icon, hovered, focused)` 按状态取底色/边框，`focused` 优先于 `hovered`，`w <= 0` 走 `w_fill()`，`border_w <= 0` 不画边框。
  - `SelectConfig`（字段尺寸/对齐/状态底色/边框/文字/箭头/禁用态颜色 + 菜单 `menu_bg`/`menu_border`/`menu_border_w`/`menu_radius`/`menu_pad_x`/`menu_pad_y`/`option_h`/`option_pad_left`/`option_pad_right`/`option_radius`/`option_hover_bg`/`option_selected_bg`/`option_text`/`option_selected_text`/`option_trailing_color`/`option_font_size`/`option_trailing_size` 等）与 `select_config_theme(theme)`；`select_field(config, label, placeholder, hovered, open, focused, dimmed)` 支持右对齐紧邻箭头或两端对齐、箭头名/开合态颜色覆盖、`open` 优先取 `open_bg`、`dimmed` 取禁用态配色；`select_menu_width(config)`/`select_menu_height(config, count)` 给出菜单尺寸，`select_menu(config, labels, selected, hover, trailing)` 绘制面板外框与选项行（hover 行底色优先于选中底色，选中项可选显示尾注如“当前”）。
- **DSL 绑定（`packages/lxui/dsl.lx`）**：新增 `<input-box>`（`input_box(config?, style?)`）、`<select-field>`（`select_field(config?, style?)`）、`<select-menu>`（`labels~ = Vec::new()`, `selected~ = -1`, `hover~ = -1`, `trailing~ = ""`, `config?`, `style?`），`config` 缺省使用暗色主题默认配置；标签总数 90 → 93。
- **Linc 接入（`packages/linc/view/panels/settings.lx`）**：设置搜索框、字体选择框、键位方案选择按钮、占位下拉、字体菜单与方案菜单全部改为构造 `InputConfig`/`SelectConfig` 并调用 `input_box`/`select_field`/`select_menu`，保留原几何与命中逻辑（`packages/linc/settings.lx` 未改），视觉与交互与原手写版本一致（`interaction_check=ok`）。
- **示例与回归**：`packages/lxui/examples/form_control_demo/` 覆盖主题默认配置、字段逐项覆盖、hover/focus/open/dimmed 状态切换、菜单宽高/选中/hover/尾注、`input-box`/`select-field`/`select-menu` DSL 标签（含 `config="${...}"` 与 `labels="${...}"` 动态属性）及真实布局渲染，输出 `form_control_demo=ok`；`crates/lx/tests/lxui.rs::form_control_demo_covers_configurable_input_and_select` 回归。
- **现有 UI 控件盘点（分类）**：
  - 布局容器：`row`/`column`/`flow`/`grid`/`grid-cols`/`stack`/`container`/`boxed`/`card`/`resizable`/`scroll`/`overlay`/`separator`/`spacer`/`available-width`/`segmented`/`steps`/`breadcrumb`。
  - 文本/媒体/装饰：`rich-text`/`rich-spans`/`span`/`text`/`heading`/`title`/`icon`/`hud`/`image`/`avatar`/`badge`/`alert`/`kbd`/`skeleton`/`spinner`/`progress`/`empty`/`canvas`/`painter`/`segmented-slider`/`segmented-slider-item`/`custom`/`single`/`transition`。
  - 表单与输入组：`button`/`toggle`/`toggle-group`/`checkbox`/`radio`/`radio-group`/`switch`/`slider`/`range-slider`/`color-picker`/`number-input`/`text-input`/`textarea`/`select`/`combobox`/`date-picker`/`date-range-picker`/`calendar`/`time-input` 及新增 `input-box`/`select-field`/`select-menu`。
  - 导航/数据/反馈/浮层：`tabs`/`sidebar-item`/`collapsible`/`accordion`/`form`/`field`/`list`/`keyed-list`/`table`/`table-column`/`tree`/`tree-item`/`pagination`/`description-list`/`popover`/`dialog`/`alert-dialog`/`sheet`/`drawer`/`dropdown-menu`/`context-menu`/`menu-bar`/`menu`/`menu-item`/`submenu`/`menu-label`/`menu-separator`/`toast`/`tooltip`/`hover-card`/`floating-panel`。
  - 状态机/逻辑模块：`select.lx`/`combobox.lx`/`number_input.lx`/`controls.lx`/`widgets.lx`/`control_route.lx`/`segmented_slider.lx`/`task.lx`/`async_job.lx` 等。

### 7.201 Naive 风格组件画廊示例（`examples/gallery_demo`）

用户要求为 lxui 增加 gallery demo：参考 Naive UI 文档站样式，左侧组件分类菜单，右侧展示对应组件的基础用法预览与示例代码，覆盖 lxui 支持的全部控件。

- **新增示例（`packages/lxui/examples/gallery_demo/`，`main.lx`/`lx.toml`/`lx.lock`）**：纯 lx 独立应用，依赖 `lxui` 与 `lxpf`；通过 `run_app_window` + `#[derive(Hot)] GalleryState`（`selected`/`nav_scroll`/`main_scroll`/`hover`）驱动窗口，事件回调手写侧栏命中、悬停高亮与滚轮双区滚动（视口 `overflow_hidden` + `scroll_to`），无需 GUI 时可 `--verify` 离屏渲染全部预览、`--shot <png> [id]` 输出单页截图。
- **分类与数据（96 个 DSL 标签，7 大分类）**：布局（15：`row`…`available_width`）、文本与展示（17：`rich_text`…`empty`）、表单输入（22：`button`…`time_input`，含 `input_box`/`select_field`/`select_menu`）、导航与容器（9：`segmented`…`field`）、数据展示（8：`list`…`description_list`）、反馈与浮层（17：`popover`…`floating_panel`）、自绘与扩展（7：`canvas`/`painter`/`segmented_slider_item`/`segmented_slider`/`custom`/`single`/`transition`）；每项含中文名、说明与示例 DSL 代码（`GalleryItem`/`GalleryCategory` 静态数据函数）。
- **界面对齐 Naive 浅色风格**：主色 `#18a058`；左侧 268px 白色侧栏（`lxui` 徽标 + 标题 + 分类分组标题吸顶感样式、选中项浅绿底 `#e7f5ec` + 主色文字、hover 浅灰 `#f3f4f6`、选中项初始自动滚入视野）；右侧 56px 顶栏面包屑（`组件 / 分类 / 控件名`）+ 浅灰页面背景（`#f7f8fa`）可滚动内容区：标题 + `#id` 标签 + 说明、白色圆角预览卡片（「基础用法」+ `preview_for(id, &theme)` 返回的真实控件预览）、白色圆角代码卡片（示例代码 + 行号等宽代码块）。
- **字体接入**：示例内置与 Linc `textfont.lx` 同口径的轻量系统字体初始化（`lxpf::font` 加载 SF Mono / 系统界面字体 / Hiragino Sans GB 中文回退并注册 `set_glyph_provider`），离屏截图与真实窗口都能正常渲染中文；非 macOS 或加载失败时静默回退 lxui 内置点阵/占位块。
- **回归与验证**：`./target/debug/lx run packages/lxui/examples/gallery_demo/main.lx -- --verify` 输出 `gallery_demo=ok|count=96|categories=7|rendered=96`（逐个构建并离屏渲染 96 个预览）；`--shot` 输出 `gallery_demo=ok|shot=<path>|selected=<id>` 并写出 PNG；`crates/lx/tests/lxui.rs::gallery_demo_lists_all_controls_and_renders_previews` 回归。


### 7.201b 图文组合控件 `icon_text` 与 Linc 全量迁移

用户反馈 Linc 里图标+文字反复出现垂直不齐，希望 lxui 提供专用控件并把 Linc 全部替换过去。

- **新增控件（`packages/lxui/icon_text.lx`）**：`icon_text(icon, label, icon_size, font_size, color, icon_color, spacing, font_semibold)` 返回自适应水平行 Widget；图标与文字同行居中，标签顶部补 `ICON_TEXT_LABEL_TOP_PAD=2.3pt`（13pt 下按实测墨迹重心把文字下移，使文字与 lock/gear 等图标视觉中心偏差约 0.15pt 内）；`icon` 为空退化纯文字、`label` 为空退化纯图标；`icon_size/font_size <= 0` 回退默认 16/12，`spacing` 默认 4。
- **图标源头居中（`packages/lxui/icons.lx`）**：`lock` 路径在 24×24 视图框内墨迹下探到 y=22（几何中心 13 比 12 低 1 单位），且下半截锁身墨迹重于上半截锁梁；已在图标路径源头将整套 y 坐标统一上移 2.4 单位，等效于原先 18pt 上移 1.8pt / 12pt 上移 1.2pt 的视觉居中结果。`icon_text` 不再按图标名维护特例偏移，所有使用 `lock` 的入口（图文按钮、独立图标、文件图标）同步受益；`icon_offset_x/y` 仅保留为调用方个别场景的手动微调。同时 `unlock` 原始路径整体比 `lock` 小约 18%，已在路径源头等比放大 1.17 倍并上移，使只读开启/关闭两种图标墨迹尺寸和视觉重心基本一致。`history` 图标因圆环+箭头重心偏上，已在路径源头整体下移 1.3 单位，使状态栏「Git 日志」图标与中文标签及 terminal 图标视觉重心对齐。
- **手动微调**：`icon_text(..., icon_offset_x, icon_offset_y)` 与 `<icon-text icon_offset_x="..." icon_offset_y="...">` 支持在默认自动视觉居中的基线上手动平移图标（逻辑像素，默认 0 保持自动居中）；增量只作用于图标节点，不改变标签位置和整行布局。通用样式 `offset_x`/`offset_y` 仍用于移动整个控件。
- **DSL 绑定（`packages/lxui/dsl.lx::icon_text`）**：`<icon-text>` 标签支持 `icon/label/content/icon_size/font_size/spacing/icon_offset_x/icon_offset_y/color/icon_color/font_semibold` 与 `w/h/w_fill/h_fill/bg/rounded/p/pl/pr/justify_center/items_center/absolute/left/top/right/offset_x/offset_y/justify_self_center/overflow_hidden/style` 通用属性；标签总数 95 → 96（gallery 条目同步 95 → 96）。
- **Linc 全量迁移（`packages/linc`）**：顶栏侧栏折叠/只读/设置/运行、状态栏只读徽标/Git 日志/终端、侧栏动画缓存的状态栏入口、欢迎页快捷入口/安装链接/开始使用、设置导航项与加号操作链接、全局项目/分支芯片及 ahead/behind 计数、标签菜单分组标题与计数、Git 日志标题/全部分支/文件行、Find in Files 纯文字标签、内存提示标题、Source Control 工作树/储藏/最近提交行均改为 `<icon-text>` 或经 `ui_label_widget`（纯文字也走同一控件，删除 Linc 本地 2pt 手写补偿 `icon_label_widget`）。文件树/标签页因含 monogram 文本图标、Git 标记、关闭按钮等复合结构保留专用行，但其中纯图标+文字段不再手写补偿。
- **示例与回归**：`packages/lxui/examples/icon_text_demo/` 覆盖 DSL 构图、lock/unlock 光学会偏移对比、spacing/尺寸/绝对定位、纯图标与纯文字退化、真实渲染前景像素；`gallery_demo` 新增“图文组合”条目并更新计数断言为 96；`crates/lx/tests/lxui.rs::icon_text_demo_covers_dsl_and_optical_alignment` 回归。

### 7.202 gallery_demo 交通灯避让、滚动条与缩放滚动修复

- **问题**：① macOS 全尺寸内容视图下默认交通灯（左上 x=7/y=6，14×16）与侧栏品牌区（y=18..50）重叠；② 鼠标 hover 到「文本」却高亮下方「切换按钮」；③ 侧栏与主内容区域没有滚动条。
- **根因**：`scroll_to(x, y)` 的偏移口径是物理像素，gallery 直接把逻辑滚动量传入，Retina（scale=2）下视觉只滚了一半而 `nav_hit` 仍按完整逻辑量换算，导致 hover 命中行下移约一半滚动距离；同时 gallery 用 `container(...).scroll_to` 手写位移，其 `Content::Container` 不绘制滚动条（只有 `Widget::scroll` 的 `Content::Scroll` 才画）。
- **修复**：`BuildCtx`（`layout.lx`）新增 `pub scale: f32`（默认 1.0），`app_runtime.lx::render_slot_into` 在构建前写入 `slot.scale`，应用构建回调可直接按 DPI 换算；gallery 新增 `scroll_px(logical, scale)` 并用于 `nav_scroll`/`main_scroll` 的 `scroll_to`，滚轮与 `nav_hit` 仍用逻辑坐标，视觉与命中恢复一致；侧栏导航改用 `Widget::scroll(v1(nav_inner)).w_fill().h_fill()`（主内容有溢出时同样包 `Widget::scroll`），由 lxui 原生绘制右侧滚动条；侧栏品牌区顶部新增 `SIDEBAR_TOP_SAFE=28` 并在 `SIDEBAR_HEAD_H=82` 内下移内容，交通灯下方留白不与 logo/标题重叠。
- **回归与验证**：`--verify` 增加几何自检（`SIDEBAR_TOP_SAFE>=22`、`SIDEBAR_HEAD_H==SIDEBAR_TOP_SAFE+SIDEBAR_BRAND_H`、`scroll_px(100,2)==200`、滚动后 `nav_hit` 命中不为空）；`lx check packages/lxui` 222 passed、`--verify` 输出 `gallery_demo=ok|count=95|categories=7|rendered=95`、`--shot /tmp/gallery_alert.png alert` 截图确认侧栏滚动条可见且品牌区位于交通灯下方。

### 7.203 lxui 默认 Linc 风格滚动条（`scrollbar.lx`）与 gallery_demo 交互修复

用户反馈 `gallery_demo` 滚动条三个问题：①滚动条能滚到看不见的地方；②样式与 Linc 差距大；③无法拖动、hover 无交互；并建议把 Linc 里的滚动条作为 lxui 默认配置。

- **问题根因**：①`gallery_demo` 的 `Widget::scroll(...).w_fill().h_fill()` 自身未带 `overflow_hidden`，内容高度把 Scroll 节点撑到 3294（侧栏实际视口仅 778），父级裁剪只截掉了超出的轨道；旧 `paint.lx::paint_scrollbars` 固定滑块 40% 高度、`scroll_fraction` 按 `offset/(offset+extent)` 且不夹取、还画了 8px 轨道，导致样式偏离 Linc 且滑块可能跑出可视区；②`gallery_demo` 只在事件层处理滚轮和导航点击，没有滑块 hover/按下/拖拽。
- **默认滚动条模块（`packages/lxui/scrollbar.lx`）**：常量对齐 Linc（`packages/linc/view/scroll.lx`/`shell.lx`）：`SCROLLBAR_WIDTH=6`、`SCROLLBAR_HOVER_WIDTH=8`、`SCROLLBAR_RIGHT=2`、`SCROLLBAR_INSET=4`、`SCROLLBAR_MIN_THUMB=12`、`SCROLLBAR_HOVER_MIX=0.6`。`ScrollbarGeometry`（逻辑坐标视口/轨道/滑块/`max_scroll`）与 `scrollbar_geom_vertical`/`scrollbar_geom_horizontal`：滑块长度按 `track_h * viewport / content`（最小 12、不超过轨道），位置按 `scroll/max_scroll` 夹取映射，始终留在轨道内；`scrollbar_hit_vertical/horizontal`（轨道命中含 2px 热区）、`scrollbar_thumb_hover_vertical/horizontal`（含悬停加宽后的 2px 区域）、`scrollbar_grab_vertical/horizontal`（滑块内抓取偏移，空白处取滑块中心）、`scrollbar_offset_vertical/horizontal`（按指针反算并夹在 `0..max_scroll`）、`scrollbar_thumb_color(theme, hot)`（常态 `theme.border_strong`，悬停/拖拽按 0.6 混合 `theme.muted_foreground` 提亮）。
- **Widget 与默认绘制（`widget.lx`/`paint.lx`）**：`Widget` 新增 `scroll_extent: (f32, f32)?` 与 `scrollbar_hot: bool`，链式方法 `.scroll_extent(content_w, content_h)`（分量 >0 时覆盖布局推导的内容尺寸，便于精确对齐视口/内容比例）与 `.scrollbar_hot(on)`；`paint.lx` 移除旧 `scroll_fraction`/`paint_scrollbars`，改写 `paint_scroll_overlay(bmp, w, extent_w, extent_h, rect, theme, scale)`：优先 `w.scroll_extent`，否则用布局节点 `node.extent_w/h`，按逻辑坐标调用新几何，仅在内容溢出时绘制 6px（hot 时 8px 向左/上加宽、保持右/下缘 2px）圆角胶囊滑块，不画轨道，颜色走 `scrollbar_thumb_color`。`paint_scroll_overlay` 三处调用点传入 `node.extent_w, node.extent_h`。通用 `Widget::scroll` 的绘制默认即 Linc 风格；`scrollbars.lx` 的显隐/吸附/甩动状态机保留，不混淆职责。
- **gallery_demo 接入（`packages/lxui/examples/gallery_demo/main.lx`）**：侧栏与主内容滚动容器加 `.overflow_hidden()` 将 Scroll 约束为真实视口矩形并按内容高度传 `.scroll_extent(...)`；新增 `nav_max_scroll`/`main_max_scroll`/`main_view_h`/`main_content_h`/`nav_scrollbar_geom`/`main_scrollbar_geom`/`scrollbar_hot_at`；`GalleryState` 新增 `scroll_hot`/`drag_bar`/`drag_grab`，重写 `gallery_on_event`：MOUSE_MOVE/MOUSE_DRAG 拖动中按 `scrollbar_offset_vertical` 更新对应偏移，非拖动时更新滑块悬停高亮与导航 hover（命中滑块时抑制导航行 hover）；MOUSE_DOWN 左键优先命中侧栏/主内容滚动条轨道并开始拖动（点轨道空白跳到指针位置），未命中才走导航项点击；MOUSE_UP 结束拖动并刷新 hover；滚轮滚动同步刷新高亮；`--shot`/`--verify` 与真实运行共用。`main()` 初始化新增状态字段；未在通用 `dispatch` 内置滚动条拖拽（需独立设计跨帧状态回写，通用层先保证默认绘制样式统一）。
- **回归与验证**：`--verify` 新增几何/交互自检（滑块上下界夹在 `track_y..track_y+track_h`、滚到底部滑块底边贴轨道底、滑块/悬停命中、中心拖拽映射 `nmax ±5%`、模拟 MOUSE_DOWN→MOUSE_DRAG→MOUSE_UP 确认 `drag_bar/scroll_hot/nav_scroll` 更新与释放清理），`./target/debug/lx run packages/lxui/examples/gallery_demo/main.lx -- --verify` 输出 `gallery_demo=ok|count=95|categories=7|rendered=95`；`--shot` 截图确认侧栏右缘细胶囊滑块在顶部/底部均不越界，临时悬停态确认加宽提亮；`lx check packages/lxui` 223 passed；`crates/lx/tests/lxui.rs::gallery_demo_lists_all_controls_and_renders_previews` 回归。同步 `paint_demo` 滚动条像素断言（细胶囊无轨道、悬停 8px 提亮至 `144,144,152`、滚动后滑块移位）与 lxui README。
- **边界**：`Widget::scroll` 需调用方加 `.overflow_hidden()` 或自身带裁剪才把滚动容器矩形约束为视口高度；未提供 `scroll_extent` 时按布局内容 extent 推导比例；gallery 主内容在默认 860 高且示例代码最长 8 行时 `main_max_scroll=0`，缩小窗口或更长示例时才出现主区滚动条。

### 7.204 `input_box_selected` 选区高亮与 text-input Cmd+Backspace

- **问题**：Linc 配置化输入框皮肤 `input_box` 只有纯文本子节点，宿主输入框无法给选中文本画背景；同时核查 lxui 可编辑 `text-input` 的快捷操作，发现其支持 Cmd/Ctrl+A、单击/拖拽/Shift+单击选区与双击选词，但缺少 Cmd/Ctrl+Backspace。
- **改动（`form_control.lx`）**：`InputConfig` 新增 `selection_bg: Color`（默认 `theme.selection`）；`input_box` 委托新增的 `input_box_selected(...sel_start, sel_end)`：选中区间用 `SpanKind::Text` + `Some(selection_bg)` 的 `TextSpan` 组成富文本子节点，行盒高度仍为 `font_size`，未选中/占位符仍走原 `Widget::text`，外观不变。
- **Cmd/Ctrl+Backspace（`event.lx`/`dispatch.lx`/`actions.lx`）**：`Shortcut` 新增 `pub backspace: bool` 字段与 `Shortcut::command_backspace()`/`deletes_backward_word()`；`handle_text_editing` 在非预编辑且非只读时处理：有选区删除选区，无选区单行删到 0、多行删到行首（行首再删上一词）；`actions.lx::text_input_handles` 将 `NamedKey::Backspace` + Cmd/Ctrl（非 Alt）视为文本输入已消费。
- **回归**：`examples/stage8_text_input_more` 新增 Command+Backspace 清空断言 `cmd_backspace=true`，同步 `crates/lx/tests/lxui.rs` 预期行；`lx check packages/lxui` 通过，`stage8_selection_remaining` 原有双击/拖拽/选区输出保持不变。

### 7.205 输入框 `clearable` 配置与内联清空按钮

- **配置**：`form_control.lx::InputConfig` 新增 `clearable: bool`，`input_config_theme` 默认 `true`；宿主可显式设为 `false` 隐藏清空按钮。
- **渲染**：`input_box_selected` 在文本/占位符 child 之后，当 `text.len() > 0 && config.clearable` 时追加一个 `w_fill` 弹性空白容器与 `close` 图标（尺寸 `config.icon_size`、颜色 `config.icon_color`），把清空按钮推到输入框右侧；组件只负责视觉，点击热区由宿主按同一几何接入。
- **Linc 接入**：分支菜单搜索框（`tab_bar.lx::tab_menu_overlay` / `tab_menu_search_clear_hit`）在搜索非空时于文本右侧显示 16×16 圆角 `close` 按钮，点击走 `Editor::global_menu_search_click` → `global_menu_delete_all`；命令面板/项目替换（`palette.lx::palette_input_clear_kind_at`）按主/第二输入框右侧 24pt 热区清空对应查询；设置页搜索框（`settings.lx::settings_search_clear_hit`）命中右侧图标热区调用 `settings_search_set("")`并保持聚焦。
- **回归**：`examples/form_control_demo` 增加默认 `clearable`、非空文本子节点数（4）与 `clearable=false` 不显示按钮断言；`interaction_check` 增加分支菜单清空按钮热区/点击/图标像素、palette 主输入框清空热区、设置搜索清空热区断言。验证：`lx check packages/lxui packages/linc` 302 passed、`form_control_demo=ok`、`interaction_check=ok`、`lx fmt --check` 干净。

### 7.206 输入框清空按钮悬停反馈

- **配置**：`form_control.lx::InputConfig` 新增 `clear_hover_bg: Color`（默认 `theme.foreground.alpha(0.18f32)`），0.18 不透明度保证深色背景上悬停圆形底色清晰可辨（原 0.10 太淡）与 `clear_hover_color: Color`（默认 `theme.foreground`），宿主可逐字段覆盖悬停底色与图标提亮色。
- **渲染**：`input_box_selected` 签名在末尾新增 `clear_hovered: bool`；清空按钮改为 `clear_side = config.icon_size + 4.0f32` 的正方形圆角容器（`rounded(clear_side * 0.5f32)` 即圆形底），非悬停保持透明底与原 `icon_color`，悬停时设置背景 `clear_hover_bg`、`close` 图标改用 `clear_hover_color`。`dsl.lx` 的 `input_box(...)` 增加可选参数 `clear_hovered~: bool = false`，为真时委托 `input_box_selected`，保持旧调用兼容。
- **Linc 接入**：分支菜单 `TabMenuState.search_clear_hover` 在 `update_hover` 中按 `tab_menu_search_clear_hit` 更新并驱动 16×16 圆角按钮背景/图标色（打开、关闭、输入/退格/全删时复位）；命令面板/项目替换 `Editor.palette_clear_hover`（0/1/2）由 `app.lx` 的普通 `MOUSE_MOVE` 按 `palette_input_clear_kind_at` 更新，清空或关闭时复位；设置页 `Editor.settings_search_clear_hover` 由设置弹窗 `MOUSE_MOVE` 按 `settings_search_clear_hit` 更新（仅搜索非空时生效），清空/关闭时复位。
- **回归**：`examples/form_control_demo` 增加清空悬停默认色与 `input_box_selected(..., true)` 的容器底色/图标色断言（非悬停无底色）；`interaction_check` 增加分支菜单、palette 主输入框与设置搜索框在悬停前后的帧像素差异断言。验证：`lx check packages/lxui packages/linc` 302 passed、`form_control_demo=ok`、`interaction_check=ok`、`lx fmt --check` 干净。

### 7.207 gallery_demo 示例代码一键复制

- **布局辅助（`layout.lx`）**：新增 `pub fn layout_rect_by_key(root: &Widget, width: f32, height: f32, scale: f32, theme: &Theme, key: u64): Rect?`，对完整值树执行 `layout_widget_themed` 并按先序 `find_key_index` 返回带显式 key 节点的逻辑窗口矩形（已计入滚动偏移）；找不到返回 `None`。供自绘交互区域复用真实布局几何，避免手算坐标随内容/滚动/缩放失配。
- **gallery_demo（`packages/lxui/examples/gallery_demo/main.lx`）**：`build_code_block` 头部右侧在控件 id 旁增加 lxui `Widget::button` 复制按钮（`key=COPY_BTN_KEY=60201`，72×26；默认显示「复制」，鼠标悬停或刚复制时切 `primary` 变体并显示「已复制」）。`GalleryState` 新增 `copy_x/copy_y/copy_w/copy_h/copy_hover/copy_copied/copy_copied_until_ms`；`gallery_view` 构建后用 `layout_rect_by_key` 刷新命中矩形（`refresh_copy_rect`），`copy_hit` 按矩形 + 主内容区裁剪判定；MOUSE_MOVE/DRAG/UP 更新 hover，左键命中按钮时调用 `lxpf::clipboard::clipboard_write(item.code)` 将当前示例代码写入系统剪贴板，成功后显示「已复制」并在 `gallery_on_tick` 1.5s 后复位（切换分类同步清空状态）；滚轮/滚动后下一次布局自动刷新命中矩形。`--verify` 增加按钮存在、位于主内容区内、中心命中且顶栏坐标不命中，以及 95 项示例代码非空断言。
- **验证**：`lx check packages/lxui/examples/gallery_demo/main.lx`、`lx run packages/lxui/examples/gallery_demo/main.lx -- --verify`（`gallery_demo=ok|count=95|categories=7|rendered=95`）、`--shot` 截图确认按钮位于示例代码头部右侧、`cargo test -p lx --test lxui gallery_demo_lists_all_controls_and_renders_previews` 通过。

### 7.208 多行文本控件内置交互与按钮/输入框状态绘制

- **新增 `text_area_control.lx`**：`TextAreaControl` 状态（`text/focused/hovered/caret/anchor/preedit/caret_on`）及完整编辑状态机内置到 lxui：单击/Shift 扩选/双击选词/三击全选/拖拽选区、键入替换选区、退格/前删（UTF-8 字素边界）、全选/清空、方向键/Home/End/上下行移动、IME 预编辑与提交、失焦取消预编辑；同时提供 `text_area_caret_xy`、`text_area_byte_at`（14pt/16.8 行高、8×6 内边距、按宽度自动折行的统一几何）与 `text_area_control_widget(ctrl, placeholder, w, h, theme)` 控件封装（复用 `Widget::textarea_value` 的底色/边框/选区/预编辑绘制，聚焦且光标亮显时叠加 1px 光标）。
- **状态视觉内建**：`paint.lx` 的 `paint_input_box_state` 读取 Widget 的 `hovered/focused` 绘制悬停/聚焦描边（`paint_text_input`/`paint_textarea` 接入；focus 优先于 hover，invalid 优先于 focus）；`paint_button` 读取 `hovered/pressed/focused` 内建按钮悬停提亮（白 14% mix）、按下压暗（黑 14% mix）与聚焦描边，不再由宿主手写蒙层。
- **回归**：新增 `examples/text_area_control_demo` 覆盖状态机、UTF-8 删除、IME、跨行移动、折行光标/点击几何、聚焦/悬停/光标显隐控件结构，以及输入框 focus 描边与按钮 hover 像素差异断言；`lx check packages/lxui --verify-output` 226 passed、`text_area_control_demo=ok`。

### 7.209 Button 控件对齐 Naive UI（语义/强调/外观/尺寸/状态）与 gallery 全按钮交互

用户反馈 gallery_demo 按钮没有 hover/focus/active 反馈，也没有 primary 等语义区分，要求参考 Naive UI Button 设计并覆盖全部场景。

- **Widget（`widget.lx`）**：新增 `loading`、`button_secondary`、`button_tertiary`、`button_quaternary`、`button_ghost`、`button_text`、`button_dashed`、`button_strong`、`button_round`、`button_circle` 字段与链式方法 `.loading(on)`/`.button_secondary()`/`.button_tertiary()`/`.button_quaternary()`/`.button_ghost()`/`.button_text()`/`.button_dashed()`/`.button_strong()`/`.button_round()`/`.button_circle()`；`Widget::button` 默认 `focusable=true`，可经点击取焦后用 Enter/Space 激活。
- **绘制（`paint.lx`）**：重写 `paint_button`，新增 `ButtonLook` 与 `button_kind`/`button_base_color`/`button_hover_of`/`button_active_of`/`button_neutral_hover`/`button_neutral_active`/`button_look`：语义类型 `default/secondary`（沿用旧 neutral solid）、`primary`、`danger/error`、`success`、`warning`、`info`；强调级别 `button_secondary/tertiary/quaternary` 使用语义/前景色 alpha 0.18/0.12/0.06 浅色填充；外观 `text` 透明无边框、`ghost` 透明底 + 着色描边、`dashed` 虚线描边，优先级 text > ghost > 浅色填充 > dashed > 实心。hover/active 对 primary/danger 走主题 `accent_hover/active`、`danger_hover/active`，其余按基色 mix；实心语义按钮（primary/success/warning/danger/info）文字统一白色，不跟随 `accent_foreground`/`success_foreground`/`warning_foreground` 的对比度派生，避免亮绿/橙底上出现黑字；focus 在按钮外沿画 2px 语义/主题色 alpha 0.55 焦点环；loading 在图标位绘制 270° 旋转弧线（`paint_button_spinner`，相位取 `paint.lx` 绘制时钟 `g_paint_time_ms`，900ms 一圈，带圆头端点）并抑制交互视觉，disabled/loading 均不响应 hover/pressed/focus；`paint.lx` 新增 `set_paint_time_ms`/`paint_time_ms`，`app_runtime.lx` 每帧写入 `now_ms`，检测到树中存在 loading 按钮时置 `RuntimeSlot.animating=true`，主循环以 ≤16ms 间隔持续请求下一帧，全部 loading 消失后自动停止。图标尺寸 fontSize+2（small=12 / medium=14 / large=16），`strong` 使用 weight 600 的 `paint_text_styled`，`round/circle` 圆角半径取高度一半。
- **布局与交互（`layout.lx`/`dispatch.lx`/`accessibility.lx`/`damage.lx`）**：尺寸档位沿用主题 `control_height_sm/control_height/control_height_lg`（24/32/40）；`layout.lx` 在控件高度覆盖分支对 `Content::Button` 且 `icon_only || button_circle` 同步设宽为控件高度，保证图标按钮各档位为正方形/圆形；`dispatch.lx` 6 处与 `accessibility.lx` 2 处将 `w.loading` 视为禁用交互；`damage.lx::hash_widget_look` 纳入全部新字段。
- **DSL（`dsl.lx`）**：`button` 默认 variant 改为 `"default"`，新增具名参数 `icon/icon_only/loading/disabled/secondary/tertiary/quaternary/ghost/text/dashed/strong/round/circle/size`（size 接受 `"small"`/`"large"`）并链式应用到 Widget。
- **HUD 默认左上可拖动（2026-12-30 补充）**：`hud.lx` 新增 `hud_overlay_left`/`hud_overlay_left_state` 与 `HUD_DEFAULT_LEFT = 96.0f32`（`HUD_DEFAULT_TOP = 7.0f32`），统一运行时的 HUD 胶囊默认定位到窗口左上角交通灯右侧；`app_runtime.lx` 为 `RuntimeSlot` 增加 `hud_x/hud_y/hud_w/hud_h/hud_custom_pos/hud_dragging/hud_drag_dx/hud_drag_dy`，每帧渲染前单独测量 HUD 胶囊尺寸并把位置夹紧窗口内（未手动拖动时回到默认左上位），`RuntimeSnapshot` 保存自定义位置以跨热重载保留；事件循环优先拦截命中 HUD 的鼠标按下/拖动/抬起，拖动更新位置并清除本轮排队 lxui 事件，避免点穿到底层控件；失焦结束拖动；`hud_demo --verify` 增加左上浮层定位与忽略指针断言。
- **gallery_demo HUD 常显（2026-12-30 补充）**：`gallery_on_tick` 每帧调用 `set_hud_enabled(true)`，并以 `TickResult { redraw: true, wait_ms: 16 }` 持续约 60fps 重绘，使右上角 HUD 胶囊的 FPS 统计窗口（500ms）正常采样与刷新；复制成功提示期间按剩余毫秒缩短等待。
- **Spinner 自动轮转（2026-12-30 补充）**：`paint.lx::paint_spinner` 对 `frame == 0` 的 Spinner 按绘制时钟 `g_paint_time_ms` 自动计算高亮点（900ms 一圈，8 点轮转），`frame > 0` 的 `spinner_frame` 保持显式逐帧控制兼容既有像素断言；`app_runtime.lx::widget_has_spinner_animation` 同时检测 `Content::Spinner { frame: 0, .. }`，与 loading 按钮共用 `RuntimeSlot.animating` 持续重绘（≤16ms 帧间隔），页面无动画控件时自动停止；`gallery_demo -- --verify` 增加 0/150/300ms 三个时钟相位的像素差异自检。
- **gallery_demo 代码块可拖选（2026-12-30 补充）**：示例代码块改为「行号列 + 单个可选中多行 `Widget::text`（`.mono().line_height(20.0).selectable()`）」两列布局，拖选可跨行并支持双击选词/三击全选与复制；`app_runtime.lx` 事件循环在应用层 `on_host_event` 返回后，只要本轮已向 `slot.events` 排队 lxui 事件（即使应用返回 `redraw=false`，如自定义事件未消费的代码块拖选），也置 `render_needed=true`，确保 `dispatch` 写入的选区/悬停/焦点立即重绘；`gallery_demo -- --verify` 新增跨行拖选自检（构造 Press→Move→Release，断言选区非空且跨过首行长度）。
- **gallery_demo（`examples/gallery_demo/main.lx`）**：不再依赖 `layout_rect_by_key`（公共函数保留），改为 `layout_widget_themed` + `LayoutTree` 先序遍历收集全部带显式 key 的 `Content::Button` 真实布局矩形到 `gallery_btn_hits`；`GalleryState` 用 `btn_hover_key/btn_pressed_key/btn_focus_key` 驱动通用按钮悬停/按下/聚焦态，MOVE/DRAG/UP 更新 hover、MOUSE_DOWN 记录 pressed/focus/hover、MOUSE_UP 仅当按下与抬起命中同一按钮才激活（复制按钮仅在命中时写剪贴板并显示「已复制」1.5s，成功态用 `success` 变体），切换侧栏项/滚轮清空按钮状态。按钮示例重做为三行共 20 个按钮：语义色「主要/默认/成功/警告/危险/信息」（key 61501–61506）、强调/外观「次级/三级/四级/幽灵/文本/虚线」（61511–61516）、状态尺寸「加粗/胶囊/加载中/禁用/小/大/新建(icon plus)/刷新(icon_only+circle)」（61521–61528）；`--verify` 断言按钮命中集合 >=20 且关键 key 均存在。
- **回归与验证**：新增 `examples/button_states_demo`（六种语义 hover/pressed/focus 像素差、六种强调/外观互异、loading 指示器随绘制时钟旋转、disabled/loading 抑制状态视觉与交互、三档尺寸与 icon-only/circle 方形、DSL 属性绑定、默认可聚焦点击/Enter/Space 激活）与 `crates/lx/tests/lxui.rs::button_states_demo_covers_naive_ui_variants_and_states`；`gallery_demo -- --verify` 输出 `gallery_demo=ok|count=95|categories=7|rendered=95`，`--shot /tmp/gallery_btn2.png button` 确认视觉；既有 `paint_demo`、`stage8_icons`、`stage8_rich_text_gaps` 像素断言保持通过。

### 7.210 动画帧性能优化：damage 增量绘制 + 动画字形底图缓存 + 局部送帧

用户反馈按钮 loading 与 Spinner 支持动画后 gallery 界面特别卡。优化后统一运行时默认路径不再每帧重建整树并整帧重绘：

- **绘制相位与字形收集（`paint.lx`）**：新增 `spinner_phase_token()`（8 步/900ms）与 `button_loading_phase_token()`（30fps/900ms）；`set_paint_skip_anim(bool)` 供底图阶段跳过动画字形；`collect_anim_glyphs(root, tree, theme, scale, out)` 按与 `paint_button`/`paint_spinner` 相同几何规则收集按钮 loading 弧线与自动 Spinner 的**物理像素**矩形/颜色（布局树逻辑矩形经 `srect(rect, scale, 0, 0)` 换算）；`paint_anim_glyph` 只叠加字形本身。
- **damage 哈希（`damage.lx`）**：`hash_widget_look`/`hash_content` 纳入动画相位；`paint_skip_anim()` 为真时相位哈希置 0，保持底图缓存模式下节点哈希稳定，避免圆角祖先卡片被标脏重画。
- **运行时动画帧（`app_runtime.lx`）**：全量渲染 `render_slot_full` 用 skip_anim 画干净底图，并对每个字形区域（`2*scale` 物理留边）用 `paint_widget_clipped` 重画后裁剪缓存 `AnimBase`（字形矩形与裁剪矩形都已是物理像素，不再二次乘 `scale`）；缓存有效时复用底图。`render_slot_animation` 仅 `hud_tick`、比较相位 token，未变返回 false；变化时从 `AnimBase` 还原字形区域并 `paint_anim_glyph` 叠加当前相位，跳过整树构建/布局/damage 哈希。`run_window_loop` 用 `state_dirty` 区分状态帧与纯动画帧；热恢复/状态变化使底图缓存失效。
- **局部送帧（`lxpf::present::present_region_rgba` / `platform.c`）**：`slot_anim_region` 计算动画字形底图矩形并集，区域小于窗口 1/4 时仅复制该像素子区域生成 `CGImage`，更新 contentView layer 的 `lxpf_region_overlay` 子层（按 layer bounds 比例映射 x/y 并翻转 y 到 CALayer 左下原点）；下一次全帧 `present_frame_rgba` 移除覆盖子层，局部送帧返回非 0 自动回退整帧。
- **gallery_demo 调度**：`gallery_on_tick` 空闲返回 `redraw=false, wait_ms=250`，仅复制提示状态变化时重绘；其余动画由运行时按相位驱动。
- **验证**：真实窗口 gallery 按钮页（1240×860@2x，HUD 常显 + 30fps loading 弧线）稳定 CPU 约 5%–8%（原约 50%–70%），Spinner 页约 6%–8%；连续 `screencapture -l` 截帧确认弧线持续旋转、Spinner 高亮点轮转且位置/底图无残影；`gallery_demo -- --verify`、`lx check packages/lxui packages/lxpf`（244 passed）、`cargo test -p lx --test lxui --test platform_ffi`（132+1 passed）通过。踩坑记录见 `docs/pitfalls/lxui-animation-frame-perf-v1.md`。

### 7.211 切换按钮（toggle）视觉与普通按钮区分：筛选芯片样式 + 选中标记 + 状态反馈

用户反馈 gallery 的「切换按钮」与普通按钮看起来没区别（选中态 accent 实心、未选中 muted 实心底，仅颜色不同，且一样是 6px 圆角实心块）。现调整为筛选芯片/切换按钮样式：

- **配色与形状**：选中态改为浅色强调填充（`theme.accent.alpha(0.16)`）+ 1px 强调色半透明边框（`accent.alpha(0.45)`）+ 强调色文字；未选中态改为透明底 + `theme.border` 描边 + `muted_foreground` 文字，不再使用 muted 实心底，和实心主按钮/灰底默认按钮明显区分。
- **状态标记**：`paint_toggle` 接收 `&Widget`，在文字左侧固定绘制状态图标（选中为 `check`、未选中为 `circle`），`paint_icon` 与文字整体水平居中；选中态文字字重 600、未选中 400。
- **交互状态**：内建 hover（选中加深填充/边框、未选中前景色提亮并加淡底）、pressed（进一步加深）、focus（外扩 2px `accent.alpha(0.55)` 焦点环）与 disabled（沿用运行时子树透明度）；`Widget::toggle` 补 `focusable = true`，使键盘 Tab/Space/Enter 路径可用。
- **兼容**：`toggle_group` 内子 toggle 自动复用同一绘制，选中项以浅色填充+勾选标记高亮，外框与竖分隔线保持不变。
- **验证**：gallery `--shot ... toggle` / `toggle_group` 截帧确认选中/未选中与分组视觉区分明显；`paint_demo` 更新像素断言（`toggle=220,230,252,255|255,255,255,255|230,230,233,255`）；`lx check packages/lxui` 227 passed、`gallery_demo -- --verify`、`cargo test -p lx --test lxui` 132 passed。

### 7.212 单选框/复选框布局尺寸与文字垂直对齐修复

gallery 中单选框与复选框的文字与图标未对齐，原因有两层：

- **内在尺寸缺失**：`Widget::intrinsic_size` 把 `Content::Check`、`Content::Radio`、`Content::Switch` 都返回 `(0,0)`，未显式传 `style` 宽高时布局盒子为 0，行布局交叉轴居中把图标画在行中心向下展开（复选框文字因此比图标高约 9px）。现改为 `Check/Radio => (16,16)`、`Switch => (36,20)`，与 `paint_check`/`paint_radio`/`paint_switch` 的默认绘制尺寸一致；显式 `w/h` 仍可覆盖。
- **中文字形墨迹视觉中心偏移**：13pt 中文墨迹在 15.6px 行框内的视觉中心比几何中心偏高。gallery 预览新增 `choice_label`：用固定 `h(16)` 的 `container` 包裹文本并加 `pt(1.5)` 顶部内边距做光学下移，使标签随 `scale` 等比例偏移（`paint_node.translate_y` 目前按物理像素作用于子节点、不随 scale 缩放，2x 下仅移 1 物理像素会仍偏上，因此不用 translate）。真实 2x 窗口实测图标 y=481..513、文字主要墨迹 y=486..508，边界中心均为 y=497（重心相差约 0.4 物理像素）；1x 实测图标中心 y=210、文字中心 y=210.5，复选框、单选框、单选框组页面一致。
- **验证**：截帧像素扫描确认复选框图标与文字垂直中心一致、单选框/单选框组标签与图标居中对齐；`lx check packages/lxui` 227 passed、`gallery_demo -- --verify`、`cargo test -p lx --test lxui` 132 passed。

### 7.213 选择控件选中态对齐 Naive UI 与运行时选区高亮同步

用户反馈 gallery 单选框/复选框选中态内部为黑色不搭（要求参考 Naive UI），且示例代码块文字仍无法用鼠标选中。

- **选中态绘制（`paint.lx`）**：`paint_check` 的勾/半选横线由 `accent_foreground` 改为固定白色（对齐 Naive UI 绿色填充 + 白色对勾）；`paint_radio` 选中态由「accent 实心圆 + accent_foreground 内点」改为「accent 外环 + `theme.surface` 留白 + accent 中心圆点」；`paint_switch` 打开态滑块与 `paint_slider`/`paint_range_slider` 手柄内圆同步改为固定白色，不再跟随亮色主题的黑色 `accent_foreground`。
- **根因与修复（`dispatch.lx` / `app_runtime.lx`）**：`render_slot_full` 先在首版值树/布局树上 `dispatch`（把选区范围写入首版节点的 `sel_start/sel_end` 并更新 `InputState.selection`），随后清空事件并重建最终值树/布局树用于渲染；新树节点的 `sel_start/sel_end` 默认归零，选区高亮在最终树上丢失。新增 `dispatch.lx::sync_selection_state(state, root, tree)`：按布局树节点 id 匹配 `InputState.selection.id`，只把 `anchor/caret` 夹紧并写回对应 `Text/RichText` 节点的 `sel_start/sel_end`，不消费事件、不推进 `InputState`；`app_runtime.lx` 在 `final_pair` 构建后、动画检测前调用它。
- **回归**：`paint_demo` 与 `crates/lx/tests/lxui.rs` 更新 controls 像素断言（选中单选框中心为 accent 圆点）；`stage8_theme` 的 `switch_on` 采样更新为白色拇指；`gallery_demo -- --verify` 增加「选区经重建后的新树同步仍存在」自检。真实 2x gallery 窗口用 CGEvent 跨行拖选，代码块呈现选区高亮，`--shot` 确认单选/复选选中态配色；`lx check packages/lxui` 227 passed、`gallery_demo -- --verify`、`cargo test -p lx --test lxui`（132 passed）通过。

### 7.214 窗口缩放不再拉伸旧帧（恢复 topLeft + 实时重排重绘）

用户反馈调整 Linc 窗口时整个界面再次被拉伸变形。根因是 `perf(linc): smooth live resize with Find in Files open` 为追求边缘拖动 60fps，把平台改 frame 前的 layer `contentsGravity` 改为 `resize`，并在统一运行时 `run_window_loop` 两处重绘条件加上 `window_resize_dragging(window) == 0` 门控：拖动全程跳过 build/layout/paint，只由 CoreAnimation 把上一帧整体拉伸，松手后才补清晰帧。

修复：`packages/lxpf/ffi/platform.c::lxpf_resize_apply` 恢复改 frame 前切 `topLeft`（旧帧保持原像素尺寸，不拉伸；`present_frame` 送新帧后恢复 `resize` 匹配新 bounds）；`packages/lxui/app_runtime.lx` 移除两处 `window_resize_dragging(window) == 0` 门控，保留拖动期每个 `EVENT_RESIZE` 的逐帧重排重绘；`lxpf::window::window_resize_dragging` 仅保留为状态查询接口，默认运行时不再据此暂停重绘。保留前提交的 `stroke_rounded_rect` 等圆角面板描边快路径。真实窗口拖动中截帧确认文字/控件按新宽度实时重排、比例正常无拉伸；`lx check packages/lxui` 229 passed、`gallery_demo -- --verify`、`lx fmt --check` 通过。

### 7.215 Linc 窗口尺寸变化时自动关闭 Find in Files

为避免缩放拖动期间同时绘制「在文件中查找」悬浮窗（18 行结果列表 + 富文本预览）造成的重排绘制负担，`packages/linc/app.lx::linc_on_event` 在 `EVENT_RESIZE` 且 `cur_w/cur_h/cur_scale` 确实变化时调用 `st.ed.close_find_files()`（取消 `FF_TASK_SEARCH` 后台任务并清理 hover/confirm/IME 状态）；随后该帧只渲染常规主界面，保持实时重排且不拉伸旧帧。需要查找时重新按快捷键打开即可。验证：`lx check packages/linc` 86 passed、`interaction_check=ok`、`lx fmt --check` 通过。

### 7.216 Go to File 缩放关闭、空槽位不画图标与去阴影

按用户反馈修复 Go to File 三处问题：① `app.lx::linc_on_event` 的 `EVENT_RESIZE` 尺寸变化分支在关闭 Find in Files 之后，同样检测 `st.ed.palette_kind == PALETTE_QUICK_OPEN` 并调用 `close_palette()`，拖动窗口缩放期间立即关闭 Go to File 浮窗，避免列表滚动/圆角裁剪/输入框重排带来的卡顿；需要时重新按快捷键打开。② `view/widgets.lx::file_icon_slot_widget` 此前占位行传入空名仍进入 `else` 分支渲染 `file_icon_name("")` 的默认文件图标，导致空槽位出现一排只有图标没有文件名的行；现对 `mono/name` 均为空返回仅含不可见 `boxed 1×1` 子节点的 16×16 槽位（保持节点结构稳定但不落墨），空行不再有图标。③ `view/panels/palette.lx` 的 Go to File 面板不再应用 `.shadow(...)`，仅保留 1px 描边与圆角背景，去掉外层模糊阴影；其他 palette 类型不变。回归：`interaction_check` 新增空槽位图标槽像素等于面板背景的断言；无头 900×600 `--keys QuickOpen` 截图确认无占位图标、无外阴影；`lx check packages/linc` 86 passed、`interaction_check=ok`、`lx fmt --check` 通过。

### 7.217 等宽普通文本固有宽度包含绘制期 +1px 间距（修复 HUD 左右内边距不等）

用户反馈 FPS HUD 胶囊左右内边距不一致（文字明显偏右）。根因：`paint.lx::paint_text_styled` 对 `mono` 样式普通文本用 `sp = spacing + 1.0f32` 绘制，但 `widget.lx::text_intrinsic`（文本固有宽度测量）只用 `letter_spacing`，导致「24 FPS」6 个字符的容器少算 5 个间距（5px），右侧内边距被绘制文字吃掉。修复：`text_intrinsic` 对 `style.font_family == 1i8`（mono）统一取 `eff_spacing = spacing + 1.0f32`，折行宽度与单行宽度都用该口径；`hud.lx::hud_pill_size` 与 `linc/view/layout.lx::hud_pill_w` 同步改用 `text_width_spaced(label, HUD_FONT_SIZE, 1.0, 1.0)` 与胶囊实际布局宽度一致。回归：`hud_demo` 新增断言——文本节点宽度等于 `text_width_spaced(..., 1.0)`，胶囊宽度等于文本宽度 + `HUD_PAD_X * 2`（左右对称）；`hud_demo=ok`、`gallery_demo -- --verify`、`interaction_check=ok`、`lx check packages/lxui packages/linc --verify-output` 316 passed、`lx fmt --check` 通过。

### 7.218 代码编辑器阶段 4：`<code-editor>` DSL 与轻量有状态交互封装

承接 `docs/design/流星语言lxui代码编辑器控件设计-v1.md` 阶段 4：① `packages/lxui/dsl.lx` 新增 `<code-editor>` 标签绑定 `pub fn code_editor(props?, metrics?, colors?, theme?, w~, h~, w_fill~, h_fill~, absolute~, left?, top?, right?, offset_x?, offset_y?, style?)`，支持直传 `CodeEditorProps`（正数 `w`/`h` 同时覆盖逻辑尺寸与视图样式，与受控视图渲染像素一致）或缺省构造单空行空白编辑器（13pt/20 行高、暗色主题、480×180），其余标签计数更新为 96；顺带修复 `style_attrs` 布尔属性 `Some(false)` 未匹配导致运行期 panic。② 新增 `packages/lxui/code_editor_interaction.lx`：`CodeEditorInteraction` 持有文本行/选区光标/焦点拖拽/滚动偏移，提供 `press`/`drag_to`/`release`/`blur`、`insert_text`/`enter`/`tab`/`backspace`/`delete_forward`、方向键/Home/End、`select_all`、`scroll_by`/`scroll_to`/`clamp_scroll`/`ensure_caret_visible`/`resize`、`build_props` 与 `code_editor_interaction_widget`；命中复用 `code_editor_hit_test`/`code_editor_gutter_slots`，`build_props` 仅构造视口附近可见行窗口，不包含 Linc 的 Vim/keymap/折叠/LSP/IME 语义；滚动条绘制/拖拽与 Linc 滚动状态仍由宿主持有（P5 不变），该状态机只给简单宿主提供可选滚动偏移与夹取。③ 新增 `packages/lxui/examples/code_editor_interaction_demo` 与 `crates/lx/tests/lxui.rs::code_editor_interaction_demo_covers_stateful_editing_and_dsl`，覆盖拖选/替换/拆行/合并行/删除/导航/横纵滚动夹取/光标可见/选区像素差异与 `<code-editor>` 缺省、`props`、`w/h` 覆盖三种 DSL 用法。验证：`lx run packages/lxui/examples/code_editor_interaction_demo/main.lx` → `code_editor_interaction_demo=ok|lines=12|scroll_max_x=2303.01|DSL=4`；`lx check packages/lxui --verify-output` 232 passed；`code_editor_demo=ok|rows=5|scales=4|ime_diff=232`；`cargo test -p lx --test lxui code_editor` 3 passed；踩坑记录见 `docs/pitfalls/lxui-code-editor-phase4-dsl-borrow-v1.md`。

### 7.219 代码编辑器阶段 5：可选内建滚动条与 gallery 示例代码块接入

按用户确认的方案 C：① `packages/lxui/code_editor.lx` 新增 `CodeEditorScrollbars`、`code_editor_scrollbars(props)`、`code_editor_scrollbar_at`；`CodeEditorProps` 增加 `content_width`/`show_scrollbar_v`/`show_scrollbar_h`/`scrollbar_v_hot`/`scrollbar_h_hot`，`CodeEditorColors` 增加 `scrollbar_thumb`/`scrollbar_thumb_hot`；`code_editor(props)` 按需绘制纵/横向圆角滑块（复用 `lxui::scrollbar` 几何与命中，横向轨道只覆盖文本列），`code_editor_hit_test` 对滚动条区域返回空文本命中；默认全部关闭，Linc 视觉与行为不变。② `packages/lxui/code_editor_interaction.lx` 持有 `ScrollbarInteraction` 与显示开关（默认开启），新增 `hover` 并让 `press`/`drag_to`/`release` 优先处理滚动条悬停/拖动/轨道跳转/释放，未命中才进入选区；`build_props` 输出滚动条字段。③ `packages/lxui/examples/gallery_demo/main.lx` 示例代码块改用 `CodeEditorInteraction` + `code_editor_interaction_widget`（最大高度 220，超出滚动；保留复制按钮与头部），接入鼠标悬停、跨行拖选、滚动条拖拽与滚轮优先滚动代码块，主内容高度估算按封顶高度修正；全局编辑器状态按 item id 同步，重绘重建不丢滚动/选区。回归：`code_editor_interaction_demo` 增加滚动条几何/悬停/拖拽/轨道跳转/关闭开关断言；`gallery_demo -- --verify` 增加跨行拖选/滚轮滚动/重绘保持/单击不误选断言；`cargo test -p lx --test lxui code_editor` 3 passed、`gallery_demo` 2 passed、`lx check packages/lxui` 232 passed、`lx fmt --check` 通过。踩坑记录见 `docs/pitfalls/lxui-code-editor-phase5-gallery-scroll-v1.md`。
修复（2026-12-31）：`CodeEditorInteraction::build_props` 按 `code_editor` 窗口契约输出相对 `visible_row` 和 `scroll_y` 残余偏移，新增 `CodeEditorProps.scrollbar_scroll_y` 承载绝对纵向滚动量供滚动条滑块定位；gallery 传入真实 `ctx.scale` 并统一代码块滚轮符号为 `-step`，修复 Retina 下滚到底大片空白与滚动方向相反。
gallery 代码块头部改为显示编程语言 `LX`（不再显示 `GalleryItem.id`），并由 `gallery_demo/lx_syntax.lx` 生成逐行 `TextSpan` 写入 `CodeEditorProps.rows[].spans`（按 item id + 明暗主题缓存，浅/深两套 LX 语法色），通过代码编辑器已有 spans 能力完成语法高亮。

### 7.220 拖拽滚动条/选区移出窗口不再中断

用户反馈拖动 gallery 代码块或主内容滚动条时，鼠标不小心移到应用窗口外就拖不动了。根因：`packages/lxpf/ffi/platform.c::lxpf_route_window_chrome_event` 对所有鼠标事件都用 `NSThemeFrame hitTest:` 判是否在内容区内；`NSLeftMouseDragged`/`NSLeftMouseUp` 一旦随指针移出内容区就被判定为 outside 并转交 `NSApp sendEvent:`，不再投递到宿主事件队列，滚动条拖拽状态框停在最后一次窗内坐标。修复：新增 `g_content_left_dragging` 捕获态——内容区内收到 `NSLeftMouseDown` 时置 1（窗口外按下或进入缩放会话前清 0），此后直到 `NSLeftMouseUp`（无论落在内容区内、标题栏或窗口外）都把 `NSLeftMouseDragged`/`NSLeftMouseUp` 交回宿主事件循环；窗口销毁时清理该状态。事件坐标仍夹到窗口边界，因此纵向拖出上下缘可滚到顶/底、横向同理。验证：`cargo build -p lx` 重新链接 platform.c，`gallery_demo -- --verify`、`code_editor_interaction_demo`、`lx check packages/lxui packages/lxpf --verify-output` 通过，真实 gallery 窗口拖滚动条移出窗口再返回/松开滚动位置持续跟随且松手结束拖拽。

### 7.221 代码编辑器定制行高下字形垂直居中对齐（大括号不再偏上）

用户反馈 gallery 代码块当前行的 `}` 等大括号看着偏上、不居中。根因：`packages/lxui/paint.lx::paint_rich_text` 在显式定制行高下按 `(lh - 字号 * 1.2) / 2` 计算 `glyph_dy`，而字形绘制本身已在 1em 盒基础上按固定 0.86em 基线定位（SF Mono 实际 ascent≈0.967em），两者叠加使 20px 行高/12.5px 字号下字形整体上偏约 0.107em；普通文本路径 `paint_text_styled` 用的是 `(lh - 字号) / 2`，两条路径口径不一致。修复：`paint_rich_text` 的 `glyph_dy` 改为与 `paint_text_styled` 同口径——仅当显式 `line_h > 0` 时取 `max(0, (lh - 字号) / 2)`，默认行高保持原偏移不变（目前只有 `code_editor` 给 `rich_spans` 显式传 `line_height`，不影响其他界面富文本）。修复后代码行、当前行高亮、选区与插入符垂直对齐，`{` / `}` 居中；`gallery_demo --shot` 对照确认括号墨迹下移到行盒中心，`gallery_demo -- --verify`、`code_editor_interaction_demo -- --verify`、`lx check packages/lxui --verify-output`、`lx fmt --check` 通过。

### 7.222 `ui` / `xml` DSL 模板串语法高亮

用户反馈 gallery 代码块里 `ui\`...\`` 的 UI DSL 文本大部分绿色，而 `...${[primary]}` 等插值整段发黑，询问为何一半绿一半黑；随后要求支持 UI DSL 高亮。根因：`lx_syntax.lx` 与 `linc/syntax.lx` 只按普通 LX 模板串处理，模板字面文本统一为 `StringLit` 绿色，`${...}` 插值内部只粗略标为 `Punctuation`/`Identifier` 普通前景色，既不区分标签/属性/文本，也没有处理插值里的原始 `{}` 嵌套（`${if x { 1 } else { 2 }}` 会在第一个 `}` 提前结束插值）。

本次实现（`packages/lxui/examples/gallery_demo/lx_syntax.lx` 与 `packages/linc/syntax.lx` 同口径，`packages/linc/view/widgets.lx` 同步色板）：`SyntaxState` 新增 `dsl`（当前模板是否 `ui`/`xml` 前缀，依据反引号前紧邻标识符判定）、`dsl_in_tag`、`dsl_quote` 跨行状态；`TokenKind` 新增 `DslTag` / `DslAttr` / `DslString` / `DslText` / `DslInterp`。模板字面部分按 DSL 词法切分：`<tag`/`</tag`/`>`/`/>` 为 `DslTag`（青 `#016693` / 暗 `#56b6c2`），属性名为 `DslAttr`（黄褐 `#825800` / `#e5c07b`），引号属性值与正文为 `DslString`/`DslText`（绿 `#336c33` / `#98c379`），`${` 与对应 `}` 为 `DslInterp`（紫 `#a325a1` / `#c678dd`）；属性值内的 `${...}` 插值结束后恢复属性值扫描。插值表达式改为复用 LX 代码口径分类（关键字/类型/数字/字符串/函数名/标识符/标点/花括号），`tmpl_depth` 同时统计原始 `{}` 深度，修复 `if/else` 等块在第一个 `}` 提前退出；普通反引号模板（非 `ui`/`xml` 前缀）保持原有纯字符串着色。跨行模板在后续行闭合后，同行剩余代码（如注释）继续按正常模式切分。

验证：`gallery_demo -- --verify`（新增 UI DSL 标签/属性/属性值/正文/插值颜色与逐行拼接断言）、`linc model_check`（新增跨行 DSL token、嵌套花括号插值、普通模板不误判、跨行闭合后注释切分断言）、`linc interaction_check`（明暗 `Dsl*` 色值断言）、`lx check` 与 `lx fmt --check` 通过；`gallery_demo --shot` 截图确认 `<row gap="8">` 标签青/属性黄/值绿、`...${[primary]}` 文本绿/`${}` 紫、插值代码按 LX 色板显示。
