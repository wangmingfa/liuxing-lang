# 流星语言 DSL 设计 v1

> 本文件是**设计稿**，只回答「DSL 怎么做、先定什么、哪些要拍板」，不改语法、不改语义、不动代码。
> 文中的 Liuxing 片段一律标 `text`，C 片段标 `c`，TOML 标 `toml`，都不参与 `lx check` 的编译校验（门禁会跳过没有 `lx` 围栏的文件）——DSL 语法本身还没实现，无法编译。
> 现状基线：初稿实测于 `main` HEAD `4a6e72d`；**2026-12-16 复查于 `61f973e`**，修了 §7 的自相矛盾、补了 §4.5、把若干偏了的行号改对（见附录 A）。
> 结论摘要第 6 条与 §7 已按复查结论重写：初版「用户 `#[dsl]` 写 lx 函数返回 `Expr`」不成立，见 P13。
> 目标确认（作者 2026-12-15）：**既要能表达 UI 树，也要能表达通用数据**，并且**可扩展到任意类型的 DSL**。这两条诉求决定了 §5 的架构取向。
> **拍板记录（作者 2026-12-16）**：§10 的 P1–P14 已全部定案，结论写在各行「决定」列。其中 **P10/P14 选 A——先把「命名参数 + 参数默认值」做掉，DSL 的属性映射直接按名绑定、缺属性走真默认值**。因此 `流星语言命名参数与默认值设计-v1.md` 从「可选依赖」升级为**本稿阶段 2 的硬前置**，见 §11 前置 B 与 §14。

## 0. 结论摘要

1. **用带前缀的标记字面量（sigil），不用 `<>` 字面量。** 最硬的证据来自 Scala 3 官方文档：XML literals 已被列为 dropped feature（`-source:future` 下 `<foo/>` 是硬错误），官方替换方案就是 XML 字符串插值 `xml"""..."""`。而 lx 的 `<` 还同时承担比较运算符与泛型起始（`parser.rs:1354 ty`、`:1371 ty_core`），lexer 头注明确写着「`<<` / `>>` 不合并成单一记号」——把 `<>` 塞进表达式语法等于给 parser 埋一个系统性歧义，且要连带改 grammar / fmt / LSP / 高亮全链路。

2. **决定性约束：展开期拿不到类型信息。** `sema::check(prog: &Program)` 的签名是只读的（`sema.rs:582`：`pub fn check(prog: &Program) -> Vec<Diag>`），它**只产诊断、不改写 AST**；而 `parse_program`（`parser.rs:12-20`）里所有可插入的挂点——`lower_struct_methods`、`normalize_lifecycle_methods`、`derive::expand`——**全都在 sema 之前**。这意味着「靠期望类型决定标签怎么解析」（JSX/React 那套）在 lx 里**做不到**，除非引入「sema 后二次改写 AST」的新阶段。

3. **因此语义必须由前缀名承载，不能靠类型推断。** 这是本稿与直觉方案最大的分歧点：`xml`...`` 与 `ui`...`` 是两种不同的**语义**，而不是同一棵树在两种期望类型下的两种解释。

4. **UI 树与通用数据统一在「中立元素树」这一个基座上。** `xml`...`` 恒展开为一棵 `XmlNode` **纯数据树**（`enum XmlItem { Element(XmlNode), Text(str) }`）：通用数据场景**零注册、零配置**即可用，且因为 lx 已有 struct 字面量全链路（`sema.rs:7940` 的 `struct_lit`（基线）、`codegen.rs:1829`+`:8173` 的字段收集与 `instantiate_struct`），这棵树可以直接用现有类型系统表达，不需要新类型种类。

5. **UI 场景走第二个前缀 `ui`...``，由内置转换器把标签映射成 builder 调用**（`<text>` → `text(...)`，子节点作为**构造参数**传入）。这条设计绕开了摘要 2 的死结（不需要类型信息），同时保住了 UI 写法的可读性。为什么必须「构造参数传子节点」而不能「链式包裹」——见 §1.4 MoonUI 的第三条实测教训。

6. **「任意类型的 DSL」= 前缀表 + 编译器内展开器（§7 已重写）。** 语法层只差「一个标识符后紧跟反引号」这一种形态：`xml`、`ui`、`sql`、`css` 全是同一条 lexer 路径。**但初版设想的「用户写 `#[dsl]` 标注一个 lx 函数、返回 `Expr`」不成立**——`Expr`/`Span` 是 Rust 侧 AST 类型，lx 程序里不存在；且同一节又声明不做 CTFE，函数体没有执行时机。v1 改为：编译期能检查的 DSL 由编译器内建（`xml`/`ui`）；用户的新 DSL 可以在 `lx.dsl.toml` 里声明前缀与基座（`str` 不校验内容，`xml` 走内建语法 + 节点白名单 + 渲染函数，见 §7.4 / §11.3），零配置的轻量场景仍可用「运行时函数调用」形态（`sql_parse("原文")`）。

7. **lexer 侧有一个非平凡细节**：`d` 模板之所以能用单字节前缀判断（`lexer.rs:404`：`b'd' if self.peek_at(1) == Some(b'`')`），是因为 `d` 是单字母；多字母前缀（`xml`/`sql`）会先走 `ident` 分支（`lexer.rs:440`）读成完整标识符，**必须**在 ident 返回后检查「紧随反引号 + 名字在前缀表内」。这既是最小改动点，也恰好让前缀表成为天然的注册表。

8. **fmt 不会坏。** `fmt.rs:128` 把 `Tok::Template { .. }` 归入 **opaque ranges**（原样保留原文、不参与重排），所以新增前缀不影响格式化。这是 sigil 相对字面量的又一处优势。

9. **卫生性在本架构下几乎免费。** 展开产物是「用户源码里的标识符 + 既有 API 调用」或「纯数据结构」，不合成新的绑定名，因此不存在宏系统那种「生成名与用户变量撞名」的问题；若某处确需临时量，可复用 codegen 已有的 `_tmp{block_id}`（`codegen.rs:11641`）、`_rtry{id}`（`:14891`）命名套路。

10. **错误定位有现成基建。** `Tok::Template` 带 `content_start` 字段（`lexer.rs:23`），parser 已经用它把 `${ ... }` 子表达式重新词法化并偏移到正确位置（`parser.rs:1997`：`lex_at(trimmed, content_start + expr_start + lead, …)`）。DSL 展开器报「第 3 行第 14 列」能直接落到宿主文件的真实行列，不需要另建映射。

11. **`ui` 的属性映射依赖命名参数，已拍板先做。** 作者 2026-12-16 定 P10/P14=A：属性按名绑定、缺属性走形参默认值。这意味着《流星语言命名参数与默认值设计-v1.md》是阶段 2 的**硬前置**（§11 前置 B），展开产物必须是 `column(gap = 8, children = kids)` 的命名形状——`column(8, kids)` 在 P10=A 之后会直接撞 `LX0344`。两边接口约定见附录 B。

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
| struct 字面量 | 命名字段字面量全链路已通（`FieldInit { name, value }`） | `sema.rs:7940`（基线）/`:8797`（`61f973e`） |
| C 发射 | 用户 struct → `typedef struct {name} { 字段... }`，字段按声明顺序、无 packing | `codegen.rs:1829`（字段收集）+ `:8173`（`instantiate_struct`） |
| 内建类型注入 | `Option`/`Result` 走 `install_builtin_types()`；`Vec`/`Iter`/`Range` 按名字特判。**只注入 enum，无 struct 通道** | `sema.rs:729`（基线）/`:779`（`61f973e`） |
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

lx 的处境比 TS 更紧张：`<` 既是比较运算符（`parser.rs:1656` 的 `BinOp::Lt`）又是泛型起始（基线 `:1354 ty` / `:1371 ty_core`），而 lexer 刻意不合并 `<<`/`>>`（`lexer.rs:6`）以便泛型嵌套。**结论：`<>` 不进语法。**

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
- **不把运行时解析 DSL 当主路径**：那丢掉编译期检查。但 §7.0 的路线 A 作为**用户扩展的降级逃生舱**保留——内建 `xml`/`ui` 仍是编译期检查的主路径。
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
| 文本节点 | ✅ | 见下方「空白规则」 |
| `${expr}` 插值（文本与属性值） | ✅ | 复用现有 `${}` 通道，但**表示形态要改**，见 §4.5 |
| 注释 `<!-- -->` | ✅ 但丢弃 | 不产生产物 |
| 实体 `&lt; &gt; &amp; &quot; &apos;` | ✅ 五个基本实体 | 其余原样保留 |
| 数字实体 `&#65;` / `&#x41;` | ⚠️ P5 待定 | 建议 v1 支持 |
| DOCTYPE / CDATA / 处理指令 | ❌ | 报错 |
| 命名空间 `xmlns` / `x:foo` | ❌ | 报错（`:` 在 lx 里是路径分隔，见 SPEC-CORE） |
| 多根（片段） | ✅ 仅 `ui`；`xml` ❌ | `xml` 恒产单个 `XmlNode`，多根报错；`ui` 产 `Vec<Widget>`，允许片段（见 P4） |

**空白规则**（v1 必须写死，否则每个容器元素都会多出空 `Text` 子节点）：

- 只含空白的文本节点**默认丢弃**；
- 同一行内文本（与子元素同行）保留，首尾 trim；
- 需要保留原始空白时，用 `xml:space="preserve"` 属性（v1 只认这一个属性值，其余忽略）。

