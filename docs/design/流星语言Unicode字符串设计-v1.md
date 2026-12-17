# 流星语言 Unicode 字符串设计 v1

> 看板条目：P3「Unicode 字符串：`len`/`trim`/大小写/`split` 全按字节，`chars` 只返回码点」
> 状态：**已落地**（2026-12，P0+P1+P2 全做，分支 `wb/unicode-str`；§11 的四个问题按「全做」结论执行，§9 的分期已全部完成，实测数字与初版估算的差异见 §4.5 / §7 的「落地修正」）
> 关联条目：TASKS.md「Unicode 排进 v1 还是 v1.5」（§75 行）——这份稿就是那个问题的答案

## 1. 为什么需要这份稿

`char` 在 SPEC §4.1 的类型表里写着「**Unicode 标量值**」，实现里是 C 的 `char`（8 位、符号性由平台定）。两句话不能同时为真。

这不是「缺一个 API」的缺口，而是三个层面的问题叠在一起：

1. **硬 bug**：`'中'` 这种字面量能过 lexer、能过 sema，到 cc 阶段生成非法 C（§2.1）。用户看到的是 clang 的 `hex escape sequence out of range`，不是流星语言的诊断。
2. **类型说谎**：`s[i]` 声明返回 `char`，实际返回一个有符号字节。`"中"[0] as u32` 得 `4294967268`，用户必须记住写 `& 0xFF`——core 里自己写了 17 处这个样板（§2.2）。
3. **语义缺位**：`trim` 只认 4 个 ASCII 空白，`to_upper`/`to_lower` 只动 ASCII，`chars()` 拿码点却只能装在 `Vec<u32>` 里，而且**没有回头路**——码点变不回字符串。

三件事的共同根因是同一个：**语言里没有「一个 Unicode 码点」这个类型**。所以这份稿不是加几个方法，是先把类型地基补上，再谈语义。

## 2. 现状盘点（实测）

### 2.1 `char` 是 8 位，但 SPEC 说它是 Unicode 标量值

SPEC §4.1 类型表原文：

```
| `char` | Copy | Unicode 标量值 |
```

实现（`codegen.rs`）：

| 位置 | 内容 |
| --- | --- |
| `CTy::Char` 的 C 类型 | `"char"`（第 114 行）——**平台相关符号性**，macOS 上有符号 |
| mangle | `"c"`（第 1478 行） |
| 字面量生成 | `format!("'{}'", c_char(*c))`（第 14407 行）——直接发 C 字符字面量 |
| `c_char` 对 > 0x7E | `format!("\\x{:02X}", other as u32)`（第 19022 行）——**只写 2 位十六进制**，装不下码点 |
| `lx_str_at` | `static char lx_str_at(lx_str s, int64_t i)`——返回单字节 |
| `lx_str_from_char` | `static lx_str lx_str_from_char(char c)`——拷 1 字节 |

`c_char` 的 `{:02X}` 是宽度**下限**不是上限，所以 `'中'`（U+4E2D）会生成 `'\x4E2D'`——C 里 char 装不下，clang 直接拒绝：

```
$ cat > /tmp/u1.lx <<'EOF'
fn main() {
    let c = '中'
    println(c as u32)
}
EOF
$ ./target/debug/lx run /tmp/u1.lx
/var/folders/.../lx-u1-79418.c:3362:17: error: hex escape sequence out of range
 3362 |     char v_c = '\x4E2D';
      |                 ^~~~~~
1 error generated.
error: `cc` 编译失败（退出码 Some(1)）
```

lexer 侧其实是好的——`char_lit()`（`lexer.rs:695`）用 `next_char()` 读**完整 UTF-8 字符**，`value: Option<char>` 装的是真 Rust `char`。问题只出在 codegen 把 32 位码点往 8 位类型里塞。

### 2.2 字符串全按字节

`str` 是 `{ const char *data; int64_t len; }`，`len` 是**字节数**。实测：

```lx no-run
fn main() {
    let s = "中文abc"
    println(s.len())          // 9    ← 字节
    println(s.len_chars())    // 5    ← 码点
    println((s[0] as u32) & 0xFF)  // 228  ← 0xE4，'中' 首字节
    println((s[1] as u32) & 0xFF)  // 184  ← 0xB8，续字节
    let cs = s.chars()
    println(cs.len())         // 5
    println(cs[0])            // 20013  ← 0x4E2D
    println(cs[1])            // 25991  ← 0x6587
    println(s.is_ascii())     // false
}
```

符号扩展陷阱（不写 `& 0xFF` 的后果）：

```lx no-run
fn main() {
    let s = "中"
    println(s[0] as u32)   // 4294967268  ← 0xFFFFFFE4
}
```

`core/` 里 `& 0xFF` 的分布：

| 文件 | 处数 | 用途 |
| --- | --- | --- |
| `core/char.lx` | 10 | 每个 ASCII 判断都要先剥符号位 |
| `core/str.lx` | 7 | `core_fold_byte`、`is_ascii`、`to_bytes`、`core_utf8_decode` |
| 合计 | 17 | 全部是同一个根因的绕过写法 |

非 ASCII 语义的实测缺口：

```lx no-run
println("ä".to_upper())      // ä      ← 期望 Ä
println("Ä".to_lower())      // Ä      ← 期望 ä
println("straße".to_upper()) // STRAßE ← 期望 STRASSE
println("　中文　".trim().len())  // 12  ← 全角空格 U+3000 没被 trim 掉
```

