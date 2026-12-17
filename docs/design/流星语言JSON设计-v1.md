# 流星语言 JSON 库设计 v1

> 对应看板 P3「序列化（JSON）：无 `parse`/`stringify`」。
> 实现位置：`core/json.lx`（预置 `core` 模块下的 `json` 子模块，纯 lx 影子实现，不动编译器内建）。
> 测试：`tests/core/json.lx`、`tests/core/json_literal.lx`、`tests/core/json_pattern.lx` + `crates/lx/tests/core_std.rs::core_json_parse_stringify_match_expectation` / `core_json_literal_match_expectation` / `core_json_pattern_match_expectation`。

## 1. 目标与非目标

**目标（v1）**

- 提供 `parse(src: str) -> Result<Json, JsonError>`、`stringify(&Json) -> str` 与 `stringify_pretty(&Json) -> str`。
- 按 RFC 8259 校验 JSON 文本：对象/数组/字符串/数字/`true`/`false`/`null`、四种空白、完整字符串转义（含 `\uXXXX` 与 UTF-8 代理对）。
- 解析失败返回**带字节偏移的中文错误**，不 panic；嵌套深度上限 128 防恶意输入打爆调用栈。
- 大整数、高精度小数**不丢精度**；对象保留源文本/构造时的键顺序。
- 公开构造/读取辅助：`number_i64` / `number_f64`、`Json::get` / `at` / `len` / `eq` / `is_null` / `as_bool` / `as_str` / `as_i64` / `as_f64`、`JsonError::describe`。
- 语言层提供 **JSON 构造字面量**（v1.1）：当期望类型是 `core::json::Json` 时，`{ "k": v, ... }`、`[...]`、数字/字符串/布尔/`null` 直接构造 `Json`。
- 语言层提供 **JSON 模式匹配**（v1.2）：`match Json` / `match &Json` 支持对象模式 `{ "k": pat, .. }`、数组模式、JSON 字面量模式与 `as name` 绑定；原有 `Json::Array(items)` 等枚举变体模式继续可用。

**非目标（v1，留待后续）**

- 不做流式解析/大文件增量解析。
- 不做编译器内建或 `#[derive(Json)]`；先以纯 lx 标准库模块落地，验证 API 与边界。
- 不支持 JSON 注释、尾随逗号、NaN/Infinity 字面量（`JSON.parse` 也拒绝）。
- `number_f64` 的小数格式沿用 lx 的 `to_string`（默认 6 位有效数字）；需要保留完整十进制文本时直接写 `Json::Number(值, "...")`（第二字段为原文；或经由 `parse` 得到）。

## 2. 动态值表示

```lx
pub enum Json {
    Null,
    Bool(bool),
    Number(f64, str),     // 数值（匹配/比较用） + 原始 JSON 数字文本（stringify 保真）
    Str(str),
    Array(Vec<Json>),
    Object(Vec<(str, Json)>)
}
```

### 2.1 为什么数字存字符串而不是 i64/f64

JSON 本身没有整数精度上限，也没有规定小数必须是 IEEE-754 double。若把 `1.234567890123456789` 解析成 `f64`，再 `stringify` 会变成另一个数；超过 `i64` 的整数同理。因此 v1 采用与 `serde_json::Number` 相同的思路：

- `parse` 做数字语法校验，构造 `Json::Number(f64, raw)`：第一字段按原文转成 f64 用于数值匹配/比较，第二字段保存原始文本供 `stringify` 原样输出；
- `stringify` 原样输出 `raw`，所以 `parse(s)` 再 `stringify` 对数字是**逐字符保真**的（`-2.50e+2` 不会变成 `-250`）；
- 需要数值时显式调用 `as_i64()`（整数且落在 `i64` 范围才有值）或 `as_f64()`（交给 `str.to_f64()`）；
- 手工构造数字：`number_i64(v)` 写 `Json::Number(v as f64, to_string(v))`；`number_f64(v)` 对 NaN/±inf 按 JSON 惯例（同 JS `JSON.stringify`）落成 `Json::Null`，有限数保证第二字段带小数点/指数标记（如 `1.0`），不会产出非法 JSON。`Json::Number(f64, str)` 是公开变体，调用方手工传入时第二字段必须是合法 JSON 数字文本、第一字段应与文本一致（`stringify` 不再二次校验，只输出第二字段）。

### 2.2 为什么对象是 `Vec<(str, Json)>` 而不是 `Map<str, Json>`