**反斜杠规则**：DSL 原文**不做 lx 反斜杠转义**。现状 `template_expr`（`parser.rs:2140-2151`）会剥掉 `\``、`\$`、`\\`，这对 DSL 是错的——XML 里 `\` 是普通字符。DSL 前缀路径只认一个逃生序列：`\`` 表示原文里的反引号；`\` 后接其它字符一律原样保留。这条必须在 lexer 分流时就定死（见 §4.2）。

### 4.5 字面量的内部表示（`${}` 的形态必须重新定义）

现状 `Tok::Template` 进 parser 就**无条件**走 `template_expr()`（`parser.rs:2349`），把整段变成「文本段 + `to_string(expr)` 拼接」的字符串表达式。DSL 不能复用这个结果：属性 `id="${x}"` 要的是值 `x`（lxui 稿 P12 还要按形参类型决定是否补 `&mut`），不是 `"x 的字符串"`；文本位置 `${items}` 还要能 spread 成多个子节点。

因此 parser 的 `Tok::Template` 分支要按「有没有前缀」分流，展开器拿到的是**分段结构**而非拼好的字符串：

```text
enum DslSegment {
    Text  { text: str, span: Span },   // 已做实体解码与空白规则处理
    Expr  { span: Span },              // ${...} 的区间占位，展开器按需再取子表达式
}

struct DslTemplate {
    prefix: str,
    segments: Vec<DslSegment>,
    content_start: usize,              // 落到宿主文件的字节偏移
}
```

- `Expr` 段本身**不带**已解析的表达式——因为属性位置要「值形态」、文本位置要「字符串形态」，由展开器决定后再调 `parse_expr_tokens`（现有 `content_start` 偏移机制，`parser.rs:1997` 直接复用）。
- 无前缀模板（`` `…` `` / `` d`…` ``）继续走今天的 `template_expr`，**行为一字不改**。
- 这条是 §8.2 错误映射与 lxui 稿 §8 属性映射的共同前置；不定它，两处都悬空。

## 5. 展开架构

### 5.1 流水线位置

```text
源码
  ↓ lexer            —— 识别 `prefix`...` → Tok::Template { prefix, raw, content_start }
  ↓ parser           —— Template → 占位节点：有前缀产 `DslTemplate`（分段，见 §4.5）；
                       无前缀仍走 `template_expr`（行为不变）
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
| 放进 `core/xml.lx`，不仿 `Option`/`Result` | `install_builtin_types()`（基线 `sema.rs:729`）只往 `self.enums` 里塞 enum，**没有 struct 注入通道**；`XmlNode` 是 struct，硬套要新造机制。走 `CORE_FILES`（`module.rs:195`）加一行 + 短名兜底解析（`struct_key_of` 的「模块后缀唯一」口径，`sema.rs:926-940`，`FfiError → core::ffi::FfiError` 已有先例）即可零新机制 |
| 不放进 `xml` 展开器的「私有」类型 | 必须公开，否则用户无法遍历；名字冲突风险用 `XmlNode`/`XmlItem` 这种带前缀名规避 |
| 复用 struct 字面量而非新类型种类 | `sema.rs:8656` 已支持命名字段字面量，codegen 在 `:1879-1910` 收集字段、`:8597 instantiate_struct` 发射 typedef → **零新类型系统工作**。已实测递归 enum + `Vec<(str,str)>` 字段 + `Vec::new()`+`push` 构造全链路通过 |

### 5.3 两条路线：数据树 vs builder

| 前缀 | 展开产物 | 目标 | 是否需要注册 |
| --- | --- | --- | --- |
| `xml` | `XmlNode` 纯数据树 | 通用数据（配置、文档、协议载荷、测试固件） | ❌ 内置，零配置 |
| `ui` | builder 调用链（子节点作构造参数） | UI 树（Widget 一类） | ❌ 内置（但依赖用户侧 API 约定） |
| 用户自定义（如 `sql`） | 编译器内建展开器（B 路线）或运行时函数调用（A 路线） | 任意 | 进编译器才能用前缀；否则直接调函数 |

**关键点**：`xml` 与 `ui` 是**两种语义**，不是「同一棵树在不同期望类型下的两种解释」。这是因为摘要 2 那条约束——展开期没有类型信息，无法「看期望类型决定解释」。

### 5.4 `ui` 转换器的映射规则

标签名 → 目标调用的解析，v1 建议**语法约定**：

| 标签形态 | 映射 | 示例 |
| --- | --- | --- |
| 全小写 | 同名**函数**（自由函数，不走方法登记） | `<text>` → `text(...)` |
| 首字母大写 | 同名**类型**的构造（关联函数或结构体字面量） | `<Column>` → `Column::new(...)` |
| 含 `-` 或 `_` | 转成 camel/snake 后查同名函数（若不存在报错） | `<menu-row>` → `menu_row(...)` |

**为什么小写走自由函数而不是方法**：MoonUI 教训 1——方法登记键是 `(所有者, 名)`，同名不同类型必撞；自由函数没有这个问题。

**子节点怎么传**：按 MoonUI 教训 3，**必须是构造参数**，且按 P10/P14 走命名实参：

```text
ui`<column gap="8"><text>a</text><text>b</text></column>`
  ⇒ { let mut __kids = Vec::new(); __kids.push(text("a")); __kids.push(text("b"));
      column(gap = 8, children = __kids) }
```

两处仍然不能写成「想当然」的形态，都有实测依据：

1. **`children = [text("a"), text("b")]` 不行**——数组字面量不是 `Vec`（`[("k","v")]` 赋给 `Vec<(str,str)>` 报 `LX0211`）。`Vec::new()`+`push` 的块表达式已实测可编译（块表达式作 struct 字段初值、`Vec<X>` 作参数均通过）。「集合初始化字面量」落地后才可退化成 `[...]`。
2. **`column(8, kids)` 也不是回退方案**——P10 选 A 后，目标函数形参带 `~`，位置调用直接报 `LX0344`（命名参数稿 §3.3）。**所以 DSL 阶段 2 之前必须先落命名参数**，否则展开产物根本编译不过。

临时名 `__kids` 只在展开产物内部，不与用户标识符撞（§8.1）。展开器必须根据目标 `FnDecl` 上有无 `~` 决定发「命名形状」还是「位置形状」（命名参数稿 §12 末段已写明这条要求）。

属性→参数的映射分两步，**第二步是 lxui 稿 §8 的结论，本稿原先漏了**：

| 步 | 作用 | 依赖 |
| --- | --- | --- |
| ① 按名匹配 | 属性名 = 形参名/字段名，决定喂给哪个参数 | 无（纯语法） |
| ② 按声明决定值形态 | 读目标 `FnDecl` 的形参类型：`i64` 发整数、`f64` 发浮点、`Align` 发 `Align::Center`、`&mut str` 补 `&mut` | 展开期能读整份 `Program` 的声明 AST（见 §7.2） |

缺席属性的处理（**P14 已定**）：

| 目标 | 缺属性 | 前提 |
| --- | --- | --- |
| **函数** | 走**形参默认值**（P14=A） | **硬前置**：`流星语言命名参数与默认值设计-v1.md` 先落地 |
| **struct** | 走**字段默认值**（P14=B，另立） | 字段默认值特性；未落地前展开器按声明顺序补常量，缺一个报 `LX0365` |

## 6. UI 树与通用数据怎么统一（作者问题 1 的答案）

三层结构，自下而上：

| 层 | 内容 | 谁用 | 是否必需 |
| --- | --- | --- | --- |
| **L1 中立元素树** | `xml`...`` → `XmlNode` | 通用数据场景 | ✅ 必需（基座） |
| **L2 内置 UI 转换器** | `ui`...`` → builder 调用 | UI 场景 | 可选（不用 `ui` 前缀就完全不介入） |
| **L3 用户转换器** | 编译器内建表（B）或运行时函数（A） | 任意 DSL | 可选 |

**为什么不是「一棵树两用」**：那需要类型信息（§1.2），不可行。**为什么 L1 必须是纯数据**：通用数据场景不能要求用户先写一套 builder；而且纯数据天然可序列化、可测试、可 diff。

**如果要「数据树 → UI 树」**：用户可以在 L3 写一个遍历 `XmlNode` 生成 Widget 的函数，这比在语言层做「类型驱动解释」便宜得多，也更可调试。

## 7. 扩展任意 DSL（作者问题 2 的答案）

> **本节初版有一个自相矛盾，必须重写。** 初版写的是「用户用 `#[dsl(prefix="sql")]` 标注一个 lx 函数，签名 `fn(src: str, span: Span) -> Expr`」，但：
> 1. `Expr` / `Span` 是**编译器 Rust 侧的 AST 类型**，lx 语言里不存在，用户既写不出这个类型也构造不出一棵 AST；
> 2. 同一节又写「不能在展开期执行任意 lx 函数（需 CTFE，不做）」——那这个 lx 函数体到底在什么时机跑？没有时机。
>
> 两条放在一起就是不成立的设计。下面给出两条**互斥**的可行路线，v1 必须二选一（新增 P13）。

### 7.0 两条互斥路线（P13）

| 路线 | 展开器写在哪 | 编译期检查 | 谁能扩展 | 代价 |
| --- | --- | --- | --- | --- |
| **A 运行时展开器** | 普通 lx 函数，在**运行时**解析原文 | ❌ 丢掉（与 §2 非目标冲突，须显式降级） | 任何用户，零编译器改动 | 语法错误要到运行期才暴露 |
| **B 编译器内展开器** | 编译器 Rust 侧，按前缀注册 | ✅ 保持 | 只能改编译器（`xml`/`ui` 就是这样） | 「任意用户可扩展」退化成「加进编译器才能扩展」 |

**推荐：v1 走 B + 对用户开放「运行时逃生舱」**——即：
- 编译期能检查的 DSL（`xml`、`ui`）由编译器内建，这是本稿真正的价值；
- 用户想要新 DSL，先用**运行时**形态（路线 A 的降级版）：直接写普通函数调用并把原文字符串传进去（`sql_parse(\`select ... ${min}\`)` 或 `sql_parse("原文")`），写起来就是一句调用，不需要任何新机制；要插值就用模板字符串（编译期拼成普通 `str`），不会引入新前缀；
- 若某类 DSL 证明长期高频，再走 B 把它收进编译器；
- 阶段 3 已落地该口径：未注册前缀 `foo\`...\`` 统一报 `LX0361`，提示改走运行时函数调用（见 §11.2）。