`core_is_ws`（`core/str.lx:24`）只认 `' '`/`'\t'`/`'\n'`/`'\r'`，漏掉 Unicode White_Space 的另外 21 个码点。

### 2.3 已有的一点点 Unicode 设施

S2 那轮补的，都在 `core/str.lx`：

| 设施 | 签名 | 现状 |
| --- | --- | --- |
| `core_utf8_decode` | `fn(s: str, i: i64): (u32, i64)` | 手写 UTF-8 解码，只校验形状（首字节长度 + 续字节 `0xC0` 掩码），不做最长编码/代理区校验，坏字节各出一个 `U+FFFD` |
| `chars()` | `fn(&self): Vec<u32>` | 逐码点解出装进 `Vec<u32>` |
| `len_chars()` | `fn(&self): usize` | 逐码点走一遍计数 |
| `to_bytes()` | `fn(&self): Vec<u32>` | 注释里写着「元素是 `u32`（接口早于 `u8` 落地，先不改签名）」 |
| `is_ascii()` | `fn(&self): bool` | 靠 `& 0xFF` 逐字节判 < 128 |

还有一个运行期版本 `lx_utf8_decode`（`codegen.rs:5052`），给模板插值和 `s[i]` 之外的场景用，与 core 里的 `core_utf8_decode` 是两份独立实现（形状校验口径一致）。

**关键缺口**：`Vec<u32>` → `str` 没有路径。实测：

```
$ echo 'fn main() { let cp: u32 = 20013; let s = cp as str; println(s) }' > /tmp/u4.lx
$ ./target/debug/lx run /tmp/u4.lx
error[LX0235]: 不能从 u32 转换到 str
```

所以今天「解出码点 → 加工 → 拼回字符串」这条路是断的。`chars()` 只能读，不能写回。

### 2.4 `char` 的 `as` 口径（实测）

| 写法 | 结果 | 说明 |
| --- | --- | --- |
| `'a' as u8` | 97 | 位模式重解释 |
| `'a' as u32` | 97 | ASCII 不符号扩展 |
| `'a' as i32` | `LX0235` | 不允许 |
| `65u8 as char` | 65 | 截断 |
| `65u32 as char` | 65 | 截断到 8 位 |
| `200u32 as char` | 4294967240 | 截到 8 位（0xC8）再符号扩展回 u32 |

最后一行说明「`u32 as char` 是截断」这件事，用户从结果上完全看不出来。

## 3. 问题清单

按「不修会出什么事故」排序。

### P0 · 硬 bug（当前就会炸，与 Unicode 决策无关）

| # | 问题 | 现象 |
| --- | --- | --- |
| 1 | `'中'` 等非 ASCII 字符字面量生成非法 C | clang `hex escape sequence out of range`，诊断信息与流星语言无关 |
| 2 | `s[i] as u32` 符号扩展 | 得 `0xFFFFFFE4` 而不是 `0xE4`，静默错误值 |
| 3 | `u32 as char` 静默截断 | `200u32 as char` 得负值再扩展回 u32，无诊断 |

### P1 · 语义缺口

| # | 问题 | 影响 |
| --- | --- | --- |
| 4 | `trim*` 只认 4 个 ASCII 空白 | 全角空格、NBSP、Unicode 各种空格 trim 不掉 |
| 5 | `to_upper`/`to_lower` 只动 ASCII | 拉丁/希腊/西里尔全不转；`ß` 更不转 |
| 6 | `chars()` 返回 `Vec<u32>`，码点没有名字 | `for c in s.chars()` 里拿到的 `c` 是 `u32`，不能调 `char` 的方法 |
| 7 | 无 `Vec<char>` → `str` 路径 | 解码后无法编码回去 |
| 8 | `split("")` 整串一段 | 与 Rust 逐字符切的口径不同 |
| 9 | `trim_matches` 的谓词是 `fn(char): bool`，`char` 装不下非 ASCII | 没法写「去掉所有标点」这类谓词 |

### P2 · 文档矛盾

| # | 位置 | 矛盾 |
| --- | --- | --- |
| 10 | SPEC §4.1 vs §6.17-3 | §4.1 说 `char` 是「Unicode 标量值」，§6.17-3 说「`char` 是单字节 ASCII 字符类型，装不下非 ASCII」 |
| 11 | SPEC §6.19.5 | 「`char` 是有符号单字节」与 §4.1 同款矛盾 |
| 12 | 教程 05 §5.2 | 「`char` 固定 1 字节」——若采纳扩宽方案，这句话要重写 |
| 13 | README 已知限制 #14 | 描述的是现状，扩宽后整条重写 |

## 4. 核心决策

六个决策点，每个给选项、推荐、理由。推荐项前面标 ✅。

### 4.1 决策一：`char` 的宽度与语义

| 选项 | `char` 落地 | `s[i]` | `'中'` | 兼容性 |
| --- | --- | --- | --- | --- |
| A. 保持 8 位，另立 `Rune` 类型 | `char` | `char`（字节） | 报错 | 不破坏 |
| ✅ B. 扩到 32 位，`s[i]` 改返回 `u8` | `uint32_t` | `u8` | 合法 | **破坏**（§8） |
| C. 扩到 32 位，`s[i]` 仍返回 `char` | `uint32_t` | `char`（但装的是字节值 0-255） | 合法 | 破坏 + 误导 |

