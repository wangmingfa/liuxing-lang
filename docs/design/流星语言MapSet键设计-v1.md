# 流星语言 Map/Set 键设计 v1

> 看板条目：P2「`Map`/`Set` 键只支持整数/`char`/`bool`/`str`，结构体当键要 `impl Hash` + `impl Eq`」
> 状态：**设计定案（12-15）**，实施分四步（见 §10）；步骤 1、2、3 已落地，步骤 4（文档收口）已落地（12-15）

## 1. 为什么需要这份稿

结构体当键今天**在语义层放行、在 C 生成才炸**。实测（12-15）：

```lx should-fail
struct Point { x: i32, y: i32 }

fn main() {
    let mut m: Map<Point, i32> = Map::new()
    m.insert(Point { x: 1, y: 2 }, 10)
    println(m.get_or(Point { x: 1, y: 2 }, 0))
}
```

`lx check` 说「词法、语法与语义检查通过」，`lx build` 却在 cc 阶段炸：

```
error: operand of type 'Point' (aka 'struct Point') where arithmetic or pointer type is required
  uint64_t x = (uint64_t)(k);
error: invalid operands to binary expression ('Point' and 'Point')
  static int lx_eq_TPoint(Point a, Point b) { return a == b; }
```

两条都在 `crates/lx/src/codegen.rs` 的 `emit_key_helpers`：它给每个键类型生成
`lx_hash_<K>` / `lx_eq_<K>`，模板只覆盖整数 / `bool` / `char` / `str`。

这份稿把三件事定死：**键的相等从哪来**、**键的哈希从哪来**、**不合格的键怎么拦**。

## 2. 现状盘点（地基）

### 2.1 Map 的运行时结构

`codegen.rs` 的 `emit_map_runtime` 给每个 `(K,V)` 实例生成一份 C：

- **开放寻址 + 线性探测**：`__N___slot` 从 `hash(k) & (cap-1)` 起往后找，撞到空槽（state 0）即止；
  删除留墓碑（state 2），插入可复用墓碑。
- **负载 0.75 触发翻倍**：`__N___grow` 重新哈希全部键。
- **插入序账本** `ord`：按插入顺序记一份键，析构按逆插入序进行。

### 2.2 每个键类型两份 helper

`emit_key_helpers`（按 mangle 去重）：

| 键类型 | `lx_hash_<K>` | `lx_eq_<K>` |
| --- | --- | --- |
| 整数 / `bool` / `char` | `(uint64_t)k` 再做一次 xorshift 混合 | `a == b` |
| 浮点 | 同上（**C 转换截断取整数部分**，见 §12-3） | `a == b` |
| `str` | FNV-1a 逐字节 | `lx_str_eq(a, b)` |

**哈希碰撞不是问题**：开放寻址本来就按「哈希定桶、线性探测找空位」处理，两个不同键
撞同一桶时照常共存。真正的问题是**没有哈希可算**——结构体没法 `(uint64_t)k`。

### 2.3 相等：现成的 `Eq`

`==` 对结构体**已经要求 `Eq`**：

```
error[LX0244]: Point 没有实现 Eq，不能直接用 `==` 比较
```

`Eq` 的形状是 `fn eq(&self, other: &T): bool`（`#[derive(Eq)]` 生成的就是它），
codegen 比较具名类型时调 `{T}_eq(a, b)`。**所以键的相等不需要新机制，复用 `T_eq` 即可。**

### 2.4 复制类别：`copy struct`

SPEC §4.3 的复制类别：整数 / 浮点 / `bool` / `char` / `str` / 切片 / 不可变借用 /
元素可复制的数组与元组 / `copy struct` / `copy enum` 是 Copy 或 Share，其余是 Move。

键**按值**存进表（`keys[]`），插入序账本 `ord` 里**再存一份**（memcpy）。
若键类型带 `drop()`，两份副本各自析构 → 双重释放。所以键类型要 **Copy**。

### 2.5 GC