**不建议 v1 就做「用户可注册编译器内展开器」**：那需要一个插件 ABI（dlopen 或编译期动态链接 .so），在 lx 现有「单 crate 编译」架构里是全新的一条链，成本远超本稿。原稿 `#[dsl]` 的诉求在这个前提下不成立。

### 7.1 注册形态（按 B 路线）

编译器内建表，**不是用户可写的属性**：

```rust
// 编译器内部：前缀 → 展开器函数指针
// 位置：crates/lx/src/dsl.rs（新增），与 derive.rs 同层
fn expand(prog: Program, diags: &mut Vec<Diag>) -> Program;
```

| 项 | 取值 |
| --- | --- |
| 前缀表 | 编译器内置的两条（`xml`、`ui`）+ 将来 B 路线新收编的 |
| 冲突检测 | 内置表内重复 → 编译期 panic（开发期发现，不是用户错误） |
| 前缀名合法性 | 复用 ident 规则（禁 `__`，`lexer.rs:451`） |
| 未注册前缀 | 遇到 `foo\`...\`` 而 `foo` 不在表内 → 报 `LX0361`（提示「该前缀未注册；若想要运行时 DSL，请直接调用函数并传字符串」） |

**用户侧不再有 `#[dsl]` 属性**。v1 用户能做的只有：

```text
// 路线 A 的降级形态：普通函数调用 + 模板字符串传原文，零新机制
let min = 18
let q = sql_parse(`select id from users where age > ${min}`)
// 不插值时普通字符串即可：sql_parse("select id from users")
```

## 7.2 展开器能做什么、不能做什么

（这张表对路线 B 有效；路线 A 的展开器就是普通运行时函数，不受此约束。）

| 能力 | v1 | 理由 |
| --- | --- | --- |
| 读 `src` 原文、`span`/`content_start` | ✅ | 展开器需要它解析文本 |
| 返回拼装好的 `Expr`/`Item` AST | ✅ | 展开的全部产物 |
| **调用任意 lx 函数**（在编译期执行） | ❌ v1 | 需要编译期解释器/CTFE，成本量级远超本稿 |
| **读整份 `Program` 的声明 AST**（`FnDecl` 的形参名/类型、`struct` 字段）+ | ✅ **必须** | 这是 §5.4 第②步（按形参类型决定值形态）与 lxui 稿 P12 的唯一依据；**它和「访问类型信息」是两回事**——声明是 parser 产物，sema 结果才是拿不到的 |
| 访问 **sema 结果**（类型推断、借用检查结论） | ❌ | sema 还没跑（§1.2） |
| 产出诊断并定位到宿主行 | ✅ | 用 `content_start` 偏移 |
| 自己再发起词法/语法分析 | ✅（受限） | 只能用它自己的解析器，不能递归用 lx parser 解析 DSL 内容（会与 lx 语法混淆） |

**初版把「声明 AST 可见」和「类型信息不可见」混成一条**，导致 lxui 稿整条属性映射在 DSL 稿里找不到依据。上面这行是补上的缺口，必须保留。

**「不能在展开期执行任意 lx 函数」仍是 v1 最重要的边界**：它把「可扩展」控制在「文本 → AST 拼装」范围内，避免引入编译期解释器。用户想要更复杂的行为，应该在**运行时**做。

### 7.3 与 `derive` 的关系

两者是**同一挂点上的两段**（§5.1），共享收益：

| 维度 | `#[derive]` | `dsl::expand`（B 路线） |
| --- | --- | --- |
| 消费时机 | parse 之后 | parse 之后（先于 derive） |
| 输入 | 类型声明（有完整 AST） | 字面量分段 + 整份 `Program` 声明 |
| 输出 | `impl` 块 | 任意 AST 片段 |
| 注册方式 | 类型上的属性 | 编译器内置前缀表 |
| 组合 | 可被 DSL 产出的类型使用（若顺序正确） | 不依赖 derive |

**共用同一个挂点**，这是有意的：两套并行的展开系统会让「谁先谁后」「谁能看见谁」变成长期负担。

### 7.4 前缀表在哪维护

**已按配置驱动落地**（2026-12-18，见 §11.3）：前缀表 = 编译器内建的两条（`xml`、`ui`）+ `lx.dsl.toml` 里的 `[[dsl]]` 声明。`lx.dsl.toml` 只声明「前缀 → 基座语法（`str`/`xml`）+ 渲染函数映射」，展开器仍是编译器内建的（`str` 走模板拼接、`xml` 走内建 XML 子集解析 + 节点白名单），不执行用户写的 lx 代码、不引入插件 ABI，§7.2「不能在展开期执行任意 lx 函数」的边界不变。

| 选项 | 说明 | 评价 |
| --- | --- | --- |
| A 编译器内置表 | 内建 `xml`/`ui`，随编译器发布 | ✅ 保留（内置前缀）；其它前缀不再需要改编译器 |
| B 从源码收集 `#[dsl]` 声明 | 初版设想 | ❌ 已撤销：用户写不出 AST 类型（§7.0） |
| C `lx.dsl.toml` 声明配置 | 显式、可跨包、与 `lx.toml` 同级 | ✅ **已落地**（§11.3）：`[[dsl]]` 定义 `prefix`/`base`/`roots`/`sep`/`render`/`text_render`，`[[dsl.node]]` 定义 `tag`/`render` 与可选的属性白名单 `attrs`；`str` 基座可开 `roots = "fragment"` + `sep` 按顶层分隔符切多段；TOML 值子集支持字符串/数字/布尔/数组/内联表；支持 LSP 补全 |

**多包可见性与作用域**：`lx.dsl.toml` 按**每个源文件所在目录**独立解析（见 §11.3「多作用域」）：单文件模式下从源文件所在目录向上找第一个 `lx.dsl.toml`；包模式下先看源文件所在目录，再向上找到包根（`lx.toml` 所在目录）就停、只看包根同目录的 `lx.dsl.toml`。一次模块展开涉及的每个源文件（入口、同包子模块、依赖包文件）各用自己的目录作用域配置：入口包的配置不会越包泄漏给依赖包，依赖包自带 `lx.dsl.toml` 只作用于依赖包内，同包多模块的子目录配置优先于包根配置且兄弟目录互不串用；未命中任何配置的文件落到空配置（只有内置 `xml`/`ui`）。同一文件内前缀重复注册或覆盖内置前缀报 `LX0360`（取代原稿「全局唯一，内置表决定」的 P8 口径，见 §11.3）。`lx.dsl.toml` 由 `lx check`/`lx build`/`lx run`/`lx test`/LSP 自动加载，展开涉及的**所有**作用域配置（路径 + 原文）都进入检查缓存键，任一作用域配置出错都会输出诊断并中止构建。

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
- **码段先纠错**：本稿初版写「新增 `LX0330`–`LX0339`」，但复核 `main` 发现 **`LX0330`/`LX0331`/`LX0332` 早在 2026-12-16 已被 FFI 占掉**（`38c05a0` 阶段 5、`5156602` 阶段 7），当前真实最大码不是 `LX0315` 而是 `LX0336`（`6d39481` parser 语句分隔）。所以 DSL 不能用 0330–0339 这段，改为 **`LX0360` 起**：

| 码 | 含义 |
| --- | --- |
| `LX0360` | 同一前缀被重复注册（阶段 4 起在 `lx.dsl.toml` 里命中：覆盖内置前缀或重复声明同一 `prefix`） |
| `LX0361` | 未注册的前缀（`foo`...`` 不在内置 `xml`/`ui` 也不在 `lx.dsl.toml`；阶段 3 已落地，提示改走运行时函数调用或写配置） |
| `LX0362` | DSL 内容语法错误（标签未闭合、属性缺值等；`xml` 与配置 `base = "xml"` 共用；`ui` 的 spread/`{}`/`::` 路径语法错误同码） |
| `LX0363` | 多根元素 / 无根元素（`xml` 与配置 `base = "xml"` 的 `single` 模式；`ui` 与 `fragment` 合法） |
| `LX0364` | 不支持的 XML 特性（DOCTYPE / CDATA / 命名空间；`xml` 与配置 `base = "xml"` 共用；`ui` 单冒号标签同码） |
| `LX0365` | `ui` / 配置基座展开失败且没有专属码：找不到对应符号（函数/类型/关联函数）、标签未在 `[[dsl.node]]` 登记、属性不在该标签 `attrs` 白名单里、重复属性、`content` 同时来自属性与文本、目标没有 `children` 形参却收到元素子节点、spread 重复/目标不支持、多 spread 根无类型锚、struct 缺无法补常量的字段；`str` 基座 fragment 无非空段或 `render` 无返回类型 |
| `LX0366` | `lx.dsl.toml` 配置不合法（TOML 形状/字段/取值错误，含值类型不符、`attrs` 非法/重复、`sep` 用法不合法，阶段 4 新增） |

**「表达式后多余记号」不占新码（P15）**：它是 parser 缺陷（见 §12.1），实际实现复用了 `LX0336`（`6d39481`）。`LX1002` 的推荐保留为「语义位置未定时的兜底」，但已不再是本条的必要动作。

**码段归属（`LX0330`–`LX0359` 已被占用，勿再分配）**：`LX0301`–`LX0332` FFI 与属性、`LX0336` parser 语句分隔、`LX0340`–`LX0345` 命名参数稿、`LX0346`–`LX0359` lxui 稿。**DSL 取 `LX0360` 起**；新增设计稿从 `LX0370` 起（给 DSL 留足 `0360`–`0369`）。

#### 8.2.1 `ui` 专属码拆分（`LX0346`–`LX0352`，2026-12-19 落地）

通用 `ui` 转换器与配置 `base = "xml"` 的展开引擎共用一套诊断，原先所有展开失败都报一个 `LX0365`，编辑器里无法按「未知属性 / 枚举值写错 / 子节点类型不对」分流。2026-12-19 按 lxui 稿 §5.10 的编号把其中边界清楚的部分拆成专属码，编号与 lxui 稿对齐（不新开段）：