**推荐 B。** 理由：

1. **`char` 名副其实**。SPEC §4.1 早就写着「Unicode 标量值」，B 是让实现追上文档，而不是改文档迁就实现。
2. **字节访问有正确类型**。`u8` 就是字节，不需要 `& 0xFF`，也没有符号扩展。core 里 17 处样板可以全删。
3. **性能陷阱不该藏在下标里**。`s[i]` 按字节是 O(1)；按码点要扫描到第 i 个字符边界，是 O(n)。同一个语法两种复杂度是灾难（C 的 `strlen` 在循环里已经教过一次）。B 保住了 `s[i]` 的 O(1)。
4. **与 Rust 一致**。`char` = 4 字节标量值、`s.as_bytes()[i]` = 字节、`s.chars()` = 码点迭代，用户心智模型现成。

**为什么否 C**：`s[i]` 返回 32 位 `char` 但值是 0-255，用户会以为 `"中"[0]` 是 `'中'`，实际是 `'\u{E4}'`。这是把今天「8 位 char 的坑」换个形式继续存在，还多了 4 倍内存。否定。

**为什么否 A**：`Rune` 是 `u32` 换个名字，`char` 继续叫「Unicode 标量值」继续名不副实，§3 的 #10/#11 文档矛盾继续存在。而且 `for c in s.chars()` 拿到的还是没方法的包装类型。否定。

### 4.2 决策二：`str` 下标口径

| 选项 | `s[i]` | `s[lo..hi]` | 复杂度 |
| --- | --- | --- | --- |
| ✅ 字节 | 第 i 个字节（`u8`） | 字节区间 | O(1) |
| 码点 | 第 i 个码点（`char`） | 码点区间 | O(n) |
| 禁止单下标 | 报错，必须 `s.bytes()[i]` | 保留字节区间 | O(1) |

**推荐「字节」**（即决策一选 B 后的自然结果）。理由见 4.1 第 3 条。`s[lo..hi]` 保持字节区间不变——它本来就是 O(1) 视图，改成码点区间会引入「切在多字节中间怎么办」的新问题（要么 panic、要么静默对齐，两种都不好）。

**补充**：为码点访问提供显式 API，把 O(n) 摆在名字上：

```lx no-run
s.char_at(i: usize): Option<char>   // 第 i 个码点；越界 None
s.byte_at(i: usize): Option<u8>     // 等价于 get，只是名字更明确
```

`char_at` 的 O(n) 由名字和文档一起说明，不做隐式加速（不加索引缓存）。

### 4.3 决策三：`len()` 语义

| 选项 | `len()` | 说明 |
| --- | --- | --- |
| ✅ 字节（不变） | 字节数 | 与所有容器的 `len()` 一致：`len()` = 元素个数，`str` 的元素是字节 |
| 码点 | 码点数 | `Vec<T>::len()` 与 `str::len()` 语义分裂 |

**推荐「字节」（保持不变）**。理由：`len()` 在 `Vec`/数组/`Map`/`Set`/`str` 上是同一个概念——「元素个数」。`str` 的元素是字节，这是 UTF-8 的物理事实。码点数已经有 `len_chars()`，两个名字并存比一个名字有两种含义好。

教程 05 §5.5 那句「不要用 `.len()` 当字数」保留，但要补一句「要字数用 `len_chars()`」——现在教程说的是「当前版本还没有提供 UTF-8 解码 API」，这是过时信息（S2 已提供）。

### 4.4 决策四：`chars()` 返回类型

| 选项 | 返回 | 影响 |
| --- | --- | --- |
| 现状 | `Vec<u32>` | 码点无方法、无法写回 |
| ✅ 改 | `Vec<char>` | `for c in s.chars() { c.to_upper() }` 自然成立 |

**推荐改成 `Vec<char>`**。前提是决策一选 B（`char` 已能装码点）。改动点：
- `core/str.lx` 的 `chars()` 返回类型改 `Vec<char>`，`core_utf8_decode` 返回的 `u32` 转 `char` 时用 `as`（同宽重解释，见 §6.2 的 `as` 口径）
- `tests/core/str_core.lx` 与 `examples/std/string_parse.lx` 的输出会变——`println(cs[0])` 从打 `20013` 变成打 `中`。这是**期望的**语义改进，测试期望值要跟着改

同理 `to_bytes()` 返回 `Vec<u32>` 改 `Vec<u8>`（注释里自己都写着「接口早于 `u8` 落地，先不改签名」，现在改）。

### 4.5 决策五：Unicode 大小写折叠做到哪一层

| 选项 | 覆盖 | 数据量 | `ß` |
| --- | --- | --- | --- |
| 现状 | 仅 ASCII | 0 | 不转 |
| ✅ 简单映射（1:1） | 1383 个大写 + 1392 个小写码点 | 1329 条区间 ≈ **16 KB** | 不转（保持 `ß`） |
| 完整映射（1:N） | 全部 | +102 条展开规则，`to_upper` 要两遍扫描 | → `SS` |

**推荐「简单映射」**。实测统计（用 Python `str.upper()`/`str.lower()` 逐码点扫 0x110000，只取长度 1 的结果）：

