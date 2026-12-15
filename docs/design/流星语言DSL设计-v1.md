# 流星语言 DSL 设计 v1

> 本文件是**设计稿**，只回答「DSL 怎么做、先定什么、哪些要拍板」，不改语法、不改语义、不动代码。
> 文中的 Liuxing 片段一律标 `text`，C 片段标 `c`，TOML 标 `toml`，都不参与 `lx check` 的编译校验（门禁会跳过没有 `lx` 围栏的文件）——DSL 语法本身还没实现，无法编译。
> 现状基线：本轮实测于 `main` HEAD `4a6e72d`；文中的条数、行号、flag 都是当次读数，实现前请重新核。
> 目标确认（作者 2026-12-15）：**既要能表达 UI 树，也要能表达通用数据**，并且**可扩展到任意类型的 DSL**。这两条诉求决定了 §5 的架构取向。

## 0. 结论摘要

1. **用带前缀的标记字面量（sigil），不用 `<>` 字面量。** 最硬的证据来自 Scala 3 官方文档：XML literals 已被列为 dropped feature（`-source:future` 下 `<foo/>` 是硬错误），官方替换方案就是 XML 字符串插值 `xml"""..."""`。而 lx 的 `<` 还同时承担比较运算符与泛型起始（`parser.rs:586`、`:1472`），lexer 头注明确写着「`<<` / `>>` 不合并成单一记号」——把 `<>` 塞进表达式语法等于给 parser 埋一个系统性歧义，且要连带改 grammar / fmt / LSP / 高亮全链路。

2. **决定性约束：展开期拿不到类型信息。** `sema::check(prog: &Program)` 的签名是只读的（`sema.rs:582`：`pub fn check(prog: &Program) -> Vec<Diag>`），它**只产诊断、不改写 AST**；而 `parse_program`（`parser.rs:12-20`）里所有可插入的挂点——`lower_struct_methods`、`normalize_lifecycle_methods`、`derive::expand`——**全都在 sema 之前**。这意味着「靠期望类型决定标签怎么解析」（JSX/React 那套）在 lx 里**做不到**，除非引入「sema 后二次改写 AST」的新阶段。

3. **因此语义必须由前缀名承载，不能靠类型推断。** 这是本稿与直觉方案最大的分歧点：`xml`...`` 与 `ui`...`` 是两种不同的**语义**，而不是同一棵树在两种期望类型下的两种解释。

4. **UI 树与通用数据统一在「中立元素树」这一个基座上。** `xml`...`` 恒展开为一棵 `XmlNode` **纯数据树**（`enum XmlItem { Element(XmlNode), Text(str) }`）：通用数据场景**零注册、零配置**即可用，且因为 lx 已有 struct 字面量全链路（`sema.rs:7663` 的 `struct_lit`、`codegen.rs:5031-5033` 的发射），这棵树可以直接用现有类型系统表达，不需要新类型种类。

5. **UI 场景走第二个前缀 `ui`...``，由内置转换器把标签映射成 builder 调用**（`<text>` → `text(...)`，子节点作为**构造参数**传入）。这条设计绕开了摘要 2 的死结（不需要类型信息），同时保住了 UI 写法的可读性。为什么必须「构造参数传子节点」而不能「链式包裹」——见 §1.4 MoonUI 的第三条实测教训。

6. **「任意类型的 DSL」= 前缀注册表 + 用户展开器。** 语法层只差「一个标识符后紧跟反引号」这一种形态：`xml`、`ui`、`sql`、`css` 全是同一条 lexer 路径。用户用 `#[dsl(prefix = "sql")]` 标注一个 lx 函数作为展开器。这与现有 `#[derive]` 是同一个挂点（`derive.rs:20` 的 `expand`），不需要第二套机制。

7. **lexer 侧有一个非平凡细节**：`d` 模板之所以能用单字节前缀判断（`lexer.rs:404`：`b'd' if self.peek_at(1) == Some(b'`')`），是因为 `d` 是单字母；多字母前缀（`xml`/`sql`）会先走 `ident` 分支（`lexer.rs:440`）读成完整标识符，**必须**在 ident 返回后检查「紧随反引号 + 名字在前缀表内」。这既是最小改动点，也恰好让前缀表成为天然的注册表。

8. **fmt 不会坏。** `fmt.rs:128` 把 `Tok::Template { .. }` 归入 **opaque ranges**（原样保留原文、不参与重排），所以新增前缀不影响格式化。这是 sigil 相对字面量的又一处优势。