| 码 | 触发 | 从 `LX0365` 搬出的场景 |
| --- | --- | --- |
| `LX0346` | 属性在目标形参/字段表里不存在 | 函数/`Type::new` 目标的未知属性、struct 字面量目标的未知字段（配置 `[[dsl.node]]` 的 `render` 目标同口径） |
| `LX0347` | 属性值映射不到声明的枚举变体 | 变体名不存在；或变体带载荷、必须改用 `${expr}` 构造 |
| `LX0348` | 未知的 `on_*` 事件属性 | 目标没有同名形参/字段且属性名以 `on_` 开头（普通未知属性仍 `LX0346`），为 lxui 的事件属性留出口 |
| `LX0349` | 子节点无法按父 `children: Vec<T>` 收拢 | 子标签或文本渲染的返回类型不是 `T`；`children` 形参不是 `Vec<T>`；`children` 形参缺类型标注 |
| `LX0351` | 属性值形态与声明类型不匹配 | 整数/浮点/`bool` 字面量解析失败；类型只能从 `${expr}` 取值；字面量映射不到该类型；无值布尔属性目标不是 `bool`/`Option<bool>`（或缺类型标注）；回调属性值不是合法函数名；整数/浮点属性与文本插值拼接 |
| `LX0352` | `&mut str` 属性的绑定目标不是变量/字段路径 | 属性写成字面量文本（`label="hi there"`），无法生成 `&mut` 位置；`&str` 不受影响 |

保留不占用或留给 lxui 运行时的码：

- `LX0350`（W 级「列表插值缺 key」）——通用转换器没有 key/damage 语义，等 lxui 运行时接线再启用；
- `LX0353`（`class` 名在 `Theme` 里查不到）——同上，属 lxui 框架侧；
- `LX0354`（`ui` 里出现 DOCTYPE/命名空间）——lxui 稿自己注明「沿用 DSL 稿 `LX0364` 口径」，所以 `ui` 的单冒号标签与 DOCTYPE 仍报 `LX0364`，该码不再使用；
- `LX0355`–`LX0359` 保持未分配。

未搬走的场景仍报 `LX0365`：找不到符号、标签未在 `[[dsl.node]]` 登记、`attrs` 白名单外属性、重复属性、`content` 双来源、目标没有 `children` 形参、spread 重复/目标不支持、struct 缺无法补常量的字段、多纯 spread 根无类型锚、`str` 基座 fragment 空段与 `render` 无返回类型。

### 8.3 工具链

| 工具 | 影响 | 动作 |
| --- | --- | --- |
| `lx fmt` | **无影响**：Template 是 opaque range（`fmt.rs:128`） | 无需改动 |
| tree-sitter | 加 `prefixed_template_string` 一条 token 规则 | 约 3–5 行，参照 `grammar.js:398-399`。**注意 grammar 有 3 份副本**：`extensions/tree-sitter-lx/grammar.js`、`extensions/.grammar-repo/grammar.js`、`extensions/zed-lx/grammars/lx/grammar.js`（后两份当前一致，第一份不同）——三份都要同步，别只改一份 |
| LSP 补全 / 高亮 | 前缀名可高亮；内容内部暂不解析 | 阶段 2 再做嵌套高亮 |
| `lx doc` | DSL 里的 `${}` 不产文档 | 无需改动 |
| `debug`/错误渲染 | 依赖 span，已具备 | 无需改动 |

## 9. 明确不借鉴（省得以后重复讨论）

| 方案 | 不做的理由 |
| --- | --- |
| `<>` 字面量进语法 | Scala 3 已列为 dropped；lx 的 `<` 歧义更重（比较 + 泛型 + 不合并 `<<`）；要改 grammar/fmt/LSP 全链路 |
| 完整 token 级宏（`quote!`/`unquote`/匹配器/卫生重命名） | 从零建；lx 的 parser 是手写递归下降，无 token 树抽象 |
| SwiftUI 式结果构建器（块语句变换 + 类型驱动） | 需要「块内语句 → builder 调用」的语义分析改造，最贵；且依赖类型信息（§1.2 不可行） |
| 运行时解析 DSL 当**主路径** | 丢掉编译期检查；只保留为 §7.0 路线 A 的用户逃生舱 |
| 展开期执行任意 lx 函数（CTFE） | 需要编译期解释器，量级远超本稿；用户可在运行时做 |
| 靠期望类型选择展开规则 | `sema` 只读、不改写 AST（§1.2） |
| 泛型别名式「同名不同类型」映射（MoonUI 教训 1） | 方法登记键是 `(所有者, 名)`，必撞 4056 |

## 10. 拍板结论（作者 2026-12-16 已定，P1–P14 全部结案）

| # | 问题 | 选项 | 决定 | 直接约束 |
| --- | --- | --- | --- | --- |
| P1 | 宿主形态 | A sigil / B `xml { }` 块 / C `<>` 字面量 | **A sigil** | 复用 `lexer.rs:404` 的前缀+反引号通道；B 留阶段 5，C 不做（`<` 与比较/泛型冲突） |
| P2 | `xml` 展开产物 | A `XmlNode` 纯数据树 / B 直接 builder / C 双模 | **A** | 双模要看期望类型，sema 只读（§1.2），物理上做不到 |
| P3 | `ui` 标签→目标映射 | A 小写=自由函数、大写=类型 / B 显式 schema / C 一律 `Tag::new` | **A 起步 + B 兜底** | `<menu-row>` 这类需要别名的走 schema；不走方法登记（MoonUI 教训 1） |
| P4 | 多根 / 片段 | A 单根 / B 片段 / C 自动包 `<fragment>` | **按前缀分开：`xml`=A、`ui`=B** | `ui` 产物本就是 `Vec<Widget>`；`xml` 多根/无根报 `LX0363` |
| P5 | 数字实体 `&#65;` | A 支持 / B 不支持 | **A** | 解析器加一个分支 |
| P6 | 属性表示 | A `Vec<(str,str)>` 保序 / B `Map` | **A** | 顺序有意义；要查找用户自建 Map |
| P7 | `d` 模板是否收编进前缀表 | A 收编 / B 保持单字节特例 | **B 保持特例**（推翻本稿初版推荐） | `d` 是字符串字面量规格的一部分，不是 DSL。收编只会让 `d` 变成保留前缀、与变量 `d` 抢名，换来的「统一」是审美收益 |
| P8 | 跨包前缀可见性 | ~~A 最近声明优先~~ / ~~B `import dsl`~~ | **前缀表全局唯一（原两选项作废）** | 所有包源码先合并成同一 token 流再 `parse_program`（`module.rs` 跨文件合并），「最近声明」无法定义。未注册前缀报 `LX0331` |
| P9 | 展开器能否产出 `Item` | A 只能 `Expr` / B `Expr` 或 `Item` | **A（v1 接口按 `Expr` 定形）** | 决定 `dsl::expand` 的返回类型；后期改 `Item` 要动整条流水线，所以现在定死 |
| P10 | `ui` 属性→参数映射 | A 按参数名匹配（命名参数+默认值）/ B 位置重排+表补默认 / C `#[ui_attr]` 标注 | **A（作者拍板，并决定先把命名参数与参数默认值做掉）** | **硬前置**：先落 `流星语言命名参数与默认值设计-v1.md`，再做本稿阶段 2。B/C 不再是备选 |
| P11 | DSL 内能否再嵌套 DSL | A 不允许 / B 允许 | **B** | `${...}` 是普通表达式，禁止反而要加额外检查 |
| **P13** | v1 用户扩展路线 | A 运行时展开器 / B 编译器内展开器 | **B 做内建 + A 作逃生舱** | `#[dsl] fn(...) -> Expr` 不成立（`Expr` 是 Rust 类型、无执行时机，§7.0）。用户新 DSL 先走运行时函数调用，高频再收编进编译器 |
| **P14** | `ui` 缺属性兜底 | A 形参默认值 / B 字段默认值 / C 展开器补常量 | **A（与 P10 同一决策）；B 已落地（12-20）** | 缺属性由形参默认值兜底；**C 只保留为 struct 目标的临时方案**（字段默认值另立前）→ **B 已落地**：`field~: T = default` 声明默认值，struct 字面量缺字段时注入（sema + DSL 展开器两侧） |
| **P15** | 错误码段归属（新增） | A 复用 `LX1002` / B 新开 parser 码 | **已由 `6d39481` 落地为 `LX0336`** | 实现早于本稿拍板：parser 语句分隔已占用 `LX0336` 并写进 `docs/tutorial/02.syntax.md`。DSL 不再占该码；顺带发现 `LX0330–0332` 也已被 FFI 占掉，本稿码段整体后移到 `LX0360` 起（§8.2） |

**P10/P14 的连带影响（必须一起理解）**：选了 A 就等于把「命名参数 + 参数默认值」排到 DSL 阶段 2 之前。原因不是偏好，而是 A 是唯一不欠账的选项：
- B（位置重排 + 表补默认）今天能写，但用户不能省略中间属性，且假设「属性顺序 = 形参顺序」这个脆弱约定；
- C（`#[ui_attr]` 标注）要多一套标注与校验机制，等于把 schema 表换个写法塞进语言；
- A 直接复用了 `流星语言命名参数与默认值设计-v1.md` 已拍板的成果（P1=B sema 归一、P6=A 声明顺序求值），DSL 侧只需发 `label = v` 形状。

因此本稿 §11 的阶段 2 有两条前置，见下。

## 11. 分期落地（成本从低到高）