```
简单大写映射: 1383 个码点, 1:N 展开: 102
简单小写映射: 1392 个码点, 1:N 展开: 1
压缩后（实测，stride=1 纯连续区间）: 大写 670 条, 小写 659 条, 合计 1329 条
数据量估算: 1329 条 × 3 个 uint32/int32 = 15948 字节 ≈ 16 KB
```

> **实测修正**：本稿初版估的「380 条 / 6 KB」偏乐观。加上 `(lo, hi, delta, stride)` 四元组后，`stride=2` 只对 `U+0100`–`U+017F` 那一段（拉丁扩展 A 的交替排布）有用；再往后的码点（希腊、西里尔、亚美尼亚、格鲁吉亚、带附标字母……）几乎全是单点或短连续段，670 条里有 625 条是单点。试过 stride 1/2/4/3/8 五种组合，最好也只到 1329 条，索性统一 `stride=1`：结构 `(lo, hi, delta)` 每条 12 字节，总数 1329 条 ≈ 15.9 KB，比四元组方案还省（少一列，条目数没变多）。前 10 条：

```
(97, 122, -32)    ASCII a-z → A-Z
(181, 181, 743)   µ → Μ
(224, 246, -32)   à-ö → À-Ö
(248, 254, -32)   ø-þ → Ø-Þ
(255, 255, 121)   ÿ → Ÿ
(305, 305, -232)  ı → I
(383, 383, 83)    ſ → S
(454, 454, -2)
(456, 456, -2)
(457, 457, -2)
```

16 KB 对二进制体积无压力（`static const` 表未被调用时链接器整段丢弃）。查表用二分（1329 条，最多 11 次比较），不建哈希表。

**为什么不做完整映射**：`ß → SS` 让 `to_upper` 的结果长度不确定，`to_upper` 从「同长度逐字节改」变成「两遍扫描 + 预留缓冲」。收益是 102 个罕见码点（ligature、罗马数字、`ﬁ` 之类），成本是接口复杂度上一个台阶。留到 v2，`to_upper` 的文档写明「简单映射，`ß` 保持原样」。

**大小写表放哪**：进 codegen 的 C 运行期段（与 `lx_utf8_decode` 同级），不放 `core/`。理由：1329 行 lx 数组字面量每次编译都要过 lexer/parser/sema/codegen，慢且没意义；C 侧 `static const` 数组零成本。落地方案：数据单独放 `crates/lx/src/unicode_case_tbl.c.in`，codegen 用 `include_str!` 内嵌（`const CASE_TABLES: &str`），由一次性 Python 脚本从 Python `unicodedata` 生成、结果直接提交进仓库（不在构建期跑脚本，避免构建依赖 Python 版本）。

### 4.6 决策六：grapheme cluster 做不做

**不做。** 理由：

- UAX #29 的 grapheme cluster 需要完整的 `Grapheme_Cluster_Break` 属性表（约 1400 条区间）+ 状态机，数据量是大小写表的 3 倍以上
- 实际需求集中在「数一个字符串有几个字」「按用户感知切字符」，这两件事在 emoji + 组合符场景才真正需要，而流星语言目前的字符串用途是配置、日志、文本处理，不是 UI 排版
- 做了也会被「码点 vs 字形簇」的概念区分拖进无休止的解释里

文档里明确写：「`len_chars()` / `chars()` 是**码点**级，不是字形簇级。`"é"` 可能是一个码点（U+00E9）也可能是两个（`e` + U+0301），`"👨‍👩‍👧"` 是 5 个码点。要字形簇需要第三方库。」这样用户不会误期待。

## 5. 推荐方案总览

| 项目 | 现在 | 改后 |
| --- | --- | --- |
| `char` 的 C 类型 | `char`（8 位，符号性平台相关） | `uint32_t`（32 位，值 = Unicode 码点） |
| `char` 字面量 | `'a'` → C 字符字面量；`'中'` 生成非法 C | `'a'` → `UINT32_C(97)`；`'中'` → `UINT32_C(20013)` |
| `s[i]` | `char`（有符号字节） | `u8`（无符号字节） |
| `s[lo..hi]` | 字节区间 | 字节区间（不变） |
| `s.len()` | 字节数 `usize` | 字节数 `usize`（不变） |
| `s.len_chars()` | 码点数 `usize` | 码点数 `usize`（不变） |
| `s.chars()` | `Vec<u32>` | `Vec<char>` |
| `s.to_bytes()` | `Vec<u32>` | `Vec<u8>` |
| `str::from_chars(cs)` | 不存在 | `Vec<char>` → `str`（UTF-8 编码） |
| `s.char_at(i)` | 不存在 | `Option<char>`，O(n) |
| `s.byte_at(i)` | 不存在 | `Option<u8>`，O(1) |
| `trim*` 空白集 | 4 个 ASCII | Unicode White_Space 25 个码点（11 条判定） |
| `to_upper`/`to_lower` | 仅 ASCII | 简单大小写映射 1329 条区间（`ß` 保持原样） |
| `split("")` | 整串一段 | 按码点切（对齐 Rust） |
| `trim_matches(f)` 谓词 | `fn(char): bool` | `fn(char): bool`（`char` 扩宽后自然支持非 ASCII） |
| 打印 `char` | `%c`（只输出单字节） | UTF-8 编码输出 1-4 字节 |
| `to_string(char)` | `lx_str_from_char` 拷 1 字节 | `lx_str_from_char` 做 UTF-8 编码 1-4 字节 |
| `s[i] == '\n'` 这类比较 | `char` vs `char` | `u8` vs `b'\n'`（新增字节字面量语法，见 §6.4） |