9. **卫生性在本架构下几乎免费。** 展开产物是「用户源码里的标识符 + 既有 API 调用」或「纯数据结构」，不合成新的绑定名，因此不存在宏系统那种「生成名与用户变量撞名」的问题；若某处确需临时量，可复用 codegen 已有的 `_tmp{block_id}`（`codegen.rs:11641`）、`_rtry{id}`（`:14891`）命名套路。

10. **错误定位有现成基建。** `Tok::Template` 带 `content_start` 字段（`lexer.rs:23`），parser 已经用它把 `${ ... }` 子表达式重新词法化并偏移到正确位置（`parser.rs:1997`：`lex_at(trimmed, content_start + expr_start + lead, …)`）。DSL 展开器报「第 3 行第 14 列」能直接落到宿主文件的真实行列，不需要另建映射。

## 1. 现状与护栏

### 1.1 lx 基建实测（动手前必须知道的锚点）

| 层 | 现状 | 位置 |
| --- | --- | --- |
| 标记字面量 | `Tok::Template { raw, content_start, dedent: bool }` 已存在；`d` 前缀走单字节判断 | `lexer.rs:21-23`、`:404` |
| 前缀词法 | `b'd' if peek_at(1) == Some(b'`')` → `template_lit(start, true)`；光反引号 → `template_lit(start, false)` | `lexer.rs:404-405` |
| 标识符词法 | `ident()` 只吃字母数字与 `_`，**不认识反引号**；末尾还会禁掉 `__`（与 mangle 冲突） | `lexer.rs:440-452` |
| 展开挂点 | `parse_program` = `program()` → `lower_struct_methods` → `normalize_lifecycle_methods` → `derive::expand` | `parser.rs:12-20` |
| 属性 | `attrs()` 只在 `item()` 里调用一次 → **只支持项前属性**，且现只有 `derive` 一种消费者 | `parser.rs:418`、`derive.rs:1` |
| 语义检查 | `pub fn check(prog: &Program) -> Vec<Diag>` — **只读、不改写 AST** | `sema.rs:582` |
| struct 字面量 | 命名字段字面量全链路已通（`FieldInit { name, value }`） | `sema.rs:7663` |
| C 发射 | 用户 struct → `typedef struct {name} { 字段... }`，字段按声明顺序、无 packing | `codegen.rs:5031-5033` |
| 内建类型注入 | `Option`/`Result` 走 `install_builtin_types()`；`Vec`/`Iter`/`Range` 按名字特判 | `sema.rs:644`、`:715` |
| fmt | `Tok::Template` 属于 opaque ranges，原样保留 | `fmt.rs:126-133` |
| tree-sitter | `template_string` / `dedent_string` 是纯 token 规则 | `grammar.js:398-399` |
| 错误码 | 已用到 `LX0315`（`LX00xx` / `LX02xx` / `LX03xx` 三段在用） | `crates/lx/src/*.rs` |

### 1.2 决定性约束：展开期没有类型信息

```rust
// sema.rs:582 —— 只读入、只出诊断，没有任何 AST 回写通道
pub fn check(prog: &Program) -> Vec<Diag> {
    let mut c = Checker::new(prog);
    c.run(prog);
    c.diags
}
```

这条签名把方案空间压缩得很干净：

| 方案 | 可行性 | 原因 |
| --- | --- | --- |
| 靠期望类型选展开规则（React/JSX 式） | ❌ 不可行 | 展开时还没有类型；要做得新增「sema 后 AST 改写」阶段 |
| 靠前缀名选展开规则（sigil 式） | ✅ 可行 | 纯语法信息，parser 阶段就够 |
| 靠显式标注选展开规则（`as`、泛型实参） | ⚠️ 可行但要动语法 | 会在没有标注的地方失配 |

**本稿选择「前缀名承载语义」**，并把「同一棵树换一种解释」这种需求交给前缀 + 转换器组合，而不是交给类型推断。

### 1.3 外部证据：`<>` 进语法是条已被官方放弃的路

| 语言 | 做法 | 代价 / 结论 |
| --- | --- | --- |
| **Scala 3** | XML literals 列为 **dropped**，`-source:future` 下硬错误；替换为 `xml"""..."""` 插值 | 官方文档 `docs.scala-lang.org/scala3/reference/dropped-features/xml.html` |
| **TypeScript / JSX** | 必须 fork 语法：`.ts` 与 `.tsx` 分开 | `<T>x` 类型断言与标签冲突是 fork 的直接原因 |
| **Rust** | 无 XML 字面量；`html!`(maud)、`rsx!`(Dioxus) 全是宏 | 宏承担，语法不动 |
| **Elixir** | `~H"""..."""` sigil + 编译期宏（Phoenix HEEx） | sigil 就够，无需改语法 |
| **Swift** | `@ViewBuilder` 结果构建器，块语句变换 | 不新增字面量，但改的是语义分析 |
| **Kotlin** | receiver + lambda 的 builder | 零语法扩展 |