- 保留**键出现顺序**：JSON 文本顺序在读取、日志、签名、往返时都有意义；内建 `Map` 迭代序取决于哈希桶，且 `Map` 没有直接保序的 `get` 返回方式——用 `Vec` 反而能同时支持 `get` 返回 `Option<&Json>` 与按序 `stringify`。
- 重复键：`parse` 原样保留所有键值对（`stringify` 也保留），`Json::get(key)` 按常见解析器习惯**以最后一次出现为准**。
- JSON 往返不依赖哈希表——`Map` 的迭代序取决于哈希桶，`stringify` 要保序，`Vec` 是唯一两者都满足的载体。**注**：`Map` 作结构体/枚举字段的 codegen 缺口已在 12-17 修复（`TdItem::Map` 并入 typedef 依赖排序，`lx_map_*` 句柄声明排在用它的 struct 之前，回归见 `tests/core/map_field.lx`），本条不再以「编不过」为由。

`Json::Number(f64, str)` 的第二字段直接写 `String` 里的原始文本（第一字段存数值），`Object` / `Array` 由 `Vec` 承载，递归 enum 由 `Vec<Json>` 打破直接自包含，当前编译器可直接编译（`tests/core/json.lx` 覆盖嵌套 `[ {"a":[...]}]`）。

## 3. 解析行为（`parse`）

递归下降：`value` → 对象/数组/字符串/数字/字面量。

- 空白只接受 RFC 8259 的四种：空格、`\t`、`\n`、`\r`；开头/结尾可有空白。
- 对象：键必须是字符串，`:` 后是值，`,` 分隔，禁止尾随逗号；空对象直接 `}`。
- 数组同构，禁止尾随逗号；空数组 `]`。
- 字符串：
  - 转义 `\" \\ \/ \b \f \n \r \t` 与 `\uXXXX`；
  - `\uXXXX` 支持高代理 `D800–DBFF` + 紧随的 `\u` 低代理 `DC00–DFFF` 合成一个码点；孤立高/低代理报错；
  - 拒绝未转义的 `< 0x20` 控制字符；输出按 UTF-8 原样保留（含非 ASCII）；
  - 输入字节按 UTF-8 校验（含过长编码、代理区、越界码点），非法 UTF-8 报错。
- 数字：`-? (0 | [1-9][0-9]*) (\.[0-9]+)? ([eE][+-]?[0-9]+)?`：
  - 拒绝前导零（`01`）、`+1`、`.5`、`1.`、`1e`；
  - 语法通过即保存原文（包括 `-0`、`1e999`、超长整数/小数）。
- 字面量：仅 `true`/`false`/`null`，大小写敏感；`trux` 等报错。
- 嵌套深度：每进入一个数组/对象 `depth++`，超过 128 报 `嵌套过深（上限 128 层）`，错误偏移指向触发深度的 `[`/`{`。

### 错误模型

```lx
pub struct JsonError {
    offset: usize,  // 输入串中的字节偏移（0 基）
    msg: str
}
```

`JsonError::describe()` 返回 `"偏移 N: 消息"`。所有错误都只返回 `Result::Err`，不 `panic`；`?` 在本模块内用显式 `match` 转交（v1 的 `?` 不跨 `Result` 错误类型传递，也不在 `Result<T, E>` 返回函数里直接提升不同 `T`）。

## 4. 序列化行为（`stringify`）

- 输出紧凑 JSON：无多余空白；数组 `[a,b]`、对象 `{"k":v,...}`，对象/数组保持原顺序。
- 字符串转义：`"` → `\"`、`\` → `\\`、退格/换页/换行/回车/制表 → `\b \f \n \r \t`，其它 `< 0x20` 控制字符 → `\u00xx`（小写十六进制）；非 ASCII 原样 UTF-8 输出；`/` 不转义。
- 数字：`Json::Number(_, raw)` 原样输出第二字段原文。
- `Json::Bool` → `true`/`false`，`Json::Null` → `null`。
- 不检验手工构造的 `Json::Number` 文本（文档约定合法，只输出第二字段）；`stringify` 不返回 `Result`，含非法数字文本的手工值属于调用方违约。

### 4.1 格式化输出 `stringify_pretty`

- 每层缩进 2 个空格；数组元素与对象键值对各占一行，分隔逗号紧跟在上一个值后。
- 对象键后固定 `": "`；空数组输出 `[]`、空对象输出 `{}`（不换行展开）。
- 标量复用 `stringify_value` 的转义规则；末尾**不**追加换行。
- 例：

```json
{
  "a": 1,
  "b": [
    true,
    null
  ]
}
```

## 4.2 深比较与读取辅助

- `Json::eq(&self, other: &Json) -> bool`：递归深比较。`Null`/`Bool`/`Number`/`Str` 标量按类型和原值比较（`Number` 按数值比较（`1 == 1.0`））；`Array` 长度相同且逐元素相等；`Object` 忽略键顺序，重复键按键值**多重集合**配对（同一键值出现次数一致即相等）。
- `Json::at(&self, index: usize) -> Option<&Json>`：仅 `Array` 且 `index < items.len()` 返回值引用，越界或非数组得 `None`。
- `Json::len(&self) -> Option<usize>`：数组元素个数或对象键值对个数（重复键也计数）；标量得 `None`。
- `Json::as_bool` / `Json::as_str`：类型匹配返回值（`str` 为借用视图），否则 `None`。
- 不提供返回 `&Vec<...>` 的 `as_array` / `as_object`：需要遍历容器时直接 `match` 枚举变体或配合 `at` / `get` / `len`（避免把 match 绑定里的容器句柄副本地址返回出去）。

## 5. 模块加载与使用方式

`core/json.lx` 加入 `module.rs` 的 `CORE_FILES`，自动展开成 `mod core { mod json { ... } }`，无需 `use` 也能用全路径：

```lx
use core::json::Json;
use core::json::parse;
use core::json::stringify;

