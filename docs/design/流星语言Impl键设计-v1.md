# 流星语言 Impl 键设计 v1

> 看板条目：P3「泛型结构体具体实例化的 impl 方法键撞车」
> 状态：**设计定案（12-16）**，实施分四步（见 §8）；本稿只定口径，不含代码改动。
> 前置：12-15 试改失败（`35be5e9`）已全量回退——当时只给 sema 键加实参指纹、给 codegen
> `impl_target_parts` 加指纹分支，没处理 core 的 open-args 写法与 `generic_methods` 的裸名
> 注册，`impl Map<K, V>` 的注册链当场断裂（`LX0250`）。本稿先把口径钉死再动代码。
> 下文行号基于 `5767a27`，以函数名为准。

## 1. 为什么需要这份稿

`impl Pair<i32>` 与 `impl Pair<f64>` 写同名方法，修复前在 **sema 报 `LX0231`**。
12-16 实测三种形态全撞：固有 impl、trait impl、内建容器 impl。下面是修复前的
撞车示例（历史记录，`no-run` 跳过校验）：

```lx no-run
struct Pair<T> { a: T, b: T }

impl Pair<i32> {
    fn tag(&self): i64 { return 1 }
}

impl Pair<f64> {
    fn tag(&self): i64 { return 2 }
}

fn main() {
    let p = Pair { a: 1, b: 2 }
    println(p.tag())
}
```

```
error[LX0231]: 类型 `Pair` 上方法 `tag` 重复定义
```

修复后（§4 三态键 + §5 两次查表）同一段程序按接收者实例分派（步骤 3 codegen
分家完成后去掉 `no-run` 转为输出校验）：

```lx no-run
struct Pair<T> { a: T, b: T }

impl Pair<i32> {
    fn tag(&self): i64 { return 1 }
}

impl Pair<f64> {
    fn tag(&self): i64 { return 2 }
}

fn main() {
    let p = Pair { a: 1, b: 2 }
    let q = Pair { a: 1.5, b: 2.5 }
    println(p.tag())  // 输出 1
    println(q.tag())  // 输出 2
}
```

根因一句话：`type_key(&Ty::Named { name, .. })` 只取 `name`、把 `args` 扔了
（`sema.rs:9516`）。两个具体实例于是压成同一个键 `Pair`。

但**根因不止一处**：即使 sema 放行，codegen 的 `generic_methods` 也是裸名键，
后一个具体 impl 会静默覆盖前一个的方法体，而 C 符号却按单态化名分成
`Pair__i32_tag` / `Pair__f64_tag` 两份——两份符号会拿到同一份（后写的）方法体。
所以这份稿的统一范围必须覆盖 sema 表、codegen 表、符号三层。

## 2. 现状盘点（四套口径）

| 层 | 表 / 产物 | 键的形态 | 构造点 | 关键事实 |
| --- | --- | --- | --- | --- |
| sema | `methods`（`MethodInfo`） | **裸名** `Pair` / `Vec` / `str` | `type_key(&Ty)`，`sema.rs:9516` | `Ty::Named{name,..}` 丢 `args`；注册 `:1319`、查表 `:6993`/`:7792`、内建查表 `:6547` |
| sema | `trait_impls` | 同上 | `sema.rs:1330` | 与 `methods` 共用同一个 `key`，撞键时 trait 实现表也跟着压 |
| codegen | `generic_methods` | **裸 base** `Pair` / `Vec` | `codegen.rs:1996-2005` | **所有带实参的 impl 目标一律进这里并 `continue`**，键 `(path.last(), method)`；`impl Pair<i32>` 与 `impl<T> Pair<T>` 同格 |
| codegen | `methods`（`MethodSig`） | **单态化名** `Pair__i32` | `instantiate_method_cty`，`codegen.rs:8603` | 调用点按需注入（不是注册期统一建）；`instantiate_generic_method:8450` 先查 `inst_base` 再按 base 取方法体 |
| C | 函数符号 | `Pair__i32_tag` / `lx_impl_str_tag` | `gen_method`，`codegen.rs:7486` | `{sym}_{method}`，`sym` 已是单态化名或 `lx_impl_*`——**符号层已经分家，不用改** |

一句话总结：**符号层是对的，表键层是错的**。所有工作都收敛在让两张表用上符号层
已经在用的那个名字。

### 2.1 单态化名是怎么来的

`cty_of(Pair<i32>)` → `instantiate_struct("Pair", [I64])`（`codegen.rs:8347`）算出

```text
cname = sanitize("Pair") + "__" + mangle_ty(I64)
      = "Pair__i64"
```