lx 的处境比 TS 更紧张：`<` 既是比较运算符（`parser.rs:1656` 的 `BinOp::Lt`）又是泛型起始（`:586`、`:1472`），而 lexer 刻意不合并 `<<`/`>>`（`lexer.rs:6`）以便泛型嵌套。**结论：`<>` 不进语法。**

### 1.4 MoonUI 实测：`declarative.mbt` 的三条硬伤

`shared/MoonUI/packages/moonui/declarative.mbt`（509 行）头注记录了三条工具链逼出来的偏差，对「XML → UI 树」直接可用：

| # | 教训 | 对 DSL 的直接约束 |
| --- | --- | --- |
| 1 | **泛型别名限定构造族落不了地**（`Text::new` 这类）：方法登记键是 `(所有者, 名)`，别名归一化到 `Widget` 后第二个定义必撞 4056，调用侧限定符同样被擦除 | 展开产物不要依赖「同名不同类型」的重载解析；标签名应映射到**不同名字**的构造入口 |
| 2 | **链名撞旧 pub 脸**（`children`/`insets`/`on_click` 已被占）→ 只能退成 `with_` 前缀 | 展开产物要落在**不与现有 API 冲突**的命名空间 |
| 3 | **SwiftUI 式包裹修饰符结构性落不了地**——链返回 self，包裹会换掉树的身份 | **XML 天生是包裹结构** → 展开必须「造节点时把子节点作构造参数传进去」，不能指望链式包裹 |

第 3 条是本稿 UI 转换器的核心设计约束：`<column><text>a</text></column>` 必须展开成 `column([text("a")])` 这种形状，而不是 `column().child(text("a"))`。

## 2. 目标与非目标

**目标**
- 让 lx 原生书写类 XML 的声明式结构，**既能产出 UI 树，也能产出通用数据树**。
- 提供一套前缀注册机制，使**任意文本型 DSL**都能接入，且与现有 `#[derive]` 共用展开挂点。
- 保证错误能定位回宿主源码、fmt/tree-sitter 不被破坏、卫生性不成为负担。

**非目标（本稿不涉及）**
- 不实现：lexer 前缀表、XML 解析器、转换器、注册表——本稿只定设计。
- **不做 token 级宏系统**（`quote!`/`unquote`/匹配器/卫生重命名）：lx 的 parser 是手写递归下降，没有 token 树抽象，从零建成本远超收益。
- **不做运行时解析 DSL 字符串**：那丢掉编译期检查，正是要避免的。
- 不做命名空间（XML namespaces）、DOCTYPE、CDATA（见 §4.4 的 v1 边界）。

## 3. 形态决策：sigil vs 字面量

### 3.1 三个候选

| 形态 | 示例 | 语法改动 | 歧义风险 | 结论 |
| --- | --- | --- | --- | --- |
| **A sigil 前缀** | `xml\`<div/>\`` | lexer 加一条前缀规则（复用 Template token） | 无（在字面量内部，与运算符区隔） | **选它** |
| B 块形态 | `xml { <div/> }` | parser 要支持「原样捕获块内容」 | 中（块内容与表达式语法交错） | 阶段 3 可选 |
| C `<>` 字面量 | `<div>{x}</div>` | lexer + parser + grammar + fmt + LSP 全链路 | 高（见 §1.3） | **不做** |

### 3.2 A 形态为什么成本最低

- **复用现成 token**：`Tok::Template` 已有 `raw` / `content_start` / `dedent` 三件套，DSL 只需要再加一个「前缀名」或者干脆把前缀名编码进 raw（见 §4.2）。
- **fmt 免费**：Template 已在 opaque ranges 里（`fmt.rs:128`），不参与重排。
- **错误定位免费**：`content_start` 已把「字面量内容起点」带出来了。
- **tree-sitter 便宜**：`template_string` / `dedent_string` 是纯 token 规则（`grammar.js:398-399`），加一条变体即可。
- **不进运算符区**：`<` 的比较/泛型歧义完全不受影响。

## 4. 语法层

### 4.1 形态族

```text
// 内置：通用数据（展开为 XmlNode 纯数据树）
let doc = xml`
  <config version="2">
    <item id="a">hello</item>
  </config>`

// 内置：UI 树（展开为 builder 调用）
let view = ui`
  <column gap="8">
    <text>${title}</text>
  </column>`

// 用户扩展：任意 DSL（展开器由用户注册）
let q = sql`select id, name from users where age > ${min}`
```