fn main() {
    let doc = parse("{\"name\":\"lx\",\"tags\":[\"lang\",\"json\"]}")
    match doc {
        Result::Ok(v) => {
            println(stringify(&v))
            match v.get("name") {
                Option::Some(name) => println(stringify(name)),
                Option::None => println("missing"),
            }
        },
        Result::Err(e) => println(e.describe()),
    }
}
```

注意：`use core::json::Json;` 在函数体内绑定可用于 `let` 类型标注/构造/模式；**函数签名**里的类型位置需要写全路径 `core::json::Json`（sema 目前先做签名再做 `use` 绑定，属已知顺序限制；测试 `parse_result` 即按全路径书写）。解析/序列化函数本身可用 `use` 后的短名调用。

## 6. JSON 构造字面量（v1.1，语法糖）

借鉴 MoonBit 的「期望类型驱动的字面量重载」，让动态 JSON 的构造接近 JSON 文本本身；本节只讲构造，模式匹配见 6.2。

```lx
use core::json::Json;
use core::json::stringify;

fn build(): core::json::Json {
    {
        "name": "lx",
        "score": 1.50,
        "ok": true,
        "none": null,
        "tags": ["a", 2, false],
        "nested": {"empty": {}},
    }
}

fn main() {
    let j: Json = build()
    println(stringify(&j))
    println(stringify(&{"direct": [1, 2]}))   // 取地址的临时值同样可用
}
```

规则：

- **期望类型是 `core::json::Json` 时触发**：`let j: Json = …`、函数返回值/实参、结构体/枚举字段、`&json_literal`（期望 `&Json`）等位置都会把期望类型传下来。
  - 对象：`{ "key": value, ... }`，键必须是字符串字面量；允许换行与尾随逗号；保留键顺序与重复键（重复键全部写入 `Json::Object`，`get` 仍取最后一次）。
  - 数组：复用现有 `[...]` 语法，递归要求元素也是 `Json`；`[]` 是空数组。
  - 标量：数字（含 `-1` 与 `1_000`）、字符串、`true`/`false`、`null` 分别落成 `Json::Number(数值, 原文)` / `Json::Str` / `Json::Bool` / `Json::Null`。
  - 空对象：期望 `Json` 的 `{}` 落成 `Json::Object(Vec::new())`；非 `Json` 位置的空 `{}` 仍是原来的空块/`()`。
  - 值可以是一个已有的 `Json` 表达式（变量、`Json::...` 构造、返回 `Json` 的调用）。
- **只支持字面量，不做任意类型的隐式转换**：`{"a": n}` 里的 `n` 若是 `i32`/`str` 等非 `Json` 类型会报 `LX0338`，需显式用 `number_i64(n)` / `number_f64(n)` / `Json::Str(...)` 等构造。这样避免引入全局隐式转换，也不掩盖精度/所有权语义。
- **数字保真**：数字字面量去掉 `_` 后必须符合 RFC 8259 number 语法；十进制整数不按 `i32`/`i64` 截断，直接保存原文（如 `123456789012345678901234567890`）。不接受 `0x`/`0o`/`0b`、前导零（`01`）或类型后缀（`1i64`），报 `LX0338`。
- **没有期望类型时报 `LX0337`**：`let x = {"a": 1}` 这种无标注写法无法推断是对象字面量，诊断提示补 `let x: Json = …` 或放到返回/形参/字段为 `Json` 的位置。
- **不改变普通数组/块的语义**：解析器只在 `{` 后看到「字符串 + 冒号」时按 JSON 对象解析；`{ "hi" }` 仍是块表达式。`[...]` 是否成为 JSON 数组完全由 sema 的期望类型决定。

实现位置：

- `parser.rs`：`ExprKind::JsonObject`，解析 `{ "k": v, ... }`（`json_object_ahead` 负责与块/结构体区分）。
- `sema.rs`：`core::json::Json` 期望类型下的字面量分派、`LX0337`/`LX0338` 校验、`borrow_expect` 让 `&{...}` 拿到内层 `Json` 期望。
- `codegen.rs`：`gen_json_literal` 用已有的 `Json` 枚举构造器与 `Vec` 运行时构建对象/数组；不需要改 `core/json.lx` 的运行时。
- 模式匹配见 6.2（`{ "k": Number(n, raw), .. }` 形式已支持）。

> 已知限制：Tree-sitter 语法高亮暂未识别新的 JSON 对象字面量（解析器对 `Rect { w, h }` 与 `{ "k": v }` 的 LR 歧义需要单独调整语法），不影响 `lx` 编译与运行。

## 6.2 JSON 模式匹配（v1.2）

当被匹配值是 `core::json::Json` 或 `&Json` 时，`match` 在原有枚举变体模式之外支持类型驱动的 JSON 形状模式：

```lx
use core::json::Json;
use core::json::parse;
use core::json::stringify;

fn describe(j: core::json::Json) {
    match j {
        { "type": "user", "name": Str(name), "tags": [first, .., last] } as whole => {
            println(name)
            println(stringify(&first))
            println(stringify(&last))
            println(stringify(&Json::Object(whole)))
        }
        { "type": "user", "name": Str(name), .. } => println(name),
        [1, 2, ..] => println("array starts 1,2"),
        "ping" => println("ping"),
        1 => println("number 1"),
        2.5 => println("number 2.5"),
        -2 => println("number -2"),
        true | false => println("bool"),
        null => println("null"),
        { .. } => println("object"),
        _ => println("other"),
    }
}
```

### 6.2.1 模式种类

- **对象模式 `{ "k": pat, .. }`**：键可以是字符串字面量，或编译期 `str` 常量（路径解析同普通常量引用，可前向/可 `use`/可模块路径；非常量、非 `str` 或初值不可编译期求值报 `LX0241`；重复键按解析后的键判断）。字段间逗号分隔，允许换行、尾随逗号；对象模式**始终开放**（MoonBit Map 模式语义）：未列出的键一律忽略，`..` 只是显式开放标记（可省略，可写在末尾并允许尾随逗号）。空对象模式 `{}` 匹配任意对象，`{ .. }` 同样匹配任意对象。
- **数组模式 `[...]`**：在 `Json` 上复用数组语法匹配 `Json::Array`。不带 `..` 要求长度精确相等；带 `..` 时长度至少为列出项数，`..` 可位于首/中/尾，`..` 之后的项从数组末尾对齐；`..name` 把剩余部分绑定为切片视图（Json 数组得 `&[Json]`，普通数组/切片/Vec 得 `&[T]`），可写 `[first, ..mid, last]`。普通数组/切片/Vec 同样支持 `..name`。
- **JSON 字面量模式**：字符串匹配 `Json::Str` 且原文相等；`true` / `false` 匹配 `Json::Bool`；`null` 匹配 `Json::Null`；数字按**数值**匹配（`1` 同时匹配 `"1"`、`"1.0"`、`"1e0"`，`1.5` 匹配 `"1.50"`，`-0` 匹配 `0`，支持一元负号）。
- **枚举变体模式**：`Json::Array(items)`、`Json::Object(items)`、`Number(n, raw)`、`Str(s)`、`Bool(b)`、`Null` 继续可用，并且内部可以继续嵌套 JSON 模式（如 `Json::Array([Json::Null, ..])`）。
- **绑定与数字数值语义**：裸小写名绑定 `Json` 子值；`Str(s)` 绑定 `str`；`Number(n, raw)` 的 `n` 绑定数值 `f64`、`raw` 绑定原始数字文本 `str`（也可写 `Number(n, ..)` 只取数值）。数字字面量模式按**数值**匹配：`1` 同时匹配 `"1"`、`"1.0"`、`"1e0"`，`1.5` 匹配 `"1.50"`，`-0` 匹配 `0`；`Json::eq` 的数字比较也按数值（`1 == 1.0`），`stringify` 仍输出原始文本。`|` 组合可用于字面量/无绑定模式（如 `"a" | "b"`、`true | false`）；带绑定的 `|`（如 `[Str("a"), x] | [x, Str("a")]`）要求各分支绑同一组变量，parser 会把嵌套/顶层带绑定 `|` 按笛卡尔积展开成多条分支。
- **`with` 默认绑定**：`Some(x) | (None with x = 0)` 中 `(pat with x = expr)` 给该分支补默认值，仅当该分支命中且内层模式未绑定 `x` 时使用；`with` 只在括号内书写，可写多个 `name = expr`。
- **`as` 绑定**：`as` 的优先级低于 `|`，`"a" | "b" as s` 绑定整个或模式的值；`as` 可用于任意类型。在 Json 上，直接容器/字面量模式绑定提取后的原生值：`{ ... } as whole` 的 `whole` 是 `Object` 负载 `Vec<(str, Json)>`、`[..] as xs` 是 `Vec<Json>`、`"hi" as s` 是 `str`、`true as b` 是 `bool`、数字字面量 `as` 得到原始文本 `str`；枚举变体模式（如 `Number(n, raw) as num`、`Json::Str(s) as whole`）仍绑定整体 `Json` 视图。匹配 `&Json` 时绑定的是借用/拷贝视图。`str` 等字段内部也可写 `Str("a" | "b" as s)`，得到的 `s: str`。

### 6.2.2 语义

- **只在 `Json` 上启用**：sema 根据被匹配值类型（穿透 `&`）判断是否允许对象/数组/字面量模式。非 `Json` 类型写 `{ ... }` 或 `as` 绑定报 `LX0241`。
- **可选键 `"k"? : pat`（MoonBit Map 模式语义）**：无论键是否存在都匹配；键缺失对应 `None`，键存在对应 `Some(值)`：`"k"? : None` 仅匹配键缺失，`"k"? : Some(pat)` 仅匹配键存在且值满足 `pat`，`"k"? : _` 不限制存在性（`pat` 仍是 JSON 模式，例如 `Some(Str(s))`、`Some(2)`）。可选键可缺席/存在，按上述 `None`/`Some` 语义匹配；其余列出的必需键必须存在。`"k"?` 后只能写 `None`/`Some(...)`/`_`，其他写法报 `LX0241`。
- **对象查找与重复键**：数据对象中同一键出现多次时，按**最后一次**出现的值匹配（与 `Json::get` 一致）。模式里重复写同一个键报 `LX0241`。
- **开放语义**：对象模式无论是否写 `..` 都只检查列出的键（必需键存在且匹配，可选键按 `None`/`Some` 语义匹配），数据中额外键被忽略；MoonBit Map 模式没有闭合语法，需要精确键数时写守卫 `if j.len().unwrap_or(0) == N`（重复键仍按出现次数计入 `len`）。
- **嵌套与 `&Json`**：匹配 `&Json` 时先按值视图解构，嵌套绑定与 `as` 绑定都是 `Json` 拷贝视图/`str` 借用视图，不移动原 JSON 数据；借用里不能按值移出。
- **穷尽性与嵌套覆盖**：`match Json` 未写 `_`/裸绑定兜底时按 `Json` 的六个变体统计覆盖，并细化嵌套形状：`Bool` 分 `true`/`false` 两格统计（缺一边报 `Json::Bool(false)` 这类具体缺失）；数组按长度分区统计——`[..]`/`[..rest]` 覆盖全部数组，`[]` + `[_, ..]`（列表项均为通配）合起来也覆盖全部长度，`[..]` 的列表项带不可反驳约束时同样覆盖对应长度；对象按开放语义统计——`{}`/`{ .. }`/只含 `"? : _"` 的模式覆盖全部对象，多个对象模式若在「键存在/缺席」的所有组合上完备（如 `{ "k"? : None }` 与 `{ "k"? : Some(_) }` 合起来）也覆盖 `Object`；带非通配值约束（如 `{ "k": Str(_) }`）保守不算完备覆盖。`{ ... }`、`[..]`、`Str(_)`/`Str(s)`、`Number(_, _)`/`Number(n, raw)`、`true` 与 `false` 合起来（或 `Bool(_)`）、`null`、`as`/`with` 透传内层；`"x"`、`1`、`[1, ..]` 只匹配部分值。带守卫的分支不计入覆盖；缺失时报 `LX0237` 并列出缺失变体或具体缺口。
- **不可达分支诊断（`W0127`）**：Json `match` 中某分支被前面无守卫的模式完全覆盖时给 `W0127` 告警（只告警不阻断）：包括前序分支合起来已覆盖整个 Json（后面的 `_`/兜底分支不可达）、重复模式（`Str("a")` 两次、`Str(_)` 之后的 `Str("a")`）、`{ .. }` 之后的任意对象模式、`[..]` 之后的数组模式、相同的字面量/构造器模式（`true` 与 `Bool(true)`、`"s"` 与 `Str("s")`、`null` 与 `Null` 视为等价）。带守卫的分支不压后续分支，但自身被前面完全覆盖时同样告警。
- **多行规则**：对象模式的大括号内可任意换行，键值对之间与 `..` 后允许尾随逗号；数组模式的方括号内规则相同；模式可在 `match` 臂里跨多行书写，`as name` 紧跟在子模式之后。
- **代码生成**：所有 JSON 模式统一走 if 链（`pat_forces_chain`），不进入 `switch`。对象模式只按每个列出的键调用 `lx_json_pat_obj_get` 从后往前查找最后一次出现（开放匹配不校验键集合），常量键在 modnames 阶段解析为字符串字面量；数组按下标/尾部偏移访问；字面量比较 tag 与值（字符串用 `lx_str_eq`，数字用第一字段 f64 数值比较）；`as` 绑定拷贝子模式值视图。生成的辅助函数只在程序加载 `core::json::Json` 时发射。

实现位置：

- `ast.rs`：`Pat::JsonObject { fields, rest }`、`Pat::As { pat, name, span }`，同步 `binding_names` / `binds` / `pat_text`。
- `parser.rs`：`pat_with_as` 解析 `pat as name`；`pat_atom` 解析 `{ "k": pat, .. }` 与 `null` 字面量模式；数组模式支持多行换行。
- `sema.rs`：`bind_pat` 对 `Json` 校验对象模式重复键、`as` 仅限 `Json`、字面量仅限 JSON 标量；`JsonCover`/`pat_subsumes_json` 计算嵌套穷尽覆盖与 `W0127` 不可达分支。
- `codegen.rs`：`bind_pat_at` 展开对象/数组/字面量/`as` 条件与绑定；`gen_guarded_match` 的 if 链与所有权追踪复用现有路径；`pat_forces_chain` 强制链式匹配；typedef 之后按需发射 `lx_json_pat_obj_get` / `lx_json_pat_obj_only`。
- `lower.rs` / `modnames.rs`：补齐新模式的类型 lowering 与模块名改写/绑定名收集。
- `fmt.rs`：token 流格式化无需专门处理，`as` 与对象模式经 `lx fmt` 保持幂等。

### 6.2.3 `is` 模式表达式（v1.3）

语法：

- `expr is pat`：布尔表达式，`true` 表示 `expr` 匹配 `pat`；可直接用于 `if`/`while` 条件、`let`、函数实参、`println` 等任意表达式位置。
- `if expr is pat { then } else { else }`（可接 `else if`）：`pat` 的绑定变量在 `then` 分支可见；`if expr is pat && guard { ... }` 的 `guard` 作为 match 守卫，可引用 `pat` 绑定的变量，且短路求值。
- 优先级：`is` 位于比较层级（高于 `&&`/`||`，低于算术与位运算）；`expr is pat && cond` 解析为 `(expr is pat) && cond`（条件位置且 `is` 在最前时按带绑定条件脱糖为 `match` 守卫）。
- 独立 `expr is pat` 不允许模式绑定变量（报 `LX1010`）；需要绑定只能用 `if expr is pat { ... }` 条件形式。

语义与实现：

- 所有 `match` 模式（Json 对象/数组/字面量/可选键/常量键、枚举变体、字面量、`as`/`|`/`with`、`..`）均可用于 `is`；模式类型检查复用 `match` 的 `bind_pat` 与注册表，类型不匹配的报错同 `match`。
- parser 直接脱糖为现有 `ExprKind::Match`：
  - `expr is pat` → `match expr { pat => true, _ => false }`；
  - `if expr is pat [&& guard] { then } else { else }` → `match expr { pat [if guard] => then, _ => else }`，无 `else` 时 else 分支为空块（unit）。
  代码生成与作用域复用现有 `match`，`_` 分支标记为语法合成（`MatchArm.span = Span::default()`），sema 不对合成 `_` 发 `W0127` 不可达告警。
- 已知边界：`if a && expr is pat` 不提供绑定作用域（按普通表达式脱糖，带绑定报 `LX1010`）；模式内附带绑定但未在 then/guard 使用的变量同样按 `match` 规则检查。
- 回归：`examples/is_pattern.lx`、`tests/core/is_pattern.lx` 与 `core_std::core_is_pattern_expectation`（正向输出逐行比对 + 独立 `is` 绑定负向 `LX1010`）。

### 6.3 `#[derive(Json)]`（v1.4）

语法：`#[derive(Json)]` 写在非泛型具名字段 `struct` 或非泛型 `enum` 前（与 `Eq`/`Ord`/`Display`/`Hash` 可并列）。声明期展开为固有方法：

- `to_json(&self) -> core::json::Json`
- `from_json(&core::json::Json) -> Result<T, core::json::JsonDecodeError>`
- `from_json_at(&core::json::Json, path: str)`：内部递归入口，供嵌套派生类型携带路径前缀（用户通常只调 `from_json`）。

字段映射：

| lx 类型 | JSON 表示 / 解码规则 |
| --- | --- |
| `bool` | `Json::Bool`，严格匹配 |
| `i8`/`i16`/`i32`/`i64`/`isize`、`u8`/`u16`/`u32`/`u64`/`usize` | `Json::Number`，按原始文本解析整数并做目标宽度范围检查；拒绝小数/指数/负号（无符号） |
| `f32`/`f64` | `Json::Number`，取数值字段 |
| `str` | `Json::Str` |
| `Option<T>` | `None` → `null`；`Some(v)` → `v`；字段缺失视为 `None` |
| `Vec<T>` | `Json::Array`，逐元素递归 |
| `core::json::Json` | 原样深拷贝 |
| 其他无实参具名类型 | 必须同样 `#[derive(Json)]`，递归调其 `to_json` / `from_json_at` |

- 结构体：`Json::Object`，键按字段声明顺序；未知字段忽略；非 `Option` 字段缺失报 `"缺少字段"`（路径为字段路径）。
- 枚举（外部标记，serde 风格）：
  - 无载荷变体（`Empty`、空元组/空结构体变体）↔ 字符串 `"Empty"`；
  - 单字段元组变体 `Circle(f64)` ↔ `{"Circle": 2.5}`；
  - 多字段元组变体 `Rect(i32, i32)` ↔ `{"Rect": [3, 4]}`（数组长度必须精确匹配）；
  - 结构体变体 `Label { text: str, size: Option<i32> }` ↔ `{"Label": {"text": "...", "size": 7}}`（`Option` 字段缺失按 `None`）。
  解码对象变体时要求恰好一个键（多于/少于都报错），未知标记报 `"未知枚举变体"`。
- 错误：新增 `JsonDecodeError { path, msg }`（`describe()` 返回 `路径: 消息`），错误路径形如 `$.user.tags[2]`、`$.Rect`；语法解析错误仍用 `JsonError`，两者分开。核心辅助 `decode_bool`/`decode_i8`/…/`decode_f64`/`decode_u64`/`decode_str`、`number_u64`、`clone_json`、`decode_error` 由 `core::json` 提供。
- 诊断：泛型类型、元组结构体、`#[derive(Json)]` 不支持字段类型（如 `char`、引用、数组、元组、泛型字段）报 `LX0311`；未知派生名仍 `LX0310`。不支持 `rename`/`default`/`flatten` 等字段属性（v1 无属性支持）。
- 模块内派生与跨模块使用：类型在 `mod` 内或通过 `use @mod::Type` / `@mod::Type::from_json` 调用时，`modnames` 展平阶段把 `类型::关联函数` 路径与结构体/枚举类型前缀一起改写为规范名，`sema` 同步支持模块/use 视角的关联函数查找（修复模块内派生 JSON 类型无法调用静态解码入口的问题）。

实现位置：

- `crates/lx/src/derive.rs`：`JsonTy` 类型白名单与递归展开；`JsonGen` 生成合成 `impl` 源码（字段/变体编码、递归解码与错误路径）；合成 token 的 span 统一指向原声明。
- `crates/lx/src/parser.rs`：派生列表加入 `Json`；拆分 `parse_program_no_derive` 供合成源码解析。
- `crates/lx/src/modnames.rs` / `sema.rs`：`T::func` 关联函数在模块展平与类型检查阶段按模块/use 绑定解析。
- `core/json.lx`：`JsonDecodeError`、`decode_error`、`number_u64`、`clone_json`、`decode_*` 辅助与 `Json::as_u64`。

### 6.4 `JsonStream` 增量解析（v1.5）

`JsonStream` 适合大文件/网络分块输入：只保留解析状态、未完成 token（字符串片段、数字原文、字面量进度）与已完成的容器节点，**不保留完整输入文本**。本阶段不做 SAX 事件流，也不支持 chunk 跨 UTF-8 码点拆分（每个 chunk 必须是合法 UTF-8 的 `str`）。

API：

- `JsonStream::new() -> JsonStream`
- `stream.feed(chunk: str)`：喂入一块输入；语法错误立即记入流内并置粘性失败（后续 `feed` 不再推进、不覆盖首个错误）；偏移是累计已喂入字节的绝对偏移。空 chunk 合法且无副作用。
- `stream.finish() -> Result<Json, JsonError>`：结束输入并校验根值完整、没有尾随非空白内容；重复调用成功流返回根值深拷贝。

行为约定：

- 根值可以是任意 JSON 值（标量/数组/对象）；根值完成后仅允许空白，`feed` 再收到非空白立即报 `JSON 末尾有多余内容`。
- 字符串内容、转义序列（含 `\uXXXX` 与 UTF-16 代理对）、数字（`-`/小数点/指数/前导零检查）、字面量 `true`/`false`/`null` 与对象键均可跨任意 chunk 边界；数字在遇到非数字字符时收尾并把该字符交回结构状态重新处理。
- 容器状态机覆盖：`[` 后允许 `]`、尾随逗号报错、对象键必须字符串、缺冒号/缺逗号/缺右括号、数组/对象未闭合；`finish` 对未完成状态给出与 `parse` 同类的中文错误与绝对偏移（`意外的输入结束`、`数组没有闭合`、`对象没有闭合`、`字符串没有闭合`、转义不完整/十六进制不足/代理项缺失等）。
- 嵌套深度上限同 `parse`（128 层，`[`/`{` 计数，超出报 `嵌套过深（上限 128 层）`，偏移为第 129 层容器起始字节）。
- 错误类型仍为 `JsonError { offset, msg }`，与 `#[derive(Json)]` 的 `JsonDecodeError` 分离。

实现位置：`core/json.lx` 的 `pub struct JsonStream`（状态编号机 + 容器栈 + 帧键存储 + token 字段），`tests/core/json_stream.lx` 与 `core_std::core_json_stream_expectation` 覆盖分块、token 跨界、错误粘性、深度上限与 finish 不完整状态；`examples/json_stream.lx` 演示。

## 7. 验证与后续

- `tests/core/json.lx`：基本类型、空白、顺序、数字原文保真、`as_i64` 越界、`number_i64`/`number_f64`/NaN→null、转义与代理对、对象 `get` 重复键/缺失、`is_null`、错误偏移/消息、深度 128 上限；以及 `at` / `len` / `as_bool` / `as_str`、`eq` 深比较（对象键序、数组顺序、重复键多重集合、数字原文）、`stringify_pretty` 缩进与空容器。
- `crates/lx/tests/core_std.rs::core_json_parse_stringify_match_expectation`：逐行精确比对上述输出；`core_source_files_check_clean` 自动覆盖 `core/json.lx` 的直接检查零诊断。
- 文档：教程 `08.collections.md` 的 JSON 小节、`README.md` 的 core 清单、`lx reference` 重生成。
- `is` 模式表达式：`tests/core/is_pattern.lx` + `core_std::core_is_pattern_expectation`（Json 绑定/守卫/枚举/独立 bool/负向 LX1010），`examples/is_pattern.lx` 演示。
- `#[derive(Json)]`：`tests/core/json_derive.lx` + `core_std::core_json_derive_expectation`（结构体/枚举/可选/容器/嵌套/跨模块/错误路径），`crates/lx/tests/derive.rs` 覆盖 `LX0311` 负向（不支持字段/泛型/元组结构体），`examples/json_derive.lx` 演示。
- `JsonStream`：`tests/core/json_stream.lx` + `core_std::core_json_stream_expectation` 覆盖逐字节/多步长分块、跨块字符串键与代理对/数字/字面量、错误粘性、尾随内容与深度 128/129，`examples/json_stream.lx` 演示。
- 后续可选：`examples/deps/json` 改调用 `core::json`；SAX 风格事件流（本阶段不做）。
- JSON 构造字面量：`tests/core/json_literal.lx`（对象/数组/标量/空对象/重复键/转义/数字保真/`&{...}`/调用/返回/字段/枚举载荷/多行尾随逗号）与 `core_json_literal_match_expectation` 精确比对输出，并覆盖 `LX0337`/`LX0338` 负向诊断；`examples/json_literal.lx` 为可直接运行的演示。后续可选：Tree-sitter 语法高亮适配、JSON 模式匹配。