## 6. 连锁影响清单

### 6.1 codegen（`crates/lx/src/codegen.rs`）

| 位置 | 现在 | 改后 |
| --- | --- | --- |
| 第 114 行 `CTy::Char` 的 C 类型 | `"char"` | `"uint32_t"` |
| 第 443 行 类型映射 | `Some("char")` | `Some("uint32_t")` |
| 第 1478 行 mangle | `"c"` | `"c"`（不变，符号名不受宽度影响） |
| 第 14407 行 字面量 | `format!("'{}'", c_char(*c))` | `format!("UINT32_C({})", *c as u32)` |
| `c_char()` 函数 | 转义 C 字符字面量 | **删除**（不再生成字符字面量） |
| 第 2649 行 `lx_str_from_char` | 拷 1 字节 | UTF-8 编码 1-4 字节 |
| 第 2655 行 `lx_str_at` | 返回 `char` | 返回 `uint8_t` |
| 第 18598 行 格式化 | `CTy::Char => "%c"` | 走 `lx_str_from_char` + `%.*s`（`%c` 只能输出单字节） |
| 第 18459/18518 行 `to_string` | `lx_str_from_char(x)` | 不变（helper 内部改了） |
| 第 18430 行 可比较类型 | 含 `CTy::Char` | 不变 |
| `emit_key_helpers` 的 char 分支 | `(uint64_t)k` | 不变（32 位转 64 位无损） |

新增：

| 新增项 | 内容 |
| --- | --- |
| `lx_utf8_encode(uint32_t cp, char *out)` | 码点 → UTF-8 字节，返回长度 1-4；坏码点（> 0x10FFFF 或代理区）替换成 U+FFFD |
| `lx_char_upper` / `lx_char_lower` | 查 1329 条区间表（二分），返回映射后的码点（无映射返回原值） |
| 大小写区间表 | `static const lx_case_rec lx_case_upper_tbl[670]` + `lx_case_lower_tbl[659]`（`{lo, hi, delta}`），约 16 KB |
| White_Space 判定 | `lx_ws_cp(cp)` / `core_is_ws_cp(cp)`，11 个条件覆盖 25 个码点（不建表，比表还短） |

### 6.2 sema（`crates/lx/src/sema.rs`）

`Ty::Char` 逻辑类型不变，但 `as` 口径要重定：

| 写法 | 现在 | 改后 | 理由 |
| --- | --- | --- | --- |
| `char as u32` | 放行，符号扩展 | 放行，**同宽无符号，值 = 码点** | 32 位 char 转 32 位 u32 无损 |
| `char as u8` | 放行，位模式重解释 | **`LX0235` 报错** | 码点截断到字节几乎总是 bug；有了 `s[i]: u8` 后没这个需求 |
| `char as i32` | `LX0235` | 放行（同宽有符号，码点 ≤ 0x10FFFF 恒正） | 与 `u32` 一致 |
| `u32 as char` | 放行，截断到 8 位 | 放行，**运行期范围检查**：> 0x10FFFF 或落代理区 → panic（与 `s[i]` 越界同通道） | 静默截断是 P0 bug #3 |
| `u8 as char` | 放行 | 放行（0-255 恒合法） | — |

`char as u8` 改成报错是**破坏性**的，但它是 P0 bug #3 的另一面：今天 `'中' as u8` 得 45（`0x2D`），用户拿到的是一个合法但无意义的字节，没有任何提示。改成报错，用户被迫写 `(c as u32) & 0xFF` 或明确用 `s[i]`。

同时新增：`char` 与 `u8` 的**比较**要报类型不一致（`LX0211`），不能隐式混。今天 `s[i] != pat[k]` 是 char vs char，改后是 u8 vs u8，自然成立。

### 6.3 core（`core/char.lx`、`core/str.lx`）

| 文件 | 改动 |
| --- | --- |
| `core/char.lx` | 删掉 10 处 `& 0xFF`；`is_ascii()` 改成 `self < 128`；`to_ascii_upper`/`to_ascii_lower` 用 `self + 32`/`self - 32` 直接算；新增 `is_uppercase()` / `is_lowercase()` / `is_whitespace()`（走 Unicode 表）/ `to_uppercase()` / `to_lowercase()` |
| `core/str.lx` | `chars()` 返回 `Vec<char>`；`to_bytes()` 返回 `Vec<u8>`；`is_ascii()` 用 `self[i] >= 128` 直接判（`u8` 无符号）；`core_fold_byte` 收 `u8`；`core_is_ws` 收 `u8`（ASCII 部分）或 `char`（Unicode 部分）；`core_utf8_decode` 返回 `(char, i64)`；新增 `char_at` / `byte_at` / `from_chars` |
| `core/str.lx` 的 `trim*` | 现在走 `core_is_ws(self[i])`，`self[i]` 变 `u8` 后改成「先解码码点再判 Unicode 空白」——需要重写为码点级循环（`trim` 的语义本来就该是码点级） |

`trim` 改成码点级后有一个实现细节：`trim` 现在返回**视图**（`lx_str_trim*` 不分配）。码点级修剪仍然可以返回视图——只要找到首尾码点边界就行，不需要分配。所以「视图」这个优化能保住。