同时登记 `inst_args[cname] = [I64]`、`inst_base[cname] = "Pair"`。
调用点 `instantiate_generic_method(cname, name)` 用 `base = inst_base[cname]` 查裸名
`generic_methods`，再用 `prefix = cname` 生成符号 `Pair__i64_tag`（`codegen.rs:8483-8486`）。

**`cname` 就是我们要的指纹键**——它已经存在、已经唯一、已经和符号同源，不需要发明第二套名字。

### 2.2 为什么 12-15 的试改会断

试改让 `impl_target_parts` 对带实参目标返回指纹，但注册循环 `:1996-2005` 在
`args` 非空时**先 `continue`**，根本走不到 `impl_target_parts`。而 core 的
`impl Map<K, V>` 目标实参是**参数** `K`/`V`，`cty_of(K)` 返回 `None`：
指纹分支要求实参全可解析，于是返回 `None` → `LX0251`；放宽后又因为参数类型
`fn mut(K, V)` 落不了 C 类型 → `LX0250`。

教训：**「带实参」≠「具体实例」**。core 同时用两种写法，必须按「实参是不是类型参数」分流。

## 3. 设计目标与非目标

**目标**

1. `impl Pair<i32>` 与 `impl Pair<f64>` 的同名方法共存，`p.tag()` 按接收者实例分派到各自方法体。
2. trait impl 同样成立（`impl Tag for Pair<i32>` / `impl Tag for Pair<f64>`），trait 默认方法回落也按实例走。
3. core 现有四种 impl 写法零回归，尤其 `impl Vec<str> { fn join }` 继续输出 `a,b`。
4. 用户 `impl Vec<str>` 覆盖 core 的 `impl Vec<str>` 仍然生效（`from_core` 覆盖通道不变）。

**非目标**

- 不做 Rust 式 specialization 的「泛型 impl 与具体 impl 重叠」检查；本稿允许具体实例
  与泛型声明同名共存，调用时具体优先（§5.2）。
- 不改 C 符号命名规则，不改单态化 typedef 命名。
- 不重写 trait solver 与 `dyn Trait`（SPEC D-05 明确 v0 不做）。

## 4. 统一口径：三态键

### 4.1 判据

| 态 | 键形态 | 判据（impl 目标） | 例子 |
| --- | --- | --- | --- |
| 内建 | `str` / `i32` / … | 目标无实参，且是 `builtin_impl_cty` 覆盖的内建类型 | `impl str`、`impl i32` |
| 裸名 | `Pair` / `Vec` | 目标无实参；**或**实参里出现类型参数（裸名单段路径） | `impl Holder`、`impl<T> Pair<T>`、`impl Vec<T>`、`impl Map<K, V>` |
| 指纹 | `Pair__i64` / `Vec__s` | 目标实参非空且**全部可解析成具体 CTy**（无类型参数） | `impl Pair<i32>`、`impl Vec<str>` |

判据的实现口径：sema 用 `Ty::Param` 判定「实参是参数」；codegen 用 `cty_of(a).is_none()`
判定。两边必须给出同样的三态归类，交叉测试见 §8.2。

### 4.2 指纹算法

```text
fingerprint(base, args) = sanitize(base) + "__" + args.map(mangle_ty).join("__")
```

与 `instantiate_struct` 的 `cname`（§2.1）**逐字相同**。因此：

- sema 侧需要 `impl_key(&Ty)`：具体实例走 `ty_mangle` 拼指纹，其余走 `type_key` 裸名。
- codegen 侧直接复用已有的 `inst_args` / `cname`，**不需要再算一次**。
- `ty_mangle` 必须逐项对齐 `codegen::mangle_ty`（`codegen.rs:1476`）：

| Ty / CTy | mangle | Ty / CTy | mangle |
| --- | --- | --- | --- |
| `i8`/`i16`/`i32`/`i64`/`u8`/`u16`/`u32`/`u64` | 同名 | `isize` / `usize` | `i64` / `usize` |
| `f64` | `f64` | `bool` / `char` / `str` / `unit` | `b` / `c` / `s` / `u` |
| `Named(n)` | `T` + `sanitize(n)` | `Vec(e)` / `Map(k,v)` | `vc{e}` / `mp{k}_{v}` |

- **模块前缀**：sema 用 `Ty::Named.name`（解析后的内部名）；codegen 的注册循环现在取
  `path.last()`（源码名），改后统一走 `qualified_type_name(path)`（`codegen.rs:2163` 附近），
  与 sema 同源。core 类型的 `core::Map` 等内部名由此自然带进指纹。

### 4.3 内建类型不变