Map 的键表 / 值表 / 状态表是托管对象，`lx_gc_scan` 逐字保守扫描 payload。
结构体键里的 `str` 指针能被扫到 ✓——与 `Vec<struct>` 同款，不按类型精扫。

### 2.6 Set 就是 Map

`Set<T>` 是 `Map<T, bool>`（codegen 的 `is_set` 判定），共用同一套运行时。
所以键的规则一套就够。

## 3. 键的资格：Copy + Eq + Hash

结构体 / 枚举当键要同时满足三条：

| 条件 | 依托 | 检查点 |
| --- | --- | --- |
| **Copy**（无析构语义） | `copy struct` / `copy enum` | sema：`Class::is_copy()` |
| **Eq**（相等语义） | `impl Eq for T { fn eq(&self, other: &T): bool }` 或 `#[derive(Eq)]` | sema：`trait_impls` |
| **Hash**（哈希） | `impl Hash for T { fn hash(&self, seed: u64): u64 }`（§4） | sema：`trait_impls` |

**为什么 Hash 是必需的而不是可选**：可选的话，没实现 Hash 的键类型只能退化线性扫描，
用户会拿到一个「能跑但 O(n)」的表，且没有任何提示；必需的话，能力边界是显式的，
`#[derive(Hash)]`（§6）又把手写成本降到零。

**v1 类型边界**：三条资格套在具名 `struct` / `enum` 的**具体实例**上（原 v1 草案只支持非泛型类型，现已扩展）。
- **泛型** `struct` / `enum` 的具体实例可作键（如 `Pair<i32>`）：`copy` 声明可写 `copy struct Pair<T>`，但具体类型实参须逐个可复制；手写 `impl<T: Eq> Eq for Pair<T>` / `#[derive(Eq, Hash)]` 均可，类型实参不满足 impl 界限时报 `LX0313`；尚未具体化的 `Pair<T>` 不作键；
- **元组结构体**支持 `#[derive(Eq, Hash)]` 与位置构造 `Pair(a, b)`（字段 C 侧映射 `f0`/`f1`），手写 `impl Eq` + `impl Hash` 也可作键；
- 不可变借用、切片、元组不作键（§11）。

## 4. 哈希：`impl Hash` 的形状

### 4.1 方法形状

```
impl Hash for Point {
    fn hash(&self, seed: u64): u64 {
        seed
    }
}
```

- **带 seed**：结构体的哈希要混进各字段的哈希，用户得能把 seed 往下传；
  不带 seed 的话用户没法复用别的类型的哈希，只能各写各的。
- **返回 u64**：与运行时的 `uint64_t` 对齐，`lx_hash_<K>` 直接返回它。

### 4.2 标量与 str 的哈希从哪来

用户要混字段哈希，得能拿到标量的哈希。所以给标量类型加**内建** `hash` 方法
（SPEC §6.19 的内建方法表；`str` 另有内容哈希）：

```
impl Point {
    fn hash(&self, seed: u64): u64 {
        self.x.hash(seed) ^ self.y.hash(seed)
    }
}
```

内建标量的 `hash` 与 `lx_hash_<K>` 用同一套混合（xorshift + FNV 变体），
保证「同一份值算出的哈希一致」。

### 4.3 契约

**相等的键必须哈希相同**。编译器**无法**验证这一点（用户实现自由），所以它是契约，
不是检查项：

- 违反的后果：两个相等的键散到不同的桶 → `get` 找不到已插入的键（表「坏掉」但不崩）；
- 处置：写进 SPEC 与教程的「已知限制」；v1 不做运行期一致性检测（见 §11）。

## 5. 冲突怎么检测

三类「冲突」，处置各不相同：

| 冲突 | 是什么 | 处置 |
| --- | --- | --- |
| **哈希碰撞** | 不同键算出同一哈希 | 开放寻址 + 线性探测天然处理 ✓ 无需检测 |
| **契约违反** | 相等的键哈希不同 | 编译器无法验证 → 文档 + 已知限制（v1 不做运行期一致性检测） |
| **编译期撞名** | 同一类型两个 `impl Hash`；`#[derive(Hash)]` 与手写 `impl Hash` 并存 | 沿用既有的 impl 重复定义检查（LX0231） |