### 6.4 新增语法：字节字面量 `b'x'`

`s[i]` 变 `u8` 后，`core/str.lx` 里 `self[i] == '\n'` 会变成 `u8 == char`，类型不一致。三个解法：

| 解法 | 写法 | 评价 |
| --- | --- | --- |
| ✅ 新增 `b'x'` | `self[i] == b'\n'` | 与 Rust 一致，可读 |
| 用数字 | `self[i] == 10` | 可读性差 |
| 隐式 coerce | `u8 == char` 放行 | 违反「无隐式转换」原则 |

**推荐新增 `b'x'`**：lexer 在 `char_lit()` 前加一个分支，看到 `b'` 就按字节解析（只允许 0x00-0x7F 的单字节或 `\xNN` 转义），`Tok::Byte(u8)`，`ExprKind::Byte(u8)`，类型 `Ty::Int(U8)`。

按仓库规矩，新增语法要同时落 `examples/basics/byte_literal.lx` + `tests/core/byte_literal.lx`。

影响面：`core/str.lx` 里 `'\n'` 比较 1 处、`core_is_ws` 的 4 个字符常量 4 处、`core_fold_byte` 2 处（`'a'`/`'z'`/`'A'`/`'Z'` 4 个），合计约 9 处要改成 `b'x'`。

### 6.5 测试与示例

| 文件 | 改动 |
| --- | --- |
| `tests/core/str_core.lx` | `chars()` 输出从数字变字符（第 97 行附近）；`len_chars()` 不变 |
| `examples/std/string_parse.lx` | 同上 |
| `crates/lx/tests/core_std.rs` | 期望输出跟着改 |
| 新增 `tests/core/unicode_str.lx` | 覆盖：`'中' as u32` = 20013、`"中文abc".len()` = 9、`len_chars()` = 5、`chars()` 长度 5、`from_chars` 往返、`char_at`、`trim` 去全角空格、`to_upper`/`to_lower` 非 ASCII |
| 新增 `examples/std/unicode_str.lx` | 精简版，8-10 行输出 |
| 新增 `tests/core/byte_literal.lx` + `examples/basics/byte_literal.lx` | `b'x'` 语法 |
| `crates/lx/tests/` 里所有断言 `s[i]` 生成 `lx_str_at` 且返回 char 的用例 | 改断言类型 |
| `crates/lx/tests/int_widths.rs` | `char as u8` 从放行改报错，负例要加 |

### 6.6 文档

| 文件 | 改动 |
| --- | --- |
| SPEC §4.1 | `char` 行改「32 位 Unicode 标量值，落 `uint32_t`」；补 `char as u8` 报错、`u32 as char` 范围检查 |
| SPEC §6.13 | 第 9 条 `s[i]` 改「返回 `u8`」；第 4 条「长度按字节计」保留并补 `len_chars` |
| SPEC §6.17 | 第 3 条整条重写（`char` 已能装码点）；`chars()` 返回 `Vec<char>`；新增 `from_chars` / `char_at` / `byte_at` |
| SPEC §6.19.5 | 「`char` 是有符号单字节」整条重写 |
| SPEC §6.19.8 | `char` 的 ASCII 层：`& 0xFF` 样板删掉，补 `is_uppercase` 等 Unicode 方法 |
| SPEC 新增节 | §6.22 Unicode 字符串（或并入 §6.17），写清码点级 vs 字形簇级 |
| SPEC 版本头 | 新增一条版本记录 |
| 教程 05 §5.2 | 「`char` 固定 1 字节」重写 |
| 教程 05 §5.5 | 补 `len_chars()` |
| 教程 05 §5.6 | `s[i]` 返回 `u8`；补 `char_at` |
| 教程 05 §5.7 | 大小写不再「只转 ASCII」 |
| 教程 05 新增 §5.10 | Unicode 处理：码点、`chars()`、`from_chars`、字形簇的边界说明 |
| README 已知限制 #14 | 整条重写 |
| README 已知限制 #2 | 「`char` 是有符号单字节」整条删掉（已修） |
| README 字符串章节（第 323、452、453 行） | 跟着改 |
| `.agents/TASKS.md` | 条目移入已完成表，门禁基线更新 |

## 7. 数据表设计

### 7.1 Unicode White_Space（`trim` 用）

25 个码点，压成 10 条区间（实测统计）：

```c
static const uint32_t lx_ws_ranges[10][2] = {
    {9, 13},      /* \t \n \v \f \r */
    {32, 32},     /* 空格 */
    {133, 133},   /* NEL */
    {160, 160},   /* NBSP */
    {5760, 5760}, /* OGHAM SPACE MARK */
    {8192, 8202}, /* EN QUAD .. HAIR SPACE */
    {8232, 8233}, /* LINE / PARAGRAPH SEPARATOR */
    {8239, 8239}, /* NARROW NO-BREAK SPACE */
    {8287, 8287}, /* MEDIUM MATHEMATICAL SPACE */
    {12288, 12288} /* IDEOGRAPHIC SPACE（全角空格） */
};
```

数据来源 Unicode `PropList.txt` 的 `White_Space` 属性。

> **落地修正**：最终没建表，改成 11 个条件的判定函数（`lx_ws_cp` / `core_is_ws_cp`），比表更短也更好读：