| 阶段 | 内容 | 验证 |
| --- | --- | --- |
| **前置 A：parser 吞记号（已完成 `6d39481`）** | 语句后多余记号不再静默吞掉（见 §12.1） | 已满足：`let s = 1 2 3;`、`let q = 1 \`a\`;`（阶段 3 后标识符紧跟反引号归 DSL 前缀，回归改用数字/字符串后跟模板）都报 `LX0336`。顶层 item 分隔已于 12-17 补齐（`parse_program` 的 item 循环加同一口径检查，`fn f(): i64 { 1 } fn g(): i64 { 2 }` 报 `LX0336`；回归 `tests/core/item_sep.lx`）。空语句 `let a = 1;;` 同日按拍板改为报错（回归 `parser_statement_sep.rs::empty_statements_are_rejected`），前置 A 的全部残留缺口已关闭 |
| **前置 B：命名参数 + 参数默认值（已完成 `2d97cb6`）** | 整份 `流星语言命名参数与默认值设计-v1.md`（P10/P14=A 的直接后果） | 已满足：`column(gap = 8)` 可编译、缺属性走形参默认值、位置调用带标签函数报 `LX0344`；P2=B 强制全命名，展开器须按目标函数有无标签选形状（见该稿 §11.1、§12） |
| **0 通路** | lexer 前缀识别 + `DslTemplate` 分段（§4.5）+ `xml` 展开为 `str`（不解析 XML） | `xml\`x\`` 能展开成字符串常量；证明「前缀 → 分段 → 展开器 → AST」链路通 |
| **1 内置元素树** | XML 解析器 + `core/xml.lx` 加 `XmlNode`/`XmlItem` + `xml`...`` → 数据树 + `content_start` 错误映射 + tree-sitter 规则（3 份同步） | 解析含属性/嵌套/插值/实体的样本；负向：未闭合标签报 `LX0362`；多根报 `LX0363` |
| **2 UI 转换器（已完成）** | `ui`...`` + 标签映射规则（P3/P10/P14）+ 子节点作构造参数（MoonUI 教训 3） | 已满足：`<column gap="8"><text>a</text><text>b</text></column>` → `Vec::new()`+`push`+`column(gap = 8, children = kids)` 命名形状（外层再包 `Vec<T>` 片段块）；缺失符号报 `LX0365`，未知属性 `LX0346`、枚举值不匹配 `LX0347`、子节点类型不匹配 `LX0349`、属性值形态非法 `LX0351`；缺属性不报错（走形参默认值 / `T?` 的 `None`）。回归 `tests/core/ui_dsl.lx` + `crates/lx/tests/ui_dsl.rs`，示例 `examples/dsl/ui_dsl.lx`，教程 §5.11；落地差异见 §11.1 |
| **3 用户扩展（已完成）** | 运行时逃生舱（P13 路线 A）：文档化「新 DSL 直接调函数传字符串」；内建表按需扩 | 已满足：`sql_parse("…")` / `sql_parse(\`... ${min}\`)` 可跑通，语法错误由 `Result` 在运行期返回；`foo\`…\`` 未注册报 `LX0361`（提示改走运行时函数调用），定位映射回整段字面量；`xml`/`ui`/`d`/普通模板与 `xml`/`ui`/任意未注册前缀作普通标识符不回归。回归 `tests/core/runtime_dsl.lx` + `crates/lx/tests/runtime_dsl.rs`，示例 `examples/dsl/runtime_dsl.lx`，教程 §5.12；落地记录见 §11.2 |
| **4 配置驱动（已完成）** | `lx.dsl.toml` 定义前缀、`base = "str"`/`"xml"`、`render`/`text_render`、`[[dsl.node]]` 节点白名单（可选 `attrs` 逐标签属性白名单）；TOML 值子集（字符串/数字/布尔/数组/内联表）；子标签返回类型按父 `children: Vec<T>` 检查；依赖包/同包多模块各自携带 `lx.dsl.toml` 的多作用域；LSP 诊断与补全 | 已满足：`sql`...`` 拼字符串/交 `render`，`form`...`` 按 `[[dsl.node]]` 展开并校验未登记标签、`attrs` 白名单与子标签返回类型（不合格 `LX0365`）；配置错误 `LX0366`/前缀冲突 `LX0360`/未注册 `LX0361`；依赖包与子模块目录各自作用域不泄漏；回归 `crates/lx/tests/dsl_config.rs`（35）+ `dslcfg`/`lsp` 单测，示例 `examples/dsl/dsl_config/`、回归 `tests/core/dsl_config/`，教程 §5.13；落地记录见 §11.3 |
| **5 可选** | 块形态 `xml { }`（parser 支持原样捕获） | 仅在 sigil 有明显痛点时才做 |

### 11.1 阶段 2 落地记录与差异决策

按本稿 §5.4/§10 落地的阶段 2 实现在 `crates/lx/src/dsl.rs`（`expand_ui` 及符号解析/属性值映射部分），展开仍发生在 `parse_program` 内 `dsl::expand`、`derive::expand` 之前。与设计稿的差异和拍板点：

| 项 | 落地做法 | 理由 / 备注 |
| --- | --- | --- |
| 标签映射（P3=A） | 全小写/含 `-`/`_` → `snake_case` 自由函数；首字母大写 → 同名类型（有 `Type::new` 用 `Type::new(...)`，否则退化成 struct 字面量）；找不到报 `LX0365`；标签可写模块路径 `mod::fn`、`@` 包根前缀（`@row` / `@kit::row`，按 sema 同口径 `pkg_prefixes` 包边界截断，依赖包内 `@` 指自己的包根），路径段按末段映射大小写 | 单个冒号仍按命名空间报 `LX0364`；`::` 路径段非法报 `LX0362`；`parse_program_with_scopes_and_prefixes` 在 DSL 展开前把 `man.prefixes` 放入 `Program.pkg_prefixes` |
| 属性映射（P10/P14=A） | 属性名精确匹配形参/字段，`-` 归一成 `_`；值形式：引号文本（按声明类型映射：整数/浮点/`bool`/`str`/`&str`+`&mut str` 补引用/枚举，大小写与 `-`/`_` 不敏感仅单元变体，文本内支持 `${expr}` 与 `{expr}` 插值）、无引号 `name={expr}`/`name=${expr}` 原样传表达式、无值布尔属性 `name`（仅 `bool` 绑 `true`、`Option<bool>` 绑 `Some(true)`，否则 `LX0351`）；`Option<T>` 包 `Some`、回调 `${expr}` 或函数名（回调属性值不是合法函数名报 `LX0351`）；未知属性报 `LX0346`（`on_*` 报 `LX0348`）、重复属性报 `LX0365` | 缺失属性：命名形状不写实参、走形参默认值或 `T?` 的 `None`（按附录 B 第 2 条）；`&mut str` 属性源须是变量绑定（`label={s}`） |
| 形状（P2=B） | 目标任一形参带 `~` → 全命名，按声明顺序只写有值属性；无 `~` → 位置实参，缺属性且非 `Option<T>` 报 `LX0365` | 与命名参数稿 §11.1/§12 一致 |
| 子节点（MoonUI 教训 3） | 元素子节点 → `children~: Vec<T>`，块表达式 `{ let mut __dsl_N_c: Vec<T> = Vec::new(); ...push(...) ; tmp }`；spread 子节点 `...${expr}`/`...{expr}` 生成 `for v in expr { push(v) }`（消耗 expr），可与元素子节点混排；纯文本子节点 → 有 `content` 形参则合并成 `content = ...`（支持 `${expr}`/`{expr}` 插值），没有则生成 `text(content = ...)` 子元素 | `content` 同时来自属性与文本子节点报 `LX0365`；目标无 `children` 形参却收到元素子节点报 `LX0365`；目标 `children` 形参不是 `Vec<T>`、缺类型标注或子标签返回类型不是 `T` 报 `LX0349`；spread 语法非法报 `LX0362` |
| 属性 spread | `<Tag ...${base}/>`/`<Tag ...{base}/>` 展开为 struct 字面量 rest `Tag { 显式字段..., ..base }`，显式属性覆盖 spread 字段、缺字段不再补常量；最多一次，且仅 struct 字面量目标支持，函数/`Type::new` 目标报 `LX0365` | 语言层无 Fn/Ctor 目标的字段反射，`Fn`/`Ctor` 目标属性 spread 暂不支持并入已知未做 |
| struct 字面量目标 | 缺字段优先走字段默认值（`field~: T = default`，P14=B 已落地）；无默认值的字段按声明顺序用常量兜底（整型 0、浮点 0.0、`bool` false、`str` ""、`char` '\0'、`Option` `None`、`Vec<T>` 空块、`&str` `&""`）；用户类型字段等无默认值且无法补常量报 `LX0365`；有属性 spread 时缺字段由 `..base` 提供；struct 字面量目标不接受子节点 | P14=B 字段默认值已落地（12-20）；P14=C 常量兜底为无默认值字段的回退 |
| 多根/片段（P4=B） | `ui` 允许任意根元素与根级文本，产物恒为 `Vec<T>` 块（元素类型取第一个根的目标返回类型）；根级 spread `...${expr}` 可与标签/文本混排，恰好单个 spread 根时直接透传该表达式；多个纯 spread 根且无标签/文本锚（或混合多根）时无类型锚报 `LX0365`；空片段展开为无类型标注的 `Vec::new()`，元素类型由 sema 从上下文推断（无上下文报 `LX0252`）；混合不同根返回类型由 sema 报 `LX0211` | `parse_doc` 维持 `xml` 单根 `LX0363`；`xml` 保持严格 XML 子集，不接受无值属性/`{expr}`/spread |
| 错误码 | 2026-12-19 起拆分：`LX0346`（未知属性）、`LX0347`（枚举值不匹配）、`LX0348`（未知 `on_*`）、`LX0349`（子节点/`children` 类型不匹配）、`LX0351`（属性值形态不匹配）、`LX0352`（`&mut str` 绑定目标不是位置），见 §8.2.1；其余展开失败仍是 `LX0365`（+ 复用 `LX0362/0363/0364` 解析错误与 sema 的 `LX0340/0341/0344/0211` 等）；`LX0350`/`LX0353` 留给 lxui 运行时，`LX0354` 不占用（沿用 `LX0364`） | 编号与 lxui 稿 §5.10 对齐，不新开码段 |
| `LX0361` | 阶段 2 时未注册前缀仍是普通标识符（`foo`...`` 走 `LX0336`/普通模板语义） | **阶段 3 已更新**：标识符紧跟反引号一律按 DSL 前缀识别，未注册前缀统一报 `LX0361`，见 §11.2 |
| 轻量存在性检查 | 展开期自建声明符号表（按模块路径 + `use` 解析函数/类型/关联函数/字段/枚举变体），错误映射回宿主源码行列，一处 `ui` 片段内尽量收集多处诊断（`LX0346`–`LX0352` 与 `LX0365`） | 不依赖 sema；只读 `lx check` 与 build 同一口径 |
| 名称冲突/归一 | 合成调用（`to_string` / `Option::Some` / `Vec::new`+`push` 块）的 `span` 不与外层调用共用起点；`lower.rs` 修正嵌套命名调用在块实参内重复遍历导致漏归一的问题 | 回归 `crates/lx/tests/named_args.rs::nested_named_calls_in_block_args_are_lowered` |

