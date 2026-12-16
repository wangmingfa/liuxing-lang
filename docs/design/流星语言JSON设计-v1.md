# 流星语言 JSON 库设计 v1

> 对应看板 P3「序列化（JSON）：无 `parse`/`stringify`」。
> 实现位置：`core/json.lx`（预置 `core` 模块下的 `json` 子模块，纯 lx 影子实现，不动编译器内建）。
> 测试：`tests/core/json.lx` + `crates/lx/tests/core_std.rs::core_json_parse_stringify_match_expectation`。

## 1. 目标与非目标

**目标（v1）**

- 提供 `parse(src: str) -> Result<Json, JsonError>` 与 `stringify(&Json) -> str`。
- 按 RFC 8259 校验 JSON 文本：对象/数组/字符串/数字/`true`/`false`/`null`、四种空白、完整字符串转义（含 `\uXXXX` 与 UTF-8 代理对）。
- 解析失败返回**带字节偏移的中文错误**，不 panic；嵌套深度上限 128 防恶意输入打爆调用栈。
- 大整数、高精度小数**不丢精度**；对象保留源文本/构造时的键顺序。
- 公开构造/读取辅助：`number_i64` / `number_f64`、`Json::get` / `is_null` / `as_i64` / `as_f64`、`JsonError::describe`。

**非目标（v1，留待后续）**

- 不做 `stringify_pretty`（缩进格式）、不做流式解析/大文件增量解析。
- 不做编译器内建或 `#[derive(Json)]`；先以纯 lx 标准库模块落地，验证 API 与边界。
- 不支持 JSON 注释、尾随逗号、NaN/Infinity 字面量（`JSON.parse` 也拒绝）。
- `number_f64` 的小数格式沿用 lx 的 `to_string`（默认 6 位有效数字）；需要保留完整十进制文本时直接写 `Json::Number("...")`（或经由 `parse` 得到）。

## 2. 动态值表示

```lx
pub enum Json {
    Null,
    Bool(bool),
    Number(str),          // 原始 JSON 数字文本，已通过语法校验
    Str(str),
    Array(Vec<Json>),
    Object(Vec<(str, Json)>)
}
```

### 2.1 为什么数字存字符串而不是 i64/f64

JSON 本身没有整数精度上限，也没有规定小数必须是 IEEE-754 double。若把 `1.234567890123456789` 解析成 `f64`，再 `stringify` 会变成另一个数；超过 `i64` 的整数同理。因此 v1 采用与 `serde_json::Number` 相同的思路：

- `parse` 只做数字语法校验，原文保存在 `Json::Number(raw)`；
- `stringify` 原样输出 `raw`，所以 `parse(s)` 再 `stringify` 对数字是**逐字符保真**的（`-2.50e+2` 不会变成 `-250`）；
- 需要数值时显式调用 `as_i64()`（整数且落在 `i64` 范围才有值）或 `as_f64()`（交给 `str.to_f64()`）；
- 手工构造数字：`number_i64(v)` 直接 `to_string(v)`；`number_f64(v)` 对 NaN/±inf 按 JSON 惯例（同 JS `JSON.stringify`）落成 `Json::Null`，有限数保证带小数点/指数标记（如 `1.0`），不会产出非法 JSON。`Json::Number("...")` 是公开变体，调用方手工传入时必须保证是合法 JSON 数字文本（`stringify` 不再二次校验）。

### 2.2 为什么对象是 `Vec<(str, Json)>` 而不是 `Map<str, Json>`

- 保留**键出现顺序**：JSON 文本顺序在读取、日志、签名、往返时都有意义；内建 `Map` 迭代序取决于哈希桶，且 `Map` 没有直接保序的 `get` 返回方式——用 `Vec` 反而能同时支持 `get` 返回 `Option<&Json>` 与按序 `stringify`。
- 重复键：`parse` 原样保留所有键值对（`stringify` 也保留），`Json::get(key)` 按常见解析器习惯**以最后一次出现为准**。
- 语言现状：`Map<str, Json>` 作为枚举/结构体载荷字段在当前 codegen 下会因 `lx_map_*` typedef 发射顺序缺声明（`struct S { m: Map<str, i64> }` 也触发），且 JSON 往返不依赖哈希表；这一 codegen 缺口另记待认领项。

`Json::Number(str)` 直接写 `String` 里的原始文本，`Object` / `Array` 由 `Vec` 承载，递归 enum 由 `Vec<Json>` 打破直接自包含，当前编译器可直接编译（`tests/core/json.lx` 覆盖嵌套 `[ {"a":[...]}]`）。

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
- 数字：`Json::Number(raw)` 原样输出。
- `Json::Bool` → `true`/`false`，`Json::Null` → `null`。
- 不检验手工构造的 `Json::Number` 文本（文档约定合法）；`stringify` 不返回 `Result`，含非法数字文本的手工值属于调用方违约。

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

## 6. 验证与后续

- `tests/core/json.lx`：基本类型、空白、顺序、数字原文保真、`as_i64` 越界、`number_i64`/`number_f64`/NaN→null、转义与代理对、对象 `get` 重复键/缺失、`is_null`、错误偏移/消息、深度 128 上限。
- `crates/lx/tests/core_std.rs::core_json_parse_stringify_match_expectation`：逐行精确比对上述输出；`core_source_files_check_clean` 自动覆盖 `core/json.lx` 的直接检查零诊断。
- 文档：教程 `08.collections.md` 的 JSON 小节、`README.md` 的 core 清单、`lx reference` 重生成。
- 后续可选：`stringify_pretty`、流式解析、`Json::eq`/索引辅助、`#[derive(Json)]`（需 trait/derive 代码生成，另立设计）。