```c
static int lx_ws_cp(uint32_t cp) {
  if (cp == 0x20 || (cp >= 0x09 && cp <= 0x0D)) return 1;
  if (cp == 0x85 || cp == 0xA0 || cp == 0x1680) return 1;
  if (cp >= 0x2000 && cp <= 0x200A) return 1;
  return cp == 0x2028 || cp == 0x2029 || cp == 0x202F || cp == 0x205F || cp == 0x3000;
}
```

`core/str.lx` 里的 `core_is_ws_cp` 是同一份判定的 lx 版本——`core` 的 `impl str` 会覆盖 codegen 内建，两边必须逐码点一致，由 `tests/core/unicode_str.lx` 与 `tests/shadow_std` 对拍钉住。

现有 `core_is_ws` 认的 4 个（`0x20`/`0x09`/`0x0A`/`0x0D`）都在第 1、2 条区间里，所以 `trim` 的行为**向后兼容**——只多去不掉，不会多去掉原本保留的东西。

### 7.2 简单大小写映射（`to_upper`/`to_lower` 用）

1329 条 `(lo, hi, delta)` 连续区间，约 16 KB（实测压缩结果见 §4.5；初版估的 `(lo, hi, delta, stride)` 四元组 380 条被实测推翻，统一 `stride=1` 后反而更省）。

查表算法：

```c
static uint32_t lx_case_map(uint32_t cp, const lx_case_rec *tab, int n) {
  int lo = 0, hi = n - 1;
  while (lo <= hi) {
    int mid = lo + (hi - lo) / 2;
    if (cp < tab[mid].lo) { hi = mid - 1; continue; }
    if (cp > tab[mid].hi) { lo = mid + 1; continue; }
    return (uint32_t)((int32_t)cp + tab[mid].delta);
  }
  return cp;  /* 无映射 */
}
```

没有 `stride` 列：统一 `stride=1` 后，`U+0100`–`U+017F` 的交替映射退化成「一条区间只覆盖一个码点」，条目变多但结构简单一半，总字节数反而更少。

数据来源 Python `unicodedata` 的 `str.upper()` / `str.lower()` 逐码点扫（只取结果长度为 1 的映射，等价于 UnicodeData.txt 的 `simple_uppercase_mapping` / `simple_lowercase_mapping` 字段）。生成脚本一次性执行，产物 `crates/lx/src/unicode_case_tbl.c.in` 提交进仓库（不要求构建时跑 Python，也不在构建期重新生成）。

## 8. 兼容性破坏清单

按「会不会让现有代码编不过」分类。

### 会编不过

| 写法 | 现在 | 改后 | 迁移 |
| --- | --- | --- | --- |
| `let c: char = s[0]` | 编译通过 | `LX0211`（`u8` vs `char`） | 改 `let b: u8 = s[0]`，或 `let c = s.char_at(0)` |
| `s[i] == '\n'` | 通过 | `LX0211` | 改 `s[i] == b'\n'` |
| `'a' as u8` | 97 | `LX0235` | 改 `b'a'` |
| `let v: Vec<u32> = s.chars()` | 通过 | `LX0211` | 改 `Vec<char>` |
| `let v: Vec<u32> = s.to_bytes()` | 通过 | `LX0211` | 改 `Vec<u8>` |
| `println(s.chars()[0])` | 打 `20013` | 打 `中` | 语义改进，改期望值 |
| `trim_matches(f)` 的 `f` 里对 `char` 做 `& 0xFF` | 通过 | 通过（但多余） | 删掉 `& 0xFF` |

仓库内自查结果：`core/` 里 `s[i]` 单下标约 12 处（全在 `core/str.lx`）、`& 0xFF` 17 处、`chars()` 在 2 个测试/示例里。**影响面可控，不是几百处**。

### 会静默变值（更危险，要重点查）

| 写法 | 现在 | 改后 |
| --- | --- | --- |
| `200u32 as char` | 4294967240（截断+符号扩展） | 运行期 panic（> 0x10FFFF） |
| `s[i] as u32`（非 ASCII 字节） | 4294967268（符号扩展） | 语法上不再成立（`s[i]` 是 `u8`） |
| `u32 as char` 然后比较 | 截断后的值 | 范围检查后 panic 或正确值 |

`200u32 as char` 从「静默错误值」变「panic」是行为变化，但静默错误值本来就是 bug。这是**修 bug 而不是破坏兼容**。

### 不破坏

- `str` 的 `==`/`<`/`>` 比较：UTF-8 的字节序**等于**码点序（首字节的高位标记编码了长度，续字节都在 0x80-0xBF），所以 `lx_str_cmp` 的 `memcmp` 不用改。这个结论对合法 UTF-8 成立，坏字节序列不一致——但坏字节本来就没有「正确顺序」可言
- `s.len()`、`s.is_empty()`、`s[lo..hi]`、`split(sep)`、`lines()`、`starts_with`/`ends_with`/`contains`/`index_of`/`count`/`replace`/`repeat`：全部按字节子串匹配，UTF-8 不会切在字符中间（分隔符本身是完整字节序列），所以**都不需要改**
- `Map<char, V>` / `Set<char>`：`char` 逻辑类型不变，mangle 不变，只是 C 类型从 8 位变 32 位

## 9. 分期落地

四期，每期独立可交付、独立可测、独立可合。