已知未做（回写看板待认领）：

- lxui 稿 `LX0346`–`LX0352` 已拆分（2026-12-19，见 §8.2.1）；`LX0350`（列表插值缺 key、W 级）与 `LX0353`（`class` 在 `Theme` 里查不到）仍留待 lxui 运行时，`LX0354` 不占用（DOCTYPE/命名空间沿用 `LX0364`）；
- 函数 / `Type::new` 目标的属性 spread（`<FnTarget ...${base}/>` 无字段反射，报 `LX0365`；只有 struct 字面量目标支持）——12-24 拍板不做：形参不是结构体类型，展开期无类型信息无法校验 `base` 字段，且 `children`/`content`/`Option`/`&mut str` 等特殊形参需另立规则，收益低于复杂度，保留为设计边界；
- 依赖包 / `@` 标签路径已落地（见 §11.4）；空 `ui` / 配置 xml 片段已支持上下文推断 `Vec<T>`（展开为无标注 `Vec::new()`，无上下文由 sema 报 `LX0252`）。

### 11.2 阶段 3 落地记录

阶段 3 按 §7.0（P13=B 内建 + A 逃生舱）与 §11 落地，没有改 `sema.rs`/`codegen.rs`/`core/*.lx`：

| 项 | 落地做法 | 理由 / 备注 |
| --- | --- | --- |
| 未注册前缀识别（`lexer.rs`） | `ident()` 扫完标识符后，若 `text != "_"`、不是关键字且紧跟 `` ` ``，就把整个 `foo\`...\`` 收成带前缀的 `Tok::Template`（内建 `xml`/`ui` 与未注册前缀同一路径）；删除原来的 `is_dsl_prefix` 白名单 | 关键字（`if\`...\``）、`_`、空格隔开的 `foo \`...\`` 仍走普通标识符 + 普通模板；`d\`` 仍由 `run()` 的单字节特例处理（P7=B 不收编） |
| 诊断（`parser.rs` + `dsl.rs`） | parser 产出 `ExprKind::Dsl`，`dsl::expand` 的 `expand_one` 对 `xml`/`ui` 之外的前缀报 `LX0361`，文案「未注册的 DSL 前缀 \`foo\`；内置前缀目前只有 \`xml\` 与 \`ui\`（若想要运行时 DSL，请直接调用函数并传字符串）」，span 为整段字面量在宿主源码的定位 | 嵌在 `${...}` 插值里的未注册前缀同样被递归展开并报 `LX0361`；`LX0360`（重复注册）在单一 match 分支的内建表下不可能命中，仅保留为设计不变量 |
| 运行时逃生舱 | 不改编译器：新 DSL 写成普通函数收 `str` 原文在运行期解析；示例 `sql_parse` 支持 `Result<Query, str>` 成功/错误路径，调用侧用普通字符串/模板字符串/`d` 模板传原文 | 语法错误在运行期暴露（路线 A 的固有代价），由调用方按 `Result` 处理 |
| 工具链 | LSP `template_inner_token_groups` 已按 `prefix.is_some()` 判反斜杠规则，fmt 把 `Tok::Template` 整段当 opaque 区间；tree-sitter `prefixed_template_string` 已是通用标识符+反引号，均无需改 | 未注册前缀的 LSP/fmt 行为与内建前缀一致 |
| 测试与文档 | `tests/core/runtime_dsl.lx` + `crates/lx/tests/runtime_dsl.rs`（6 个）、`examples/dsl/runtime_dsl.lx`、教程 §5.12、附录 `LX0361`、`22.reference.md` 重生成；`parser.rs`/`parser_statement_sep.rs` 中依赖「未注册前缀是普通标识符」的旧用例改为数字/字符串后跟模板，`xml_dsl.lx` 注释同步 | 旧口径（见 §11.1 `LX0361` 行）已被替换 |

### 11.3 阶段 4 落地记录：`lx.dsl.toml` 配置驱动 DSL

按作者 2026-12-18 拍板落地（需求 6 条：专用配置文件 `lx.dsl.toml`、定义前缀、继承 `str`/`xml`、`str` 不校验、`xml` 内建语法校验、登记节点名与渲染函数），改动集中在 `crates/lx/src/dslcfg.rs`（新增）、`dsl.rs`、`parser.rs`、`main.rs`、`lsp.rs`：

| 项 | 落地做法 | 理由 / 备注 |
| --- | --- | --- |
| 配置文件与作用域 | `lx.dsl.toml` 用 `[[dsl]]` + `[[dsl.node]]` 声明；TOML 子集解析（`#` 注释、双引号转义/单引号字面量、整数/浮点/布尔、可跨行且允许尾逗号的数组、无尾逗号的内联表），不引第三方依赖；`find_config` 从源文件目录向上找，遇 `lx.toml` 停并只看包根同目录；`DslScopes` 对一次展开涉及的每个源文件（`SourceMap::file_paths`）各自按目录解析配置、按配置路径去重，`dsl.rs` 按 `SourceMap::origin(span.start)` 选作用域配置（入口包、同包子模块、依赖包互不泄漏） | 单文件与包模式作用域一致；`CheckCache` 键纳入所有作用域配置内容（`lx-check-cache-v2`，配置读取经 `RecordingResolver` 进 `deps`） |
| `base = "str"` | 复用 `parser::template_parts`：按普通模板语义拼字符串（`${}` 插值、`` \` ``/`\$`/`\\` 转义），不校验内容；可选 `render` 作为唯一实参包一层调用（`fn`/`mod::fn`/`Type::new`）；`roots = "fragment"` + `sep` 见下一行 | 与普通模板共用同一套插值与转义，`LX1009` 一致；`str` 基座写 `text_render`/`[[dsl.node]]` 报 `LX0366` |
| `base = "xml"` | 复用内建 XML 子集解析器（`LX0362/0363/0364` 口径不变），标签必须在 `[[dsl.node]]` 里登记，未登记报 `LX0365`；`roots = "single"` 单根产物 `T`，`roots = "fragment"` 多根/根级文本产物 `Vec<T>`（空片段展开为无标注 `Vec::new()`，上下文推断，无上下文报 `LX0252`）；`text_render` 默认 `text` | 展开引擎复用 `ui` 的 `expand_ui_element_full`/`expand_ui_text`；`cfg_nodes` 模式按 tag 精确匹配渲染函数 |
| 子标签类型检查 | 父 `render` 最后一个形参若是 `children~: Vec<T>`，子元素渲染函数（或 `text_render`）的返回类型必须等于 `T`，否则在子标签位置报 `LX0349`；别名/泛型/不可解析类型跳过交 sema `LX0211` 兜底 | 作者要求不加 `parent` 配置、由 `children: Vec<T>` 推出允许的子标签；文本子节点同口径（父无 `content` 形参时） |
| `ui` 同步启用 | `ui` 转换器也做子标签返回类型检查（复用同一套 `check_child_ret`），既有 `ui_dsl` 回归不破 | 口径统一 |
| 合成调用 span | `UiCtx::synth_span()` 给展开器合成的每次调用（`text(...)`、`Vec::new()`、`children` 调用等）分配彼此不同、也不与源码 span 相撞的 span | sema 命名实参归一表按调用点 `span.start` 索引，共用起点会让 lower 把外层实参错套到嵌套调用（表现为 `LX0251` 或 C 编译失败） |
| 诊断与配置错误 | 配置解析/字段错误 `LX0366`，前缀重复/覆盖内置 `LX0360`，未注册前缀 `LX0361`（文案提示内置前缀与 `lx.dsl.toml`）；`lx check` 输出配置诊断块并计入错误数，`lx build`/`lx run` 有配置错时中止；单测覆盖 `DslConfig::parse` 的畸形 TOML 不 panic | `dslcfg::tests` 10 个；`crates/lx/tests/dsl_config.rs` 21 个（含大量反面用例） |
| LSP | 配置文档诊断、补全（节头 `[[`、键名、`base`/`roots` 取值、`prefix` 内置+已占用、`render`/`text_render` 候选合并已打开 `.lx` 文档与配置目录/工作区根下磁盘 `.lx` 文件符号、`tag` 已登记值）；改配置联动重算同目录已打开 `.lx` 文档的诊断；`expanded_analysis` 加载配置；`completionProvider.triggerCharacters=[":", "\"", "'", "=", "["]`，`CompletionItemKind` 按 LSP 标准值输出 | `lsp::tests::config*` 8 个；扩展接入见下 |
| 编辑器扩展 | VSCode：`lx-dsl` 语言（按文件名 `lx.dsl.toml` 关联、`dsl-configuration.json`、专用 TextMate 语法）、同步两种语言、注册 `registerCompletionItemProvider`（triggerCharacters 同 LSP）；Zed：`languages/lx-dsl`（语言名 `lx DSL Config`、`path_suffixes=["lx.dsl.toml"]`、复用 `[grammars.toml]` tree-sitter-toml）、`lx-lsp` 增加该语言及 `language_ids`、图标 stem；两端 README/教程 §20.3/PROGRESS 同步；`node extensions/vscode-lx/test/smoke.js` 覆盖配置诊断/补全与入口胶水 | 扩展侧无法自动化启动编辑器 GUI；`lsp::tests` 40 个、smoke 全绿 |
| 测试与文档 | `crates/lx/tests/dsl_config.rs`（21）、`dslcfg.rs` 单测（10）、LSP 单测（3）；示例 `examples/dsl/dsl_config/`，回归 `tests/core/dsl_config/`；教程 §5.13、附录 `LX0366`/更新 `LX0360–LX0365` 描述、`22.reference.md` 重生成 | 依赖配置的教程示例用 `no-run` 或 `toml` 围栏（文档目录本身无 `lx.dsl.toml`） |
| `lx check` 文档模式配置 | `.md` 的块检查/输出校验与 `lx run <md>` 按 `.md` 所在目录加载 `lx.dsl.toml`（与 `.lx` 同一 `load_dsl_config`/向上查找规则）；配置诊断随检查输出并计入错误数、`rc=1`；`lx run <md>` 配置错直接中止；`lx test` 的 `///` 文档示例沿用 `.lx` 文件的配置 | `docmd` 的 `check_md`/`check_md_jobs`/`check_block`/`verify_block`/`exec_block`/`run_md` 均接收配置并走 `parse_program_with_dsl`；`crates/lx/tests/dsl_config.rs` 新增 6 例（md 正例/无配置 LX0361/配置错 LX0366/`run <md>`/`test` 文档示例） |
| `base = "str"` 多根（`roots = "fragment"` + `sep`） | `str` 基座允许 `roots = "single"`（默认）与 `roots = "fragment"`：fragment 必须配非空字符串键 `sep`（顶层根分隔符），按顶层 `sep` 切分原文——跳过 `${...}` 插值内部与反斜杠转义（`\` + `sep` 当作字面量 `sep`，`template_parts` 增加 `extra_escape` 参数只在 str fragment 传入），每段去掉首尾空白并丢弃空段；每段按模板拼字符串，若有 `render` 逐段包 `render(...)` 调用，切分后无非空段报 `LX0365`，元素类型 `T` 取 `render` 返回类型（不写 `render` 为 `str`），经 `vec_block_items` 生成 `Vec<T>`；`sep` 校验（缺 `sep`、`sep` 为空、非 str fragment 写 `sep`、xml 写 `sep`）报 `LX0366`；`render` 找不到/无返回类型报 `LX0365`；LSP `KEY_DSL`/键说明与 `roots` 文案同步 | 回归：`crates/lx/tests/dsl_config.rs` 新增 2 例并把旧 str-root 反面用例改为正面（正例切分/转义/插值内分隔符、逐段 render；空片段/render 缺失/插值错误并入 `str_base_negative_cases`），`dslcfg` 单测新增 1 例并调整旧断言；示例/回归夹具加 `stmts`/`tags` 前缀；教程 §5.13、附录、PROGRESS 同步 |
| 属性白名单与 TOML 值子集 | `[[dsl.node]]` 新增可选 `attrs = ["kind", "data-id"]`（字符串数组）：`Some` 时该标签只允许列出的属性名（`-`/`_` 归一比较），白名单外即使渲染函数有形参也报 `LX0365`，`attrs = []` 不允许任何属性；`None` 时仍按渲染函数形参校验；非法属性名（空/首字符/字符集/`__`）与归一后重复登记报 `LX0366`。解析器改为通用 `TomlVal`（Str/Int/Float/Bool/Array/Inline 表），字段值做类型校验（如 `必须是字符串（实际是整数/内联表）`），数组支持跨行/注释/尾逗号，内联表不允许尾逗号；LSP 键名补全 `attrs` 说明同步 | 回归：`crates/lx/tests/dsl_config.rs` 新增 3 例（白名单正例/白名单外拒绝/空白名单与缺省口径、配置非法值类型与内联表语法），`dslcfg` 单测新增 2 例（`attrs` 校验、值子集各形态与语法错误）；教程 §5.13、附录 `LX0366`/`22.reference.md`、PROGRESS 同步 |
| 多作用域（依赖包 / 多模块） | `DslScopes::load(resolver, files)` 为展开涉及的每个源文件按目录解析 `lx.dsl.toml`：依赖包文件从自己目录向上找到依赖包自己的配置（入口配置不越过包根），同包子目录配置优先于包根且不向兄弟目录继承；`lx check` 经 `RecordingResolver` 加载所有作用域配置、`render_scopes_diags` 输出并计入错误数、缓存键含全部配置；`lx build`/`lx run`/`lx test` 用多作用域展开（`lx test` 的 `///` 文档示例块用宿主 `.lx` 自己作用域的配置）；LSP `expanded_analysis` 经 `Overlay` 加载多作用域，配置变更时 `doc_uses_config` 联动用到该配置的已打开 `.lx` 文档（含子模块/依赖作用域） | 回归：`crates/lx/tests/dsl_config.rs` 新增 5 例（依赖包配置不泄漏、嵌套依赖包不继承入口作用域、依赖配置错误与缓存失效、同包子目录覆盖包根、`lx test` 依赖配置），`dslcfg` 单测 3 例，LSP 单测 2 例（子模块/依赖包配置联动）；教程 §5.13/§20.3 同步 |

### 11.4 阶段 2 补全落地记录：`ui` 属性形态 / spread / 标签路径

在 §11.1 基础上补齐通用 `ui` 转换器的扩展形态（2026-12-18；未改 `sema.rs`/`codegen.rs`/`core/*.lx`）：

| 项 | 落地做法 | 理由 / 备注 |
| --- | --- | --- |
| 解析层扩展（`dsl.rs` `XmlParser`） | 新增 `typed` 标志：`ui` 为 true，内建 `xml` 与配置 `base = "xml"` 保持 false（严格 XML 子集，`LX0362/0363/0364` 口径不变）。typed 下支持：无值属性（`bare`，缺 `=` 视为 `true`）、引号内 `{expr}` 插值（与 `${expr}` 并存，`parse_interp_at` 统一报空插值/未闭合）、无引号属性值 `{expr}`/`${expr}`、属性 spread `...${expr}`/`...{expr}`（非此形态报 `LX0362`）、子节点与根级 spread（`Child::Spread`）、`@` 前缀与 `::` 分段的标签名校验（单冒号仍 `LX0364`，非法路径 `LX0362`）；属性名 `@` 开头报 `LX0362` | 配置 `base = "xml"` 的设计稿口径是「复用内建 XML 子集解析器」，不继承 `ui` 扩展形态 |
| 展开层属性 | `convert_bare_bool`：无值属性只接 `bool`/`Option<bool>`（绑 `true`/`Some(true)`），否则 `LX0351`；`&mut str` 绑定生成 `&mut expr`，`binding_place_expr` 只接受变量/字段路径、`${expr}` 直接透传，字面量文本报 `LX0352`（不再落到 sema 的借用错）；StructLit 支持 rest spread（显式属性优先、缺字段跳过补常量）且 spread 至多一次；Fn/Ctor 目标属性 spread 报 `LX0365` | `StructLit.rest` 复用 sema/命名参数已支持的 `..base` 函数式更新 |
| 展开层子节点/根级 spread | `VecItem::{Value,Spread}` + `vec_block_items`：Spread 生成 `for v in expr { tmp.push(v) }`（消耗 expr）；子节点 spread 并入 `children` 块；根级恰一个 spread 直接透传表达式，与标签/文本混排时参与 `Vec<T>` 块，多个纯 spread 根且无锚报 `LX0365` | `for` 迭代会移动表达式（与 lx 所有权语义一致），需复用请先构造多份或绑定到局部后使用 |
| 标签路径与 `pkg_prefixes` | `Symbols.pkg_prefixes` 从 `Program.pkg_prefixes` 克隆，`pkg_root_len`/`path_candidates`/`use_candidates` 与 sema `path_keys` 同口径（`@` 指包根、`super` 不低于包边界、`core`/`Result`/`Option` 在依赖包内回落全局根）；`tag_segments`/`resolve_tag` 按路径段解析（末段大写→类型，小写→snake 函数，支持 `use` 别名）；`parser::parse_program_with_scopes_and_prefixes` 在 `dsl::expand_with_scopes` 前设置 `pkg_prefixes`，`main.rs`（check/build/run/test）与 `lsp.rs` 改传 `man.prefixes` | 解析发生在 parse 内（derive 之前），必须把 manifest 前缀提前送进 `Program`；`docmd` 无 manifest 保持 `parse_program_with_dsl` 旧入口（空前缀） |
| 测试与文档 | `crates/lx/tests/ui_dsl.rs` 新增 typed forms/spread、`&mut str`、错误码（`LX0362/0364/0365`）、模块路径与依赖包 `@`、xml 严格性 5 个用例；`tests/core/ui_dsl.lx` 续写 §9–§12；`examples/dsl/ui_dsl.lx` 同步；教程 §5.11/附录 `LX0362/0364/0365`、设计稿 §11.1/§11.4、`22.reference.md` 重生成、PROGRESS 第 42 条 | `dsl_config.rs` 35 例与 `xml_dsl` 4 例不回归 |

## 12. 风险

## 12. 风险

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| **前置缺陷：parser 静默吞掉多余记号**（实测，优先级最高） | 见下方专段 | 必须先修，否则 DSL 的回归测试全部失去意义 |
| `ui` 转换器依赖用户 API 约定 | 换了 UI 框架就得换约定 | 映射规则可配置（P3/P10）；先支持一个框架 |
| 展开期无类型信息导致「错误延后」 | 标签写错要到 sema/codegen 才报 | 阶段 2 引入「展开后立即做一次轻量名字存在性检查」 |
| XML 解析器成为攻击面（畸形输入） | panic | 解析器要求纯函数 + 错误恢复；用 fuzz 或至少一组畸形样本 |
| 老师/用户期待「类型驱动」 | 与 React 直觉不符 | 文档明确写「语义由前缀决定」，见 §6 |

### 12.1 前置缺陷：parser 静默吞掉多余记号（**已修复**，`6d39481`）

初稿时本机实测（`main` `61f973e`）：

```text
let s = 1 2 3;           → 编译通过，s = 1，2 与 3 被静默丢弃
let q = xml`<a/>`;       → xml 是变量时编译通过，q = xml 的值，模板被静默丢弃
```

根因在 `let_stmt` 的 `self.eat(&Tok::Semi)`：返回值被丢弃，表达式后跟什么都不报错。

**现状（2026-12-16 复核 `f6b3edd`）**：已由 `6d39481`「语句缺少分隔符时报 `LX0336`」修掉。修法不是在 `let_stmt` 里补检查，而是在 `block()` 的语句循环上加**语句分隔校验**：语句解析完若既不在换行/分号/`}`/EOF 上，且前一个记号也不是分隔符，就报 `LX0336` 并 `recover_stmt()`。同批还把 lexer 的新行抑制从「总括号深度」改成「分隔符栈」，减少了跨括号的假抑制。

本机复核（`f6b3edd`）：`let s = 1 2 3;`、`let q = xml`<a/>`;`（`xml` 是变量）、``x`a``b`;``、`println(1) 2`、`a = 2 3`、`defer println(1) 2`、`if true {…} 2`、`loop { break } 2`、`match 1 {…} 2`、`while`/`for` 块后跟记号、`{ 1 } 2`、嵌套块 —— 全部报 `LX0336`。`return 1 2` 报 `LX1002`（口径不同，但同样会报）。合法形态（换行分隔、同行 `;` 分隔、`if/else`、多臂 `match`、闭包块）无一误报。

**残留缺口**（不阻塞 DSL）：

| 缺口 | 现象 | 影响 |
| --- | --- | --- |
| 顶层 item 之间无分隔校验 | **12-17 已修**：`parse_program` 的 item 循环复用 `block()` 的同一判据（看当前/上一个记号），`fn f(): i64 { 1 } fn g(): i64 { 2 }` 报 `LX0336`；`;` 分隔合法。回归 `tests/core/item_sep.lx` + `parser_statement_sep.rs::top_level_items_need_separators_too` | item 级的静默吞记号不再可能让 DSL 验证假绿 |
| `let a = 1;;` 静默通过 | **12-17 已修**：空语句一律报 `LX0336`。`block()` 与 `program()` 在语句/项位置数跳过几个 `;`，超出「上一条语句没自己吃掉结尾分号时的 1 个」就是空语句；块/程序开头直接写 `;` 也算。单个 `;` 仍合法（含 `if`/`while`/`match` 之后）。回归 `parser_statement_sep.rs::empty_statements_are_rejected` / `single_semicolons_stay_legal`，教程 §2.4 第 6 条 | 与 `let a = 1; 2` 的口径统一：多余记号与多余分号都不静默 |

**残留缺口**：无。parser 侧「静默吞记号」在语句、顶层项、空语句三个位置都已闭环。

**对 DSL 的意义**：原判断「前缀词法一上线，前缀没生效时多余模板被吞掉，回归测试可以假绿」已解除——`xml`<a/>` 作为变量后跟记号会报 `LX0336`，顶层 item 分隔校验与空语句校验 12-17 也已补齐，DSL 展开产物无论以语句还是 item 形式落盘都会被拦。

## 13. 与 TASKS.md 的关系

- TASKS.md **当前没有** DSL/宏/元编程条目（本轮 grep 确认）。
- 本稿是该特性的「设计先行」产出，**不另立看板条目、不改动看板**——是否登记由作者决定。
- 若登记，建议作为 P2 级（比 FFI 轻：不改 ABI、不动所有权、不动构建链），并把 §9「明确不借鉴」写进表下注记。
- **§12.1 的 parser 静默吞记号缺陷已由 `6d39481` 修掉**（看板 P0 已归档）：前置 A 解除，DSL 可以直接从前置 B 开始。
- **§10 的 P1–P15 已全部拍板（2026-12-16）**。前置 A（`6d39481`）、前置 B（`2d97cb6`）与阶段 0–4 均已完成：阶段 1（`xml` 元素树）、阶段 2（`ui` 转换器，`51b4c43`）、阶段 3（运行时逃生舱 + `LX0361`，见 §11.2）、阶段 4（`lx.dsl.toml` 配置驱动，见 §11.3，含 `base = "str"` 的 `fragment` + `sep` 多根）；阶段 2 的 `ui` 扩展形态（`{expr}`/无值布尔/spread/标签路径）补全见 §11.4。仅剩阶段 5（可选块形态 `xml { }`）未排期，等 sigil 有明显痛点再做。

## 附录 A：本轮取证来源

- **lx 现状**（基线 `4a6e72d`；本轮 2026-12-16 在 `61f973e` 上逐条复核过）：
  - lexer：`lexer.rs:21-23`（Template token）、`:404-405`（d 前缀）、`:440-452`（ident，含 `__` 禁用）、`:6`（`<<` 不合并）
  - parser：`:12-20`（parse_program 流水线）、`:418`（attrs 唯一调用点，`attrs()` 本体在 `:643`）、`:1472-1490`（`let_stmt`，**吞记号缺陷在 `:1483`**）、`:1656`（`BinOp::Lt`）、`:1997`（content_start 偏移）、`:2349`（`Tok::Template` 无条件走 `template_expr`）、**泛型起始改引 `:1354 ty` / `:1371 ty_core`**（原稿的 `:586/:1472` 有误：`:584` 是 `generics()`，`:1472` 是 `let_stmt`）
  - sema：`:582`（check 只读）、`:729`（`install_builtin_types`，原稿写 `:715`）、`:777-820`（只注入 enum，无 struct 通道）、`:926-940`（`struct_key_of` 短名兜底）、`:8656`（`struct_lit`；原稿的 `:7663` 在基线已偏移）
  - codegen：`:1879-1910`（struct 字段收集与 typedef）、`:8597`（`instantiate_struct`）、`:11641/:14891`（临时名）。**原稿的 `:5031-5033` 是运行时函数 `lx_str_replace` 的函数体，不是 struct 发射**
  - 其它：`fmt.rs:126-133`（opaque ranges）、`derive.rs:20`（`expand`）、`module.rs:195`（`CORE_FILES`）、`module.rs:360-366`（跨文件模块合并模型）
  - tree-sitter：`extensions/tree-sitter-lx/grammar.js:398-399`、`:670-681`（`template_string`/`dedent_string` 两个 token 规则）；**grammar 有 3 份副本**（`extensions/.grammar-repo/`、`extensions/zed-lx/grammars/lx/` 与前者一致，`extensions/tree-sitter-lx/` 不同）
  - **实机验证**（`target/debug/lx`）：递归 enum + `Vec<(str,str)>` 字段 ✓；`Vec::new()`+`push`+块表达式作 struct 字段 ✓；`f(a = 3)` → `LX1002`（命名参数未落地）；`[("k","v")]` 赋 `Vec<(str,str)>` → `LX0211`（数组≠Vec）；`let s = 1 2 3;` ✓ 静默通过（缺陷）
- **外部证据**：Scala 3 文档 `docs.scala-lang.org/scala3/reference/dropped-features/xml.html`（XML literals dropped，替换为 `xml"""..."""`）。
- **MoonUI 实测**：`shared/MoonUI/packages/moonui/declarative.mbt`（509 行）头注三条偏差；`shared/MoonUI` 全库 1173 个 `.mbt`、`extern "c"` 926 处、`#borrow` 452 处。
- **取值声明**：上述行号、条数都是 2026-12-15 的实测值，2026-12-16 在 `61f973e` 复核过一遍；实现前请重新核，不要把本稿取值当永久定案。

## 附录 B：与《命名参数与默认值设计 v1》的接口约定（P10/P14=A 的产物）

本稿阶段 2 直接消费那份设计，两边必须对得上，否则展开产物在 sema 会被打回。已核对一致的部分：

| 本稿需要 | 命名参数稿提供 | 状态 |
| --- | --- | --- |
| 按名绑定属性 → 形参 | 声明 `label~: T`、调用 `label = expr`（§3.1/§3.2） | ✅ 已定 |
| 缺属性不报错 | 形参默认值 `label~: T = expr`（§3.1） | ✅ 已定 |
| 展开器知道该发命名形状还是位置形状 | P2=B：形参带 `~` 则实参必全命名，混排/位置报 `LX0344`（§3.3） | ✅ 已定；**展开器须读 `Param` 上的标签位** |
| 属性顺序无关 | P6=A：任意顺序书写、按声明顺序求值（§3.6） | ✅ 已定 |
| 展开产物里的 `__kids` 临时量 | 无冲突（临时量只出现在块表达式内部） | ✅ 无交集 |
| 归一落在哪 | P1=B：`sema` 新增 `check_and_lower`，产出归一后的 `Program` | ✅ 已定；本稿展开器只产 AST，归一交给 sema |

**仍未接上的两点**（需要命名参数稿落地时一并确认）：

1. `check_and_lower` 只在 build 路径启用（`main.rs`），`lsp`/`docgen`/`lint` 继续用只读 `check`。DSL 展开发生在 `parse_program` 之后、sema 之前（§5.1），所以**展开产物必须能被只读 `check` 接受**（命名形状的 AST 在 sema 里能被识别并归一，而不是依赖 `check_and_lower` 才通过）。这条要在命名参数稿阶段 1 验证：`lx check`（只读路径）对命名调用的行为必须与 build 一致。
2. `T?` 形参（`label~: T?`）缺省 `None`，与「缺属性」是两件事：`ui` 展开器遇到 `T?` 形参且属性缺失时，应**不写该实参**让默认值 `None` 生效，而不是显式拼 `None`——这样将来默认值表达式变化时不用改展开器。