## 6. `#[derive(Hash)]`

照 `#[derive(Eq)]` 的路子，在声明期展开成等价 impl：

```
#[derive(Eq, Hash)]
struct Point { x: i32, y: i32 }
```

生成的 impl 按字段顺序**链式混合**：

```
impl Hash for Point {
    fn hash(&self, seed: u64): u64 {
        self.y.hash(self.x.hash(seed))
    }
}
```

- **链式而不是异或**：异或会把两个相等的字段抵消（`x == y` 时哈希塌成 0），
  链式还保住了字段顺序。
- **枚举**：变体序号混进 seed（`seed ^ 变体序号`），载荷再按声明顺序链式混合——
  序号保证不同变体的 seed 不同，否则 `E::A` 与 `E::B` 可能撞成同一个哈希。
- **零字段**：哈希就是 seed 本身。

字段限制照 `derive(Eq)` 的口径（标量 / `str` / 已实现 `Hash` 的具名类型），
不合规的字段报 `LX0315`；泛型字段允许派生（impl 自动并入 `T: Hash` 界限），泛型与元组结构体已支持 `Hash` 派生（`Display`/`Ord`/`Json`/`Hot` 仍报 `LX0311`）；
与手写 `impl Hash` 并存按重复定义报 LX0231。

## 7. 析构与所有权

- 键按值存进 `keys[]`，`ord` 账本再存一份 → 键类型必须 Copy（§3）。
- Copy 类型没有析构语义，两份副本都安全。
- 键里的 `str` 字段是托管视图（`str` 本身是 Copy/Share），拷贝视图不拷贝缓冲 ✓。

## 8. Set

`Set<T>` = `Map<T, bool>`，同一套键规则 ✓。不需要额外设计。

## 9. 诊断码

| 码 | 级别 | 含义 |
| --- | --- | --- |
| `LX0313` | error | `Map`/`Set` 的键类型不合格（缺 Copy / Eq / Hash，或不是标量） |
| `LX0314` | error | 键类型的 `hash` 方法签名不对（要 `fn hash(&self, seed: u64): u64`） |

（`LX0312` 已被「`catch` 绑定遮蔽拆码」占用，见 SPEC v0.62。）

## 10. 实施顺序与验收

每步独立提交、独立过门禁（`cargo test -p lx`、`lx check docs/**/*.md --verify-output`、
`lx reference --check`、双 fmt），合 main 后看 CI 七 job。

1. **语义层拦住**（把漏到 cc 的洞堵上，12-15 已落地）：键类型限整数 / `char` / `bool` /
   `str`（浮点仍可用，见 §12-3），其它类型报 `LX0313`。验收：结构体键在 `lx check` 阶段
   报 `LX0313`，不再产出非法 C；现有标量键用法不受影响。
2. **`impl Hash` 落地**（12-15 已落地）：内建标量 `hash` 方法 + codegen 为具名键类型生成 `lx_hash_<K>`
   （调 `T_hash`）与 `lx_eq_<K>`（调 `T_eq`）；资格检查放宽到「Copy + Eq + Hash 都齐」。
   验收：手写 `impl Hash` 的类型可当键，插入 / 查找 / 删除 / 迭代都对；缺 `Hash` 或 `Eq`
   报 `LX0313`、不是 `copy` 报 `LX0313`。
   落地口径：
   - `impl Hash for T` 的方法形状由 `LX0314` 把关（`fn hash(&self, seed: u64): u64`）；
   - 键 helper 的哈希转调 `T_hash(&k, LX_HASH_SEED)`、相等转调 `T_eq(&a, &b)`；只有
     `impl Ord` 时相等走 `lx_ord_<T>` 判零（总序蕴含等价）；
   - 方法定义在函数体段、键 helper 在 typedef 段——C99 不允许隐式声明，所以键 helper
     旁边先发 `T_hash` / `T_eq` 的原型；
   - 标量与 `str` 的内建 `hash` 方法与 `lx_hash_<K>` 用同一套混合（`lx_mix64` /
     种子化 FNV-1a），保证「同一份值算出的哈希一致」；
   - 浮点键按位混合（§12-3 一并落地）。