三条走**同一条 lexer 路径**，区别只在「前缀名 → 展开器」查表结果。

### 4.2 词法实现要点（非平凡处）

现有 `d` 模板能靠单字节判断，是因为前缀只有一个字母：

```rust
// lexer.rs:404
b'd' if self.peek_at(1) == Some(b'`') => self.template_lit(start, true),
b'`' => self.template_lit(start, false),
```

但 `xml` 会先命中 `b'a'..=b'z'` 分支进入 `ident()`（`lexer.rs:440`），读成完整标识符后才遇到反引号。所以需要：

```text
1) ident() 返回后，若 (a) 紧随反引号 且 (b) 该标识符在前缀表中 → 产出
   Tok::Template { prefix: Some(name), raw, content_start, dedent: false }
2) 否则按普通标识符处理（保持现状）
3) 前缀表由编译期注册表提供（见 §7）
```

**这个设计的额外好处**：前缀名天然是「任意长度标识符」，`sql`/`css`/`html`/`graphql` 都不用改 lexer。而 `d` 保持单字节特例即可（也可统一收编进前缀表，见 P7）。

**注意一个坑**：`ident()` 末尾会对含 `__` 的名字报错（`lexer.rs:451`，为避开 C mangle 冲突）。前缀名应复用同一规则，避免出现 `my__dsl\`` 这类名字。

### 4.3 与 `d` 模板 / 普通反引号模板的关系

| 形态 | 语义 | 展开时机 |
| --- | --- | --- |
| `` `...${e}...` `` | 字符串拼接 + `to_string` | parser 阶段（现状） |
| `d\`...\`` | 同上 + 编译期 dedent | parser 阶段（现状） |
| `xml\`...\`` | **元素树 / 转换器** | parser 阶段之后的展开器 |
| `sql\`...\`` | 用户展开器定义 | 同上 |

三者共享词法通道与 `content_start` 定位，互不干扰。

### 4.4 v1 支持的 XML 子集（明确边界）

| 特性 | v1 | 说明 |
| --- | --- | --- |
| 元素、嵌套、自闭合 `<br/>` | ✅ | 基础 |
| 属性（双引号 / 单引号） | ✅ | 值里可含 `${expr}` |
| 文本节点 | ✅ | 首尾空白按 dedent 规则处理（复用 `d` 的 dedent 语义） |
| `${expr}` 插值（文本与属性值） | ✅ | 复用现有 `${}` 通道 |
| 注释 `<!-- -->` | ✅ 但丢弃 | 不产生产物 |
| 实体 `&lt; &gt; &amp; &quot; &apos;` | ✅ 五个基本实体 | 其余原样保留 |
| 数字实体 `&#65;` / `&#x41;` | ⚠️ P5 待定 | 建议 v1 支持 |
| DOCTYPE / CDATA / 处理指令 | ❌ | 报错 |
| 命名空间 `xmlns` / `x:foo` | ❌ | 报错（`:` 在 lx 里是路径分隔，见 SPEC-CORE） |
| 多根（片段） | ❌ | 要求恰好一个根元素（见 P4） |

## 5. 展开架构

### 5.1 流水线位置

```text
源码
  ↓ lexer            —— 识别 `prefix`...` → Tok::Template { prefix, raw, content_start }
  ↓ parser           —— Template → 占位表达式节点（携带 prefix + raw + span + content_start）
  ↓ lower_struct_methods / normalize_lifecycle_methods
  ↓ **dsl::expand**  —— 新增：查前缀表 → 调展开器 → 产出 AST 片段（本稿核心）
  ↓ derive::expand   —— 现有
  ↓ sema::check      —— 只读检查（无法再影响展开）
  ↓ codegen
```

**为什么放在 `derive::expand` 之前**：`derive` 消费的是项级属性；DSL 展开可能产出新的 `impl`/结构体（若用户展开器这么定义），先展开 DSL 再跑 derive 才能让 `#[derive]` 作用到 DSL 生成的类型上。若顺序反过来，用户就得手动补 derive。

**约束**：展开器**只能产出 AST**，不能依赖任何类型信息、不能调用任意 lx 函数（见 §7.3）。

### 5.2 中立元素树（通用数据的基座）

```text
enum XmlItem {
    Element(XmlNode),
    Text(str),
}

struct XmlNode {
    name: str,
    attrs: Vec<(str, str)>,      // 保序；不用 Map，避免丢顺序与额外依赖
    children: Vec<XmlItem>,
}
```