内建目标无实参，`impl_key` 天然落裸名态；符号加 `lx_impl_` 前缀的现行规则不动。
`impl str { fn chars }` 覆盖内建 `chars` 的路径（`sema.rs:6547`）不受影响。

## 5. 查表规则：先具体后泛型

### 5.1 sema

```text
// 注册：impl 目标算一次 impl_key，methods / trait_impls / 默认方法回落共用
key = impl_key(target, impl_block_generics(b))

// 查表：接收者先查指纹，未命中回落裸名
fp   = impl_key(deref)          // Pair<i32> → Pair__i64
bare = type_key(deref)          // Pair<i32> → Pair
m = methods[(fp, name)] or methods[(bare, name)] or LX0220
```

`user_method` 的签名实例化（`sema.rs:7831`）保持不变：具体实例 impl 的
`target_generics` 为空，`substitute` 不会误改签名；泛型 impl 仍按接收者实参替换。

### 5.2 codegen

```text
// ty = 单态化名 Pair__i64，base = inst_base[ty] = Pair
f = generic_methods[(ty, method)]        // 具体实例的方法体
  ?? generic_methods[(base, method)]     // 泛型声明 / open-args 的方法体
```

`instantiate_generic_method`（`codegen.rs:8483`）现在是「先 `inst_base` 再查一次」，
改成两次查表即可。`instantiate_container_method`（`:8687`）对 `Vec`/`Map`/`Set`
同理：`CTy::Vec(e)` 的 `e` 已具体，先查 `Vec__{mangle(e)}` 再回落 `Vec`。

**语义结论**：具体 impl 优先于泛型 impl；两者同名不报重复，也不做 specialization
一致性校验（非目标）。这是有意的——`core` 的 `impl Vec<str>` 就是在泛型
`impl<T> Vec<T>` 旁边加专属方法。

### 5.3 覆盖判定

`sema.rs:1377-1385` 的「用户 impl 覆盖 core 预置方法」判定从裸名键换成 `impl_key`：

- 用户 `impl Vec<str> { fn join }` 与 core `impl Vec<str> { fn join }` 同为 `Vec__s`，覆盖仍生效；
- 用户 `impl Vec<i32>` 与 core `impl Vec<T>` 不同键，互不覆盖，具体优先。

## 6. 各层改造点

| # | 层 | 位置 | 改动 |
| --- | --- | --- | --- |
| 1 | sema | `type_key` `:9516` 旁新增 `impl_key` / `ty_mangle` | 按 §4.1 判据分三态；保留 `type_key` 给 drop 分析（`:9790`）与裸名回落用，**不要原地改它**——drop 是按类型名不分实例的 |
| 2 | sema | impl 注册 `:1319`、`:1330`、`:1397`、`:1458` | 四处统一改用 `impl_key` 的结果（`methods` / `trait_impls` / 方法 / trait 默认方法） |
| 3 | sema | 查表 `:6993`、`:7792`、`:6547` | 按 §5.1 做「指纹优先、裸名回落」；`LX0220` 文案里报接收者渲染形式而非内部键 |
| 4 | codegen | 注册循环 `:1996-2005` | `args` 非空时不再一律 `continue`：具体实例走 `generic_methods[(fp, method)]`（`gens` 置空），泛型 / open-args 维持裸名；`fp` 用 `qualified_type_name` + `mangle_ty` |
| 5 | codegen | `impl_target_parts` `:7435` | 对具体实例返回指纹键 / 符号（注册期会走到，用于 `methods` 签名与 trait fallback）；泛型目标保持裸名 |
| 6 | codegen | `instantiate_generic_method` `:8483`、`instantiate_container_method` `:8707` | 两次查表（§5.2）；`Set<T>` 的 `is_set` 判定（`:8697`）保持裸名查表 |
| 7 | codegen | `fallback_methods` `:2146`/`:5306` | trait 默认方法的键随 `impl_target_parts` 的指纹口径走，函数体生成点 `:5306` 不变 |
| 8 | 诊断 | `LX0231` / `LX0220` | 文案带上实参（`Pair<i32>` 而非 `Pair`），否则用户看不出撞的是哪个实例 |

**不需要改**：`gen_method` 的符号拼接、单态化 typedef、`instantiate_struct`、
`impl_target_generics` 不改（但见 §7.2 的约束）。

## 7. core 兼容性专项

### 7.1 四种写法归类