3. **`#[derive(Hash)]`**（12-15 已落地）：声明期展开，字段限制照 `derive(Eq)`。
   验收：`#[derive(Eq, Hash)]` 的类型可直接当键；与手写 `impl Hash` 并存报 LX0231。
   落地口径：字段按声明顺序链式混合、枚举把变体序号混进 seed（见 §6）、
   字段没有 Hash 能力报 LX0315。
4. **文档同步**（12-15 已落地）：SPEC §8.4、教程 08.collections / 12.traits、README、附录 21.7/21.9、参考手册口径对齐；键资格边界（泛型键不支持、元组结构体手写 impl 可作键）与契约口径跨文档收口。

## 11. 明确不做

- 不做 `dyn Hash` / 哈希函数对象（lx 是静态分发，键的哈希是类型的方法）。
- 不做运行期「相等 ⟹ 哈希相同」的一致性检测（v1 不做；代价写进已知限制）。
- 不做 Map 键的哈希种子随机化（SipHash 那套）：抗碰撞攻击不在 v0 目标内。
- 不开放**不可变借用** / 切片 / 元组、以及**泛型** `struct` / `enum` 作键（只放开非泛型具名的 `struct` / `enum`）。
- 不给 Hash 加 trait bound 语法（`Map<K: Hash, V>` 这类）：lx 的类型参数没有约束位，
  约束走「方法是否存在」的约定式判定（与 `Ord`/`Eq` 的现状一致）。

## 12. 待决问题

1. **枚举作键**：v1 已放开（用户手写 `impl Eq` + `impl Hash`，载荷的哈希怎么混
   由用户自己定）；`#[derive(Hash)]` 的枚举口径也定了——变体序号混进 seed、
   载荷按声明顺序链式混合（见 §6）。
2. **泛型 struct / enum 作键**：`impl<T> Hash for Wrapper<T>` 的单态化与 mangle
   （`TWrapper_i32` 之类）在 v0 的泛型 impl 支持下是否够用。**v1 明确不支持**：键类型检查报
   `LX0313`，手写 `impl Eq` / `impl Hash` 也不例外。元组结构体另算：`#[derive(Eq/Hash)]`
   报 `LX0311`，手写 `impl Eq` + `impl Hash` 可以作键（§3 边界）。
3. **浮点键的哈希**：已随步骤 2 改成按位混合（`lx_f64_bits`）——此前 `(uint64_t)(k)`
   把浮点截断成整数部分，`1.5` 与 `1.0` 同桶，靠线性探测兜住，正确但分布差。
   `-0.0` 与 `0.0` 相等，位模式先归一再混。

## 13. 附录：v1 落地前的替代写法

结构体键落地前用「代理键」：把结构体映射成整数 / 字符串再当键。

```lx
struct Point { x: i32, y: i32 }

fn key_of(p: Point): i64 {
    p.x as i64 * 1000 + p.y as i64
}

fn main() {
    let mut m: Map<i64, i32> = Map::new()
    m.insert(key_of(Point { x: 1, y: 2 }), 10)
    println(m.get_or(key_of(Point { x: 1, y: 2 }), 0)) // 10
}
```

## 14. 后续扩展（12-30 落地）

泛型键与元组结构体派生已按§3 更新口径落地：trait 满足判定按具体实例 impl 键 + 泛型 impl 参数界限核验，
key helper 对泛型实例按需单态化 `hash`/`eq` 方法；`#[derive(Eq, Hash)]` 支持泛型 `struct`/`enum` 与元组结构体
（bound 自动补 `T: Eq` / `T: Hash`），元组结构体新增位置构造与 `f0`/`f1` 字段名映射；`#[derive(Json)]` 元组/泛型仍不支持。