设计说明：

| 决策 | 理由 |
| --- | --- |
| `Vec<(str, str)>` 而非 `Map<str, str>` | 属性顺序在某些场景（XML 序列化、diff）有意义；且不引入 Map 依赖。需要查找时用户可自行建 Map |
| `enum XmlItem` 而非「文本直接塞 children」 | 文本与元素必须可区分；lx 有 enum + `match`，遍历自然 |
| 内建注入（像 `Option`/`Result`） | 走 `install_builtin_types()`（`sema.rs:715`）同一路径，用户不 import 也能用 |
| 不放进 `xml` 展开器的「私有」类型 | 必须公开，否则用户无法遍历；名字冲突风险用 `XmlNode`/`XmlItem` 这种带前缀名规避 |
| 复用 struct 字面量而非新类型种类 | `sema.rs:7663` 已支持命名字段字面量，codegen（`:5031-5033`）已能发射 → **零新类型系统工作** |

### 5.3 两条路线：数据树 vs builder

| 前缀 | 展开产物 | 目标 | 是否需要注册 |
| --- | --- | --- | --- |
| `xml` | `XmlNode` 纯数据树 | 通用数据（配置、文档、协议载荷、测试固件） | ❌ 内置，零配置 |
| `ui` | builder 调用链（子节点作构造参数） | UI 树（Widget 一类） | ❌ 内置（但依赖用户侧 API 约定） |
| 用户自定义（如 `sql`） | 用户展开器决定 | 任意 | ✅ `#[dsl(prefix=...)]` |

**关键点**：`xml` 与 `ui` 是**两种语义**，不是「同一棵树在不同期望类型下的两种解释」。这是因为摘要 2 那条约束——展开期没有类型信息，无法「看期望类型决定解释」。

### 5.4 `ui` 转换器的映射规则

标签名 → 目标调用的解析，v1 建议**语法约定**：

| 标签形态 | 映射 | 示例 |
| --- | --- | --- |
| 全小写 | 同名**函数**（自由函数，不走方法登记） | `<text>` → `text(...)` |
| 首字母大写 | 同名**类型**的构造（关联函数或结构体字面量） | `<Column>` → `Column::new(...)` |
| 含 `-` 或 `_` | 转成 camel/snake 后查同名函数（若不存在报错） | `<menu-row>` → `menu_row(...)` |

**为什么小写走自由函数而不是方法**：MoonUI 教训 1——方法登记键是 `(所有者, 名)`，同名不同类型必撞；自由函数没有这个问题。

**子节点怎么传**：按 MoonUI 教训 3，**必须是构造参数**：

```text
ui`<column gap="8"><text>a</text><text>b</text></column>`
  ⇒ column(gap = 8, children = [text("a"), text("b")])
```

属性→参数的映射与缺席处理，依赖「命名参数 + 默认值」是否落地：

| 目标 | 属性→参数 | 缺属性 | 前提 |
| --- | --- | --- | --- |
| **函数** | 按名绑定（属性名 = 形参名） | **函数默认值** | 需 `流星语言命名参数与默认值设计-v1.md` 落地 |
| **struct** | 按字段名绑定 | **struct 字段默认值** | 需字段默认值特性（另立条目） |
| 前置方案（若上述未落地） | 按名匹配后**按声明顺序重排**，缺席由表补常量 | schema 表驱动 | 本文初版设想，现降级为备选 |

因此 `column(8, [...])` 这种**位置式**展开只在「目标函数没有命名参数」时作为回退形态使用；默认情形是写成命名调用，因为属性天然无序、可省略。

## 6. UI 树与通用数据怎么统一（作者问题 1 的答案）

三层结构，自下而上：

| 层 | 内容 | 谁用 | 是否必需 |
| --- | --- | --- | --- |
| **L1 中立元素树** | `xml`...`` → `XmlNode` | 通用数据场景 | ✅ 必需（基座） |
| **L2 内置 UI 转换器** | `ui`...`` → builder 调用 | UI 场景 | 可选（不用 `ui` 前缀就完全不介入） |
| **L3 用户转换器** | `#[dsl]` 注册 | 任意 DSL | 可选 |

**为什么不是「一棵树两用」**：那需要类型信息（§1.2），不可行。**为什么 L1 必须是纯数据**：通用数据场景不能要求用户先写一套 builder；而且纯数据天然可序列化、可测试、可 diff。

**如果要「数据树 → UI 树」**：用户可以在 L3 写一个遍历 `XmlNode` 生成 Widget 的函数，这比在语言层做「类型驱动解释」便宜得多，也更可调试。