### P0 · 修硬 bug（不涉及类型变更，可立即做）

1. `'中'` 等非 ASCII 字符字面量报 `LX0304`（"字符字面量超出 `char` 范围（0x00-0x7F）"），不再生成非法 C
2. `u32 as char` 加运行期范围检查（> 0x7F 时 panic，因为 P0 阶段 `char` 还是 8 位）
3. 文档补一句「`char` 是单字节，非 ASCII 请用 `str` 或 `chars()`」

**P0 是纯 bug 修复，不破坏任何现有代码。** 建议先做这一期，让 `'中'` 从「clang 报错」变成「流星语言报错」。

### P1 · 扩宽 `char` 到 32 位（主菜，破坏性）

1. `CTy::Char` 的 C 类型改 `uint32_t`，字面量生成改 `UINT32_C(n)`，删 `c_char()`
2. `lx_str_from_char` 改成 UTF-8 编码器；`lx_str_at` 返回 `uint8_t`
3. `println(char)` 走 UTF-8 输出
4. `s[i]` 改返回 `u8`；新增 `b'x'` 字节字面量
5. `as` 口径重定（§6.2）
6. `chars()` → `Vec<char>`、`to_bytes()` → `Vec<u8>`
7. 新增 `str::from_chars(Vec<char>)`、`char_at`、`byte_at`
8. core 里 17 处 `& 0xFF` 删掉
9. 测试与文档跟着改

**P1 是这一整份设计的主体。** 做完之后 `char` 名副其实、`'中'` 合法、码点能往返。

### P2 · Unicode 语义

1. `trim*` / `split_whitespace` 空白集扩到 Unicode White_Space（落地为 11 条判定的 `lx_ws_cp` / `core_is_ws_cp`，见 §7.1）
2. `to_upper`/`to_lower` 简单大小写映射（落地为 1329 条 `(lo, hi, delta)` 连续区间 ≈ 16 KB，见 §4.5 / §7.2）
3. `char` 新增 `is_uppercase`/`is_lowercase`/`is_whitespace`/`to_uppercase`/`to_lowercase`
4. `split("")` 改成按码点切（首尾各补一个空段，对齐 Rust）
5. `trim_matches` 族谓词回到 `fn(char): bool`、按码点跳（P1 期间一度误改成 `fn(u8)`，已纠正）

**P2 依赖 P1**（没有 32 位 `char` 就装不下码点）。

### P3 · 明确不做（写进文档划界）

- grapheme cluster（字形簇）——见 §4.6
- 完整大小写映射（`ß → SS`）——见 §4.5
- NFC/NFD 规范化
- 码点下标 `s[i]`（`char_at` 已经给了，不隐式加速）
- Unicode 排序规则（collation）
- `to_bytes()` 之外的字节可变访问（`str` 不可变）

## 10. 明确不做的事

除了 P3 那一组，还有两条设计上的「不做」值得单独说：

1. **不做 `str` 的内部索引缓存**。给 `str` 挂一个「码点偏移表」能让 `char_at` 变 O(log n)，但会让 `str` 从 16 字节变 24 字节，且所有切片操作都要维护表——不值得。`char_at` 就是 O(n)，文档写清。

2. **不做隐式 UTF-8 边界对齐**。`s[lo..hi]` 切在多字节字符中间时，今天的行为是「给出半个字符的视图」，不 panic。这个行为**保留**——因为 `str` 切片本来就是字节视图，panic 会让「按字节扫描」的合法用法（`core_utf8_decode` 自己就在做）没法写。用户要安全就用 `char_at`。

## 11. 拍板记录

**结论：四项全按推荐执行（P0+P1+P2 全做，排 v1）。** 下面保留当初的提问原文，作为决策依据。

四个需要主人决定的，按影响大小排：

**Q1. 是否采纳 P1 的破坏性改动？**
即「`char` 扩到 32 位 + `s[i]` 改返回 `u8`」。这是整份设计的地基，也是最疼的一刀。替代方案是只做 P0 + P2 的 ASCII 部分（`char` 保持 8 位，`trim`/大小写仍只覆盖 ASCII），成本低但 Unicode 支持永远残缺。

**Q2. Unicode 排进 v1 还是 v1.5？**
TASKS.md §75 行那个问题。排 v1 意味着 P0-P2 全做；排 v1.5 意味着只做 P0（修 bug）+ 把 §3 的问题写进文档划界。

**Q3. `char as u8` 改成报错，接受吗？**
这是 P1 里最容易被现有代码撞到的一条（core 里 `& 0xFF` 那 17 处全依赖它）。改成报错换来的是「码点截断到字节」这类 bug 在编译期就被拦。

> 已采纳：`char as u8` / `char as i8` / `char as i32` 一律报 `LX0235`；`char as u32`、`u32 as char`、`u8 as char` 放行。

**Q4. 是否新增 `b'x'` 字节字面量语法？**
不新增的话，`s[i] == 10` 这种写法会散落在 core 里。新增的话，要多维护一个语法（lexer/parser/ast/codegen/fmt/lint/docgen 六处）。

> 已采纳：新增 `b'x'`（类型 `u8`），lexer/parser/ast/sema/codegen/fmt/docgen 六处都落了；`b'\u{FF}'` 也支持。

拍板后按 §9 的顺序推进，每期独立提 PR。