| core 写法 | 实参 | 归类 | 键 |
| --- | --- | --- | --- |
| `impl Vec<T>`（`core/vec.lx:22`） | `T` | 裸名（open-args） | `Vec` |
| `impl<T: Ord> Vec<T>`（`:592`） | `T` | 裸名 | `Vec` |
| `impl Vec<str>`（`:686`，`fn join`） | `str` | **指纹** | `Vec__s` |
| `impl<T> Vec<T>`（`:707`） | `T` | 裸名 | `Vec` |
| `impl Map<K, V>`（`core/map.lx:28`） | `K`/`V` | 裸名（open-args） | `Map` |
| `impl<K: Ord, V> Map<K, V>`（`:96`） | `K`/`V` | 裸名 | `Map` |

**其中 `impl Vec<str>` 是全仓唯一的现役具体实例 impl**，是本次改动最主要的回归锚点：
`v.join(",")` 今天输出 `a,b`，改后必须逐字不变。

### 7.2 两个已知的坑

1. **`impl_target_generics` 会把具体类型名当参数**（`codegen.rs:1045`）：它只认「单段路径」
   就捞成泛型名，于是 `impl Pair<i32>` 得到 `gens = ["i32"]`。当前无害（方法体没有叫
   `i32` 的类型参数），但**具体实例分支必须把 `gens` 强制置空**，否则 `substitute`
   的 map 会把实参名当参数名，未来方法体里出现同名类型时静默错替。
2. **`isize` 与 `i64` 同 mangle**（`mangle_ty(Isize) = "i64"`）：`Pair<isize>` 与
   `Pair<i64>` 的 typedef 今天就已经合并成 `Pair__i64`。这是既有同型口径，不是本稿引入的
   新 bug；指纹键沿用同一结果即可，不要为它单独开分支。

## 8. 落地步骤与验收

### 8.1 分四步实施（每步一个提交、各自跑绿门禁）

1. **地基**：sema 加 `impl_key` / `ty_mangle` + 判据单测；codegen 抽出
   `sanitize(qualified_type_name(base)) + mangle_ty(args)` 的共用构造函数。此步不改行为。
2. **sema 放行**：注册与查表改三态键；修 `LX0231` / `LX0220` 文案。
3. **codegen 分家**：注册循环分流、两次查表、`fallback_methods` 跟随。
4. **文档与收口**：教程 `12.traits.md` 补「具体实例 impl」小节；examples + tests 落地；
   看板归档。

### 8.2 测试锚点（新增，与代码同笔提交）

| 用例 | 断言 |
| --- | --- |
| `tests/core/impl_inst_key.lx` | `impl Pair<i32>::tag` 返回 1、`impl Pair<f64>::tag` 返回 2，同程序共存 |
| `tests/core/impl_inst_trait.lx` | `impl Tag for Pair<i32>` / `Pair<f64>` 同名方法 + trait 默认方法回落按实例走 |
| `tests/core/impl_inst_container.lx` | `impl Vec<i32>::tag` 与 `impl Vec<f64>::tag` 共存；`Vec<str>::join` 仍输出 `a,b` |
| 负向 | 同一实例两次 `impl Pair<i32> { fn tag }` 仍报 `LX0231`，文案含 `Pair<i32>` |
| 混合 | `impl Pair<i32>` + `impl<T> Pair<T>` 不同名方法共存（现状已通过，防回归） |
| 覆盖 | 用户 `impl Vec<str> { fn join }` 覆盖 core 同名方法（防 `from_core` 通道回退） |

### 8.3 门禁清单（每步都跑）

```sh
cargo test -p lx
./target/debug/lx check docs/tutorial/*.md docs/design/*.md --verify-output
./target/debug/lx reference --check
./target/debug/lx fmt --check core/*.lx examples/*.lx tests/core/*.lx
cargo fmt --check
```

其中 `docs verify` 会跑本稿的代码块——§1 的撞车示例在步骤 2（sema 放行）之后就不再失败，
已翻成 `lx no-run`（保留为历史记录、不参与校验），并补了修复后可运行的 `lx` 块（输出 1 / 2）。

## 9. 风险与未决

- **表键同源是硬约束**：sema 的 `impl_key` 与 codegen 的 `fp` 必须逐字一致。两边是独立
  遍历，没有共享 table；§8.2 的正负用例就是唯一防线，不能只测一边。
- **具体优先 = 无检查的 specialization**：`impl Vec<str>::join` 与未来某个
  `impl<T> Vec<T>::join` 会静默选前者。v1 接受，若要加一致性检查另立 P3。
- **`LX0231` 文案变更**：现有负向测试可能断言旧文案（裸名），步骤 2 需同步更新并跑全量。
- **模块前缀**：`core::Map` 等内部名在 sema 与 codegen 里的解析时机不同；步骤 1 先用
  `lx build --emit-c` 对 core 全量 diff 一遍符号，确认无改名再进步骤 2。