## 7. 扩展任意 DSL（作者问题 2 的答案）

### 7.1 注册形态

```text
// 用户在自己的包里声明一个展开器
#[dsl(prefix = "sql")]
fn sql_expand(src: str, span: Span) -> Expr {
    // 返回 lx 表达式 AST（由内建构造器拼装）
    ...
}
```

| 项 | 取值 |
| --- | --- |
| 注册载体 | 项前属性 `#[dsl(prefix = "...")]`（复用 `attrs()`，`parser.rs:418` 只支持项前——正好够用） |
| 展开器签名 | `fn(src: str, span: Span) -> Expr`（或 `-> Item` 若要产出声明的展开器） |
| 冲突检测 | 同一 prefix 注册两次 → 报错（`LX0330`） |
| 前缀名合法性 | 复用 ident 规则（禁 `__`，`lexer.rs:451`） |

### 7.2 展开器能做什么、不能做什么

| 能力 | v1 | 理由 |
| --- | --- | --- |
| 读 `src` 原文、`span`/`content_start` | ✅ | 展开器需要它解析文本 |
| 返回拼装好的 `Expr`/`Item` AST | ✅ | 展开的全部产物 |
| **调用任意 lx 函数**（在编译期执行） | ❌ v1 | 需要编译期解释器/CTFE，成本量级远超本稿 |
| 访问类型信息 | ❌ | sema 还没跑（§1.2） |
| 产出诊断并定位到宿主行 | ✅ | 用 `content_start` 偏移 |
| 自己再发起词法/语法分析 | ✅（受限） | 只能用它自己的解析器，不能递归用 lx parser 解析 DSL 内容（会与 lx 语法混淆） |

**这条「不能在展开期执行任意 lx 函数」是 v1 最重要的边界**：它把「可扩展」控制在「文本 → AST 拼装」范围内，避免引入编译期解释器。用户想要更复杂的行为，应该在**运行时**做（展开器只产出一个调用，调用里传原文）。

### 7.3 与 `derive` 的关系

两者是**同一挂点上的两段**（§5.1），共享收益：

| 维度 | `#[derive]` | `#[dsl]` |
| --- | --- | --- |
| 消费时机 | parse 之后 | parse 之后（先于 derive） |
| 输入 | 类型声明（有完整 AST） | 字面量原文（只有字符串） |
| 输出 | `impl` 块 | 任意 AST 片段 |
| 注册方式 | 类型上的属性 | 函数上的属性 |
| 组合 | 可被 DSL 产出的类型使用（若顺序正确） | 不依赖 derive |

**不新造第二套机制**，这是有意的：两套并行的展开系统会让「谁先谁后」「谁能看见谁」变成长期负担。

### 7.4 前缀表在哪维护

| 选项 | 说明 | 评价 |
| --- | --- | --- |
| A 编译期从源码收集（扫描 `#[dsl]` 声明） | 与 derive 一致，无需额外配置 | **推荐**：多包时靠「已解析到哪些包」决定可见性 |
| B `lx.toml` 里列出 | 显式、可跨包 | 多一处配置要同步 |
| C 全局固定内置表 | 最简单 | 无法扩展，不满足诉求 |

多包可见性问题：`#[dsl]` 声明在依赖包里、调用点在本包——建议按「同名 prefix 取最近声明」+ 「歧义报错」，具体见 P8。

## 8. 卫生性、错误映射与工具链

### 8.1 卫生性（hygiene）

| 风险 | 本架构下的情况 |
| --- | --- |
| 生成的绑定名与用户变量撞名 | **几乎不发生**：展开产物是「用户标识符 + 既有 API 调用」或纯数据，不合成新绑定。这是相对宏系统的巨大优势 |
| 确需临时量 | 复用 codegen 的 `_tmp{block_id}`（`codegen.rs:11641`）、`_rtry{id}`（`:14891`）命名套路，或让展开器只在内部表达式里用 `let` |
| `__` 撞 mangle | lexer 已在标识符层禁 `__`（`lexer.rs:451`），DSL 前缀名沿用该规则即可 |
| 标签名映射到用户可见符号 | `ui` 转换器解析出的 `text`/`Column` 会参与正常的名字解析 → 不存在「看不见的绑定」，用户能直接搜到 |

**结论**：只要坚持「不合成绑定」和「不藏符号」，卫生性是免费的，不需要 hygienic macro 那套复杂机制。

### 8.2 错误映射

```text
xml`
  <config>
    <item>${a + }</item>     ← 内嵌 lx 表达式文法错误
  </config>`
```

- `${ ... }` 子表达式：**复用现状**。parser 用 `content_start` 偏移重新词法化（`parser.rs:1997`），错误行列已能落到宿主文件。
- DSL 自身的语法错误（如标签未闭合）：展开器用 `span.start + 相对偏移` 计算真实位置，产 `Diag`。
- 建议新增错误码段 **`LX0330`–`LX0339`**（当前最大 `LX0315`），初稿分配：

| 码 | 含义 |
| --- | --- |
| `LX0330` | 同一前缀被重复注册 |
| `LX0331` | 未注册的前缀（`foo`...`` 而 `foo` 不在表内） |
| `LX0332` | DSL 内容语法错误（标签未闭合、属性缺值等） |
| `LX0333` | 多根元素 / 无根元素 |
| `LX0334` | 不支持的 XML 特性（DOCTYPE / CDATA / 命名空间） |
| `LX0335` | `ui` 转换器找不到对应符号（`<text>` 没有名为 `text` 的函数） |

### 8.3 工具链

| 工具 | 影响 | 动作 |
| --- | --- | --- |
| `lx fmt` | **无影响**：Template 是 opaque range（`fmt.rs:128`） | 无需改动 |
| tree-sitter | 加 `prefixed_template_string` 一条 token 规则 | 约 3–5 行，参照 `grammar.js:398-399` |
| LSP 补全 / 高亮 | 前缀名可高亮；内容内部暂不解析 | 阶段 2 再做嵌套高亮 |
| `lx doc` | DSL 里的 `${}` 不产文档 | 无需改动 |
| `debug`/错误渲染 | 依赖 span，已具备 | 无需改动 |

## 9. 明确不借鉴（省得以后重复讨论）

| 方案 | 不做的理由 |
| --- | --- |
| `<>` 字面量进语法 | Scala 3 已列为 dropped；lx 的 `<` 歧义更重（比较 + 泛型 + 不合并 `<<`）；要改 grammar/fmt/LSP 全链路 |
| 完整 token 级宏（`quote!`/`unquote`/匹配器/卫生重命名） | 从零建；lx 的 parser 是手写递归下降，无 token 树抽象 |
| SwiftUI 式结果构建器（块语句变换 + 类型驱动） | 需要「块内语句 → builder 调用」的语义分析改造，最贵；且依赖类型信息（§1.2 不可行） |
| 运行时解析 DSL 字符串 | 丢掉编译期检查，正是要避免的 |
| 展开期执行任意 lx 函数（CTFE） | 需要编译期解释器，量级远超本稿；用户可在运行时做 |
| 靠期望类型选择展开规则 | `sema` 只读、不改写 AST（§1.2） |
| 泛型别名式「同名不同类型」映射（MoonUI 教训 1） | 方法登记键是 `(所有者, 名)`，必撞 4056 |

## 10. 必须作者拍板的问题

| # | 问题 | 选项 | 推荐 |
| --- | --- | --- | --- |
| P1 | 宿主形态 | A sigil / B `xml { }` 块 / C `<>` 字面量 | **A**（B 阶段 3，C 不做） |
| P2 | `xml` 展开产物 | A `XmlNode` 纯数据树 / B 直接 builder / C 双模（看内容） | **A**（§5.2、§6） |
| P3 | `ui` 标签→目标的映射 | A 小写=自由函数、大写=类型（§5.4）/ B 显式 schema 表 / C 一律 `Tag::new` | **A 起步 + B 兜底**（`<menu-row>` 这类需要 B） |
| P4 | 多根 / 片段是否允许 | A 单根（报错）/ B `Vec<XmlItem>` 片段 / C 自动包 `<fragment>` | **A**；需要片段时用户显式写 `<fragment>` 根 |
| P5 | 数字实体 `&#65;` | A 支持 / B 不支持 | **A**（成本低，兼容性好） |
| P6 | 属性表示 | A `Vec<(str,str)>` 保序 / B `Map<str,str>` | **A**（§5.2）；若要 Map 由用户自建 |
| P7 | `d` 模板是否收编进前缀表 | A 收编（统一一条路径）/ B 保持单字节特例 | **A**（长期一致；注意 `d` 的 dedent 语义要保留） |
| P8 | 跨包前缀可见性 | A 最近声明优先 + 歧义报错 / B 显式 `import dsl` | **A**（v1 简单；B 后续） |
| P9 | 展开器能否产出 `Item`（声明） | A 只能 `Expr` / B `Expr` 或 `Item` | **A v1**；B 是「生成函数/类型」这类高级用法 |
| P10 | `ui` 转换器的 attributes→参数映射 | A 按参数名匹配（靠命名参数 + 默认值）/ B 位置重排 + 表补默认 / C 显式 `#[ui_attr]` 标注 | **A**，依赖 `命名参数与默认值设计-v1` 落地；未落地前退回 B。见 §5.4 |
| P11 | 是否允许 DSL 内再嵌套 DSL | A 不允许 / B 允许 `${...}` 里出现 | **B**（`${...}` 是普通表达式，天然可嵌套） |

## 11. 分期落地（成本从低到高）

| 阶段 | 内容 | 验证 |
| --- | --- | --- |
| **0 通路** | lexer 前缀识别 + 展开为 `str`（不解析 XML） | `sql\`x\`` 能展开成字符串常量；证明「前缀 → 展开器 → AST」链路通 |
| **1 内置元素树** | XML 解析器 + `XmlNode`/`XmlItem` 内建注入 + `xml`...`` → 数据树 + `content_start` 错误映射 + tree-sitter 一条规则 | 解析含属性/嵌套/插值/实体的样本；负向：未闭合标签报 `LX0332` |
| **2 UI 转换器** | `ui`...`` + 标签映射规则（P3/P10）+ 子节点作构造参数（MoonUI 教训 3） | `<column><text>a</text></column>` → `column([text("a")])`；缺失符号报 `LX0335` |
| **3 用户扩展** | `#[dsl]` 注册表（P8/P9）+ 前缀冲突检测 | 注册 `sql` 前缀，展开出用户自定义 AST；重复注册报 `LX0330` |
| **4 可选** | 块形态 `xml { }`（parser 支持原样捕获） | 仅在 sigil 有明显痛点时才做 |

## 12. 风险

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| 前缀名与现有标识符冲突（用户有个叫 `xml` 的变量） | `xml\`` 被当成模板而非变量调用 | 只在「标识符后紧跟反引号」时触发；变量后跟反引号本就是语法错误，冲突面很小 |
| `ui` 转换器依赖用户 API 约定 | 换了 UI 框架就得换约定 | 映射规则可配置（P3/P10）；先支持一个框架 |
| 展开期无类型信息导致「错误延后」 | 标签写错要到 sema/codegen 才报 | 阶段 2 引入「展开后立即做一次轻量名字存在性检查」 |
| XML 解析器成为攻击面（畸形输入） | panic | 解析器要求纯函数 + 错误恢复；用 fuzz 或至少一组畸形样本 |
| 老师/用户期待「类型驱动」 | 与 React 直觉不符 | 文档明确写「语义由前缀决定」，见 §6 |

## 13. 与 TASKS.md 的关系

- TASKS.md **当前没有** DSL/宏/元编程条目（本轮 grep 确认）。
- 本稿是该特性的「设计先行」产出，**不另立看板条目、不改动看板**——是否登记由作者决定。
- 若登记，建议作为 P2 级（比 FFI 轻：不改 ABI、不动所有权、不动构建链），并把 §9「明确不借鉴」写进表下注记。
- 实现开工前若 §10 的 P1–P11 有结论，先回填本稿再动代码。

## 附录 A：本轮取证来源

- **lx 现状**：`lexer.rs:21-23`（Template token）、`:404-405`（d 前缀）、`:440-452`（ident，含 `__` 禁用）、`:6`（`<<` 不合并）；`parser.rs:12-20`（parse_program 流水线）、`:418`（attrs 唯一调用点）、`:1997`（content_start 偏移）、`:586/:1472`（泛型起始）、`:1656`（`BinOp::Lt`）；`sema.rs:582`（check 只读）、`:644/:715`（内建注入）、`:7663`（struct_lit）；`codegen.rs:5031-5033`（struct 发射）、`:11641/:14891`（临时名）；`fmt.rs:126-133`（opaque ranges）；`derive.rs:1/:20`；`grammar.js:398-399`。均为 `main` HEAD `4a6e72d` 当次读数。
- **外部证据**：Scala 3 文档 `docs.scala-lang.org/scala3/reference/dropped-features/xml.html`（XML literals dropped，替换为 `xml"""..."""`）。
- **MoonUI 实测**：`shared/MoonUI/packages/moonui/declarative.mbt`（509 行）头注三条偏差；`shared/MoonUI` 全库 1173 个 `.mbt`、`extern "c"` 926 处、`#borrow` 452 处。
- **取值声明**：上述行号、条数都是 2026-12-15 的实测值；实现前请重新核，不要把本稿取值当永久定案。