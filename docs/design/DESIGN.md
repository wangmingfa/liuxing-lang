# Liuxing（流星）编程语言
# 闭包系统与垃圾回收设计规范

**版本：** v0.3（Patch-01）  
**项目：** Liuxing Programming Language（流星）  
**命令名：** `lx`  
**源文件扩展名：** `.lx`  
**状态：** 核心设计决议已确认；Patch-01 修订了闭包唯一性、函数类型标记与提升语义；v0.3 与 `SPEC-CORE.md` v0.4 对齐分配失败语义

**修订记录：**

| 版本 | 内容 |
|---|---|
| v0.1 | 初版，闭包系统与 GC 决议 |
| v0.2 | Patch-01：修正 §5.3 与 §6 的别名冲突，新增函数类型 `mut` 标记，明确提升即移动，补充 safepoint 寄存器根协议、顶层可变量、`defer` 与运行时常量。条款见 §24 |
| v0.3 | 与 `SPEC-CORE.md` v0.4 对齐：分配失败改为 GC 重试后 `panic` 终止，不再提供可捕获的 `OutOfMemory`（§24.7、附录 A.1） |

---

# 目录

1. 设计目标
2. 闭包的语言层设计
3. 闭包捕获机制
4. 闭包逃逸与生命周期
5. 闭包类型系统
6. 闭包复制与环境共享
7. 嵌套闭包
8. 闭包并发安全
9. 闭包环境布局
10. 无捕获闭包优化
11. 闭包底层表示与调用约定
12. 闭包环境内存分配
13. GC 整体架构
14. GC 类型描述符
15. GC 对象分配与初始化
16. GC Root Stack
17. 多线程 GC 架构
18. Stop-the-World 与 Safepoint
19. GC 触发与阈值调整
20. GC 内存分配器
21. C Backend 实现架构
22. 性能优化原则
23. 尚待确定的设计事项
24. v0 决议修订（Patch-01）

---

# 1. 设计目标

Liuxing 的闭包系统和内存管理需要服务于两个核心目标：

- 成为一门具备极高性能的通用系统编程语言。
- 提供强大的表达能力，支持复杂闭包、DSL 和编译期元编程。

因此，闭包和 GC 系统需要同时满足以下要求：

1. 普通函数与闭包具有统一的语言层类型和调用语法。
2. 闭包捕获完全自动化，不要求用户编写捕获列表。
3. 闭包能够安全地返回、传递和共享。
4. 闭包环境由编译器自动管理生命周期。
5. 闭包复制不产生不必要的状态复制。
6. 借用检查贯穿闭包环境访问。
7. 无捕获闭包尽可能获得普通函数级别的性能。
8. GC 不要求用户手动管理内存。
9. C Backend 能够实现精确垃圾回收。
10. 为未来多线程和更高级 GC 算法预留扩展能力。

核心设计原则：

**语言层保持简单统一，复杂的生命周期、内存布局和调用优化由编译器及运行时负责。**

# 2. 闭包的语言层设计

## 2.1 闭包语法

Liuxing 提供两种闭包语法。

### 箭头闭包

无参数：

```lx
let greet = () => {
    print("Hello")
}
```

单参数：

```lx no-run
// 设计草案：闭包参数类型推断尚未实现，当前必须标注类型（LX0214）；见 §24 待落地项

let square = (x) => {
    return x * x
}
```

多参数：

```lx no-run
// 设计草案：同上——多参数闭包的类型推断尚未实现

let add = (a, b) => {
    return a + b
}
```

单表达式：

```lx no-run
// 设计草案：单表达式闭包同样依赖参数类型推断

let double = (x) => x * 2
```

带类型：

```lx
let add = (a: i32, b: i32): i32 => {
    return a + b
}
```

### fn 闭包

```lx no-run
// 设计草案：`fn(...) { ... }` 匿名函数表达式尚未实现（现只支持 `(...) => {...}`）

let greet = fn() {
    print("Hello")
}

let square = fn(x) {
    return x * x
}

let add = fn(a: i32, b: i32): i32 {
    return a + b
}
```

## 2.2 返回类型标记

普通函数、箭头闭包、fn 闭包统一使用 `:` 标记返回类型。

```lx
fn add(a: i32, b: i32): i32 {
    return a + b
}

let add = (a: i32, b: i32): i32 => a + b

let add = fn(a: i32, b: i32): i32 {
    return a + b
}
```

不使用 `->` 作为返回类型标记。

## 2.3 函数类型

统一使用：

```lx no-run
// 类型语法示意，不是可执行代码（`fn(T): U` 是类型写法）

fn(i32, i32): i32
```

示例：

```lx no-run
// 类型语法示意，不是可执行代码（`let` 声明要求初值）

let operation: fn(i32, i32): i32
```

不引入用户可见的 `Fn`、`FnMut`、`FnOnce` 等独立类型或 Trait。

> **Patch-01（P1-02）：** 函数类型增加可选的 `mut` 标记，用于区分调用是否会修改捕获环境。见 §24.2。

# 3. 闭包捕获机制

## 3.1 自动捕获

**正式决议：Auto（完全自动推导）。**

编译器根据闭包对外部变量的使用方式自动决定捕获策略。

主要情况：

| 使用方式 | 捕获策略 |
|---|---|
| 只读且适合独立保存 | 值捕获 |
| 只读且需要访问原变量 | 共享借用 `&T` |
| 修改外部变量 | 可变借用 `&mut T` |
| 闭包内部创建的状态 | 闭包环境拥有该状态 |

用户不需要显式编写 `move`、`ref` 或捕获列表。

示例：

```lx
let name = "Liuxing"

let greet = () => {
    print(name)
}
```

修改外部变量：

```lx no-run
// 设计草案：§24.1 第 5 条称「从 let 绑定直接调用与 mut 无关」，当前实现要求 `let mut increment`（LX0204），待裁决

let mut count = 0

let increment = () => {
    count += 1
}

increment()
increment()

print(count) // 2
```

编译器自动识别 `count` 的可变捕获需求。

> **Patch-01（P1-05）：** 顶层声明统一写作 `let mut`，裸 `mut x = ...` 不再作为合法语句；顶层可变量默认线程受限。见 §24.5。

## 3.2 捕获语义约束

自动捕获不能绕过 Liuxing 已经确定的借用规则：

- 不可变引用允许多个共享借用。
- 可变引用具有排他性。
- 不允许在可变借用期间通过其他别名访问同一对象。
- 不允许不可变引用与冲突的可变访问同时存在。
- 借用在最后一次有效使用后结束（NLL）。
- 支持可变引用自动重借用。
- 支持结构体字段级独立借用。

闭包捕获策略由编译器决定，但借用安全性仍然由静态分析保证。

# 4. 闭包逃逸与生命周期

## 4.1 自动逃逸提升

**正式决议：Promote（自动提升）。**

闭包逃逸后，如果其捕获环境需要在原函数返回后继续存在，编译器自动将必要的环境提升到 GC 堆。

示例：

```lx
fn create_counter(): fn mut(): i32 {
    let mut count = 0

    return () => {
        count += 1
        return count
    }
}
```

这里 `count` 必须在 `create_counter()` 返回后继续存在。

因此编译器需要保证捕获环境具有足够长的生命周期。

> **Patch-01（P1-03）：** “环境提升”包含被捕获变量自身的存储迁移：`count` 会随环境一起搬到堆上，原栈槽失效。提升即移动，不做隐式复制。见 §24.3。

## 4.2 存储位置自动决定

Liuxing 采用统一的自动栈堆分配策略：

- 不逃逸的环境优先使用栈或已有局部存储。
- 逃逸的环境必要时提升到 GC 堆。
- 共享捕获状态的闭包必须保持同一环境身份。
- 生命周期无法静态保证时，由 GC 管理托管对象。

## 4.3 三种生命周期概念

必须区分：

1. Storage Lifetime：存储空间的有效时间。
2. Borrow Lifetime：引用可以合法使用的时间。
3. Object Lifetime：对象实际存在的时间。

GC 能够保证托管对象在可达期间不会被回收，但不能绕过借用规则。

# 5. 闭包类型系统

## 5.1 普通函数与闭包统一

**正式决议：Unified。**

普通函数和闭包统一使用 `fn(...)` 类型。

```lx
fn add(a: i32, b: i32): i32 {
    return a + b
}

let multiply = (a: i32, b: i32): i32 => a * b

fn execute(operation: fn(i32, i32): i32): i32 {
    return operation(10, 20)
}

execute(add)
execute(multiply)
```

统一支持：

- 赋值。
- 函数参数传递。
- 函数返回值。
- 函数值复制。
- 统一调用语法。

## 5.2 闭包可变性

**正式决议：Call。**

修改捕获状态的闭包不要求闭包绑定本身声明为 `mut`。

```lx
fn create_counter(): fn mut(): i32 {
    let mut count = 0

    return () => {
        count += 1
        return count
    }
}

let counter = create_counter()

print(counter()) // 1
print(counter()) // 2
```

闭包绑定的可变性与闭包捕获环境的可变性是两个不同概念。

编译器在调用时自动建立捕获环境所需的可变借用。

> **Patch-01（P1-01）：** 本决议保留，但成立前提是“可变闭包句柄唯一”（不可复制）。绑定是否 `mut` 只影响能否重新赋值句柄，不影响调用。见 §24.1。

## 5.3 调用期间独占借用

**正式决议：闭包环境在调用期间建立排他性可变借用。**

对于修改捕获状态的闭包：

- 调用开始时建立可变借用。
- 借用覆盖整个调用期间。
- 调用结束后释放该借用。
- 其他冲突访问必须遵守 `&mut` 排他性规则。

不允许使用隐式锁或运行时内部可变性替代静态借用检查。

> **Patch-01（P1-01）：** 本条与 §6“闭包可自由复制并共享环境”直接冲突：两个存活副本先后调用即形成别名 `&mut`。已修订为“环境共享、句柄唯一”，见 §24.1。

# 6. 闭包复制与环境共享

**正式决议：Shared Environment。**

闭包复制时：

- 复制闭包可调用值。
- 共享同一个捕获环境。
- 不复制捕获环境中的实际状态。
- 多个闭包值对捕获状态的修改彼此可见。
- 环境由 GC 管理。

示例：

```lx should-fail
// 反例：§24.1 Patch-01 之后 `counter2 = counter1` 复制可变闭包句柄不再合法（保留旧示例作对照）

fn create_counter(): fn mut(): i32 {
    let mut count = 0

    return () => {
        count += 1
        return count
    }
}

fn main() {
    let counter1 = create_counter()
    let counter2 = counter1

    print(counter1()) // 1
    print(counter2()) // 2
    print(counter1()) // 3
}
```

三个调用共享同一个 `count`。

闭包复制不会创建独立计数器。

> **Patch-01（P1-01）：** 前述示例在修订后不再合法：`counter2 = counter1` 相当于复制可变闭包句柄。可变闭包的复制已被禁止，只能移动或 `&mut` 借出。修订后的示例见 §24.1；环境共享本义（不复制状态、身份唯一）保留。

## 6.1 环境回收

**正式决议：Pure Tracing GC。**

不引入闭包环境引用计数。

规则：

- 闭包值引用捕获环境。
- GC 从 Roots 开始追踪闭包及其环境。
- 只要环境仍然可达，就不能回收。
- 所有持有者都不可达后，环境才可以回收。

不需要在闭包复制时增加引用计数，也不需要在闭包销毁时递减引用计数。

# 7. 嵌套闭包

**正式决议：Transitive Capture。**

编译器自动分析嵌套闭包的捕获依赖。

内层闭包需要访问外层作用域变量时，编译器自动保证必要的环境引用和生命周期。

不要求用户编写捕获列表。

示例一，工厂模式：每次调用新建状态，内层闭包各自拥有。

```lx
fn counter_factory(): fn(): fn mut(): i32 {
    return () => {
        let mut count = 0
        return () => {
            count += 1
            return count
        }
    }
}

let make = counter_factory()
let c1 = make()   // 独立计数器 1
let c2 = make()   // 独立计数器 2

print(c1()) // 1
print(c2()) // 1
```

示例二，一次性移交：`count` 在中间闭包调用之前存在，所有权只交出一次。

```lx
fn create_counter(): fn mut(): fn mut(): i32 {
    let mut count = 0

    return () => {
        return () => {
            count += 1
            return count
        }
    }
}

let mid = create_counter()
let c = mid()   // count 的所有权移交给 c

print(c()) // 1
print(c()) // 2
```

外层与内层闭包共享同一状态时，共享关系只在**一次**返回中成立：第二次返回试图再次交出同一可变状态是编译错误。细则见 §24.9。

> **Patch-01（P1-01）：** 内层闭包持有外层可变环境时，同一可变环境任一时刻只能有一个可调用句柄。原 §7 的综合示例（中间闭包反复返回同一个 `count`）在 v0 不再合法，已按 P1-09 改写为上面两种形态。规则见 §24.1 与 §24.9。

# 8. 闭包并发安全

**正式决议：Strict Borrow Checking。**

闭包并发安全由严格借用检查保证。

规则：

1. 普通闭包默认不能跨线程共享可变捕获环境。
2. 不可变捕获只有在捕获数据满足线程安全条件时才能跨线程共享。
3. 可变捕获不能绕过 `&mut` 排他性规则。
4. 跨线程共享可变状态必须使用明确的线程同步机制。
5. GC 管理对象不代表对象天然线程安全。
6. 闭包复制不能绕过线程安全检查。

具体线程安全类型约束和同步原语仍需单独设计。

## 8.1 字段级借用

**正式决议：Field-level Borrowing。**

编译器按照闭包实际访问的捕获变量或环境字段建立借用。

示例：

```lx
let mut count = 0
let mut name = "Liuxing"

let update_count = () => {
    count += 1
}

let update_name = () => {
    name = "Meteor"
}
```

两个闭包访问不同字段时，可以建立独立借用。

访问同一字段或重叠路径时，仍遵守正常借用冲突规则。

字段不冲突不意味着自动获得跨线程执行权限。

# 9. 闭包环境布局

## 9.1 单一连续环境

**正式决议：Single Contiguous Environment。**

一个闭包的所有捕获变量默认存储在同一个连续环境对象中。

概念结构：

```c
typedef struct {
    int64_t count;
    LxString name;
    bool enabled;
} ClosureEnvironment;
```

不默认将每个捕获变量单独分配成一个对象。

## 9.2 自动字段布局

**正式决议：Automatic Environment Layout。**

编译器自动决定环境内部字段排列。

考虑因素：

- 字段大小。
- 内存对齐。
- Padding。
- GC 引用字段。
- 访问频率。
- 缓存局部性。
- 目标平台要求。

不保证物理字段顺序与源代码捕获顺序一致。

约束：

- 不得改变捕获变量的身份。
- 不得改变共享环境语义。
- 不得破坏字段级借用。
- 必须正确生成 GC 描述符。
- 必须提供调试信息映射。
- 不对外承诺闭包环境的物理布局 ABI 稳定性。

## 9.3 只读环境共享优化

**正式决议：Auto。**

编译器自动判断只读环境是否可以复用。

优化必须满足：

- 不改变变量身份语义。
- 不改变闭包复制行为。
- 不破坏生命周期。
- 不破坏环境共享关系。

可变捕获环境不得通过复制变成独立状态。

# 10. 无捕获闭包优化

**正式决议：无捕获闭包自动退化为普通函数。**

无捕获闭包在语言层仍然属于统一的函数类型，但在实现层直接编译为普通函数。

示例：

```lx
let add = (a: i32, b: i32): i32 => {
    return a + b
}
```

概念生成代码：

```c
int32_t lx_add(int32_t a, int32_t b) {
    return a + b;
}
```

不需要：

- 分配闭包环境。
- 创建环境对象。
- 保存环境指针。
- 访问捕获变量。
- 为闭包环境建立 GC Root。

这一优化不能改变语言层可观察行为。

# 11. 闭包底层表示与调用约定

## 11.1 统一函数表示

**正式决议：统一函数指针 + 环境指针。**

概念表示：

```c
typedef struct {
    void* function;
    void* environment;
} LxFunction;
```

字段含义：

- `function`：函数执行入口。
- `environment`：捕获环境指针。

不同函数的表示：

| 类型 | function | environment |
|---|---|---|
| 普通函数 | 普通函数入口 | NULL |
| 无捕获闭包 | 普通函数入口 | NULL |
| 有捕获闭包 | 闭包调用入口 | GC 环境指针 |

## 11.2 C Backend ABI 注意事项

不能直接假设 C 语言允许任意对象指针与函数指针相互转换。

因此实际实现建议采用统一调用约定。

概念示例：

```c
typedef struct LxGCObject LxGCObject;

typedef struct {
    void (*function)(
        void* result,
        void* environment,
        void* args
    );

    LxGCObject* environment;
} LxFunction;
```

这里的结构仅为 ABI 设计示意，参数和返回值的最终传递方式仍需结合类型系统确定。

## 11.3 自动调用优化

**正式决议：Automatic Call Optimization。**

编译器自动选择调用方式：

| 场景 | 调用策略 |
|---|---|
| 编译期已知普通函数 | 直接调用 |
| 编译期已知无捕获闭包 | 直接调用 |
| 编译期已知有捕获闭包 | 直接调用并传递环境 |
| 运行期才确定目标 | 间接调用 |
| 可以安全内联 | 自动内联 |
| 能推导间接调用目标 | 尝试去虚拟化 |

统一函数表示不意味着所有调用都必须通过间接调用。

# 12. 闭包环境内存分配

**正式决议：Automatic Environment Allocation。**

编译器自动决定闭包环境的存储位置。

| 场景 | 策略 |
|---|---|
| 不逃逸 | 优先栈分配或复用现有存储 |
| 逃逸 | 必要时提升到 GC 堆 |
| 多闭包共享状态 | 保持同一环境身份 |
| 只读环境 | 满足条件时自动复用 |
| 生命周期无法静态保证 | 交由 GC 管理 |

必须保证：

1. 分配优化不改变环境身份。
2. 逃逸后环境仍然有效。
3. 环境提升不改变可观察行为。
4. 所有访问继续接受借用检查。
5. 不能通过栈堆转换绕过生命周期规则。

# 13. GC 整体架构

## 13.1 GC 基本方案

Liuxing 第一版采用 Go 风格 Tracing GC。

> **实现现状（C11.5 v1）**：非移动 mark-sweep 骨架 + 三类缓冲区托管已落地——闭包
> 捕获环境与捕获单元、`lx_str` 缓冲、`Vec` 数据块、`Map`/`Set` 的键/值/状态表都是
> 托管对象；标记阶段按 payload 逐字扫描发现引用（不依赖类型描述符，漏登记只会超额
> 存活），另建按对象起点排序的二分索引把切片/`trim` 这类**内部指针**解析回所属对象，
> `Vec` 增长改为"新块 + 拷贝"以免交换起点。根集合是编译期显式登记的栈槽区间 + 刚分配
> 对象的按值兜根（§16.1：不做 C 栈保守扫描）；§16.2 的活跃性分析已落地块级保守
> 版本（阶段 2）：普通 `let` 绑定在块内最后一次使用后由 `lx_gc_root_release` 提前
> 摘根并清理对应 `keepbuf` 条目，其余仍用**词法作用域式根**：块进入取标记、每条
> 出口还原，并额外在每段析构外面套一层临时根作用域（析构体在根栈还原之后才跑）。
> 阈值按 §19.2 自适应（已提交字节 +
> `max(L×50%, 1MB)`），对象头压到 8 字节、空闲块按 §20.2 固定档位复用（16B–512B
> 一档 16B，512B–32KiB 细档位/整页，>32KiB 独立路径），`LX_GC_MAX_HEAP` 提供
> §24.7 的堆上限联动；`lx_gc_blocking_enter/exit` 的阻塞点已由 FFI 调用自动包裹落地（enter 同时 `lx_gc_mark_waiter()`，exit 先解除 waiter 再恢复回收资格；阻塞线程的根栈按「进入前实参已压临时量 + keep」纪律保持不变，回收者可直接扫描）。§14.3 的
> 编译期类型描述符、§17 多线程的其余部分、移动/压缩仍是后续工作；§18 的循环回边
> 安全点（阶段 1）、块级根活跃性收窄（阶段 2）、非移动分代（阶段 3）与 minor 簿记 O(新生代)（阶段 4）均已落地（见
> `docs/design/流星语言GC演进设计-v1.md`）：语句式
> `while`/`for`/`loop`、值 `loop` 与 `Vec::push` 批量写入快路径都在回边检查
> `lx_gc_mt_load()`，多线程下纯计算长循环也能响应停世请求；普通 `let` 绑定在块内
> 最后一次使用后提前摘根，降低长循环临时对象驻留峰值；非移动分代用写屏障
> `lx_gc_wb_region` + 记忆集把老对象里的新生代引用纳入 minor 标记，新生代按
> `LX_GC_NURSERY` 独立回收、存活晋升老年代（对象头 `LX_GC_OLD` 位），老年代只在
> major 全堆清扫，统计行新增 `minor`/`major`/`promoted`/`minor_ns`/`major_ns`；
> 阶段 4 把 minor 簿记收敛到 O(新生代)：新生代对象表与老年代基准/晋升增量表分离，
> 老年代常驻精确哈希，起点索引按需构建，keepbuf 老条目用位图跳过（major 仍全量
> 扫描）。

正式决议：

| 项目 | 方案 |
|---|---|
| GC 类型 | Tracing GC |
| 第一版算法 | Mark-Sweep |
| 对象移动 | Non-moving |
| GC 精度 | Precise GC |
| 执行模式 | Stop-the-World |
| 根管理 | 显式 Root Stack |
| 对象描述符 | 编译期静态生成 |
| 对象分配 | 统一类型化接口 |
| 对象初始化 | 分配时清零 |
| 手动回收 | 不向普通用户公开 |

第一版优先保证正确性、可预测性和实现复杂度。

未来可以扩展：

- 并发标记。
- 更高级的分配器。
- 其他 GC 算法。
- 移动/压缩式分代（非移动分代与 Write Barrier 已在阶段 3 落地）。

这些扩展不能改变已经确定的语言层内存语义。

## 13.2 非移动式 GC

第一版采用 Non-moving Mark-Sweep。

存活对象在回收过程中不移动。

优点：

- 对象地址稳定。
- 借用引用实现简单。
- FFI 边界更容易处理。
- 不需要移动后更新所有对象引用。

缺点：

- 不能通过压缩整理彻底消除外部碎片。
- 长期运行可能出现内存碎片。

因此配合分级尺寸分配器管理内存。

# 14. GC 类型描述符

## 14.1 精确类型描述符

**正式决议：Precise GC Type Descriptor。**

每一种托管对象类型都具有对应的 GC 描述信息。

描述符记录：

- 对象大小。
- 对象字段布局。
- 托管引用字段的位置。
- 嵌套结构体扫描信息。
- 特殊类型的扫描规则。

例如：

```c
typedef struct {
    int64_t count;
    LxString name;
    LxFunction callback;
} ClosureEnvironment;
```

GC 只扫描真正包含托管引用的字段。

整数和普通浮点数字段不参与引用扫描。

## 14.2 函数值扫描

`LxFunction` 中的环境指针可能指向 GC 对象。

因此：

- 普通函数的 NULL 环境不需要追踪。
- 无捕获闭包的 NULL 环境不需要追踪。
- 有捕获闭包的环境指针必须参与 GC 追踪。

## 14.3 编译期静态生成

**正式决议：Compile-time Static Generation。**

编译器在生成 C 代码时，同时生成：

1. 对象结构体。
2. GC 类型描述符。
3. 引用字段偏移。
4. 嵌套扫描信息。

概念示例：

```c
static const LxGCField lx_fields[] = {
    {
        .offset = offsetof(ClosureEnvironment, name),
        .type = LX_GC_STRING
    },
    {
        .offset = offsetof(ClosureEnvironment, callback),
        .type = LX_GC_FUNCTION
    }
};

static const LxGCTypeDescriptor lx_closure_desc = {
    .size = sizeof(ClosureEnvironment),
    .field_count = 2,
    .fields = lx_fields
};
```

实际描述符格式由 Runtime ABI 确定。

必须保证描述符与 C 编译器最终生成的结构体布局一致。

不依赖运行时反射或动态描述符构建。

# 15. GC 对象分配与初始化

## 15.1 统一类型化分配接口

**正式决议：Unified Typed GC Allocation。**

所有 GC 托管对象统一通过类型描述符分配：

```c
void* lx_gc_alloc(
    const LxGCTypeDescriptor* descriptor
);
```

闭包环境分配：

```c
ClosureEnvironment* env =
    lx_gc_alloc(&lx_closure_desc);
```

GC 根据描述符获取对象大小和扫描规则。

运行时内部可以针对热点类型优化分配路径，但不改变外部接口语义。

## 15.2 分配时清零

**正式决议：Zero Initialization。**

对象分配后先完成内存清零，再交由生成代码初始化字段。

```c
ClosureEnvironment* env =
    lx_gc_alloc(&lx_closure_desc);

env->count = 0;
env->name = name;
env->callback = callback;
```

清零的作用：

- 引用字段初始为 NULL。
- 避免 GC 扫描随机指针。
- 保证部分初始化对象具有安全的内存状态。

注意：零初始化不代表所有语言类型的默认值都等于零。语言层默认初始化语义需要单独定义。

## 15.3 初始化期间 Root 保护

**正式决议：GC Root Stack Protection。**

对象分配后，编译器立即将对象地址登记到 GC Root Stack。

初始化期间即使触发 GC，对象也不会因为暂时没有其他引用而被回收。

流程：

1. 分配对象。
2. 登记 Root Slot。
3. 初始化字段。
4. 正常使用。
5. 对象不再活跃后，由编译器调整 Root 生命周期。

Root 管理由编译器生成代码完成，不要求用户手动书写。

# 16. GC Root Stack

## 16.1 显式 Root Stack

C Backend 采用显式 Root Stack，而不是依赖保守扫描 C 栈。

原因是 C 编译器可能：

- 将变量放入寄存器。
- 优化掉不再使用的变量。
- 改变局部变量存储位置。
- 对变量进行生命周期优化。

因此必须由 Liuxing 编译器准确管理 GC Root。

Root Stack 需要记录所有在 GC 安全点仍然活跃的托管引用。

## 16.2 Root 生命周期

Root 生命周期由编译器的数据流和变量活跃性分析决定。

结合：

- NLL。
- 变量活跃性分析。
- 逃逸分析。
- Safepoint 信息。
- MIR 中间表示。

对象不再需要时，应尽可能提前结束 Root 生命周期，避免不必要地延长对象存活时间。

> **实现现状**：完整的数据流/活跃性分析尚未落地，但块级保守活跃性收窄已落地
> （`docs/design/流星语言GC演进设计-v1.md` §3 阶段 2）：普通 `let` 绑定在块内最后
> 一次使用后由 `lx_gc_root_release` 提前摘根并清理对应 `keepbuf` 条目；被闭包/
> 任务捕获、取址、`defer`/`errdefer` 引用、带析构类型、`payload_home` 值槽与状态机
> 路径仍保持**词法作用域式根**（块进入取标记、每条出口还原，函数形参/帧值槽常驻
> 到函数返回）。这是驻留量偏高的来源而非正确性问题。
>
> 分代（阶段 3）不改变根模型：minor 只标新生代，根里的老对象直接跳过，老对象
> 通过写屏障记忆集 `wb_keys` 参与标记；`lx_gc_root_release` 提前摘根同样适用于
> 新生代对象。阶段 4 额外把 keepbuf 中已判定老对象/非指针的条目在 minor 扫描中
> 按位图跳过；major 仍全量扫描 keepbuf，语义不变。

# 17. 多线程 GC 架构

## 17.1 每线程独立 Root Stack

**正式决议：Thread-local Root Stack + Global Root Registry。**

架构：

```text
Global Root Registry
│
├── Thread A
│   └── Root Stack A
│
├── Thread B
│   └── Root Stack B
│
└── Thread C
    └── Root Stack C
```

规则：

- 每个线程维护独立 Root Stack。
- 线程启动时注册。
- 线程退出时注销。
- Root Stack 不由多个线程直接共享。
- GC 通过全局注册表找到所有线程的根集合。

概念结构：

```c
typedef struct {
    LxRootStack* root_stack;
    LxThreadId thread_id;
    bool registered;
} LxThreadGCContext;

typedef struct {
    LxMutex lock;
    LxThreadGCContext** threads;
    size_t count;
} LxRootRegistry;
```

以上是概念结构，实际实现需要进一步设计注册表的同步和生命周期管理。

## 17.2 外部线程

通过 FFI 或外部库进入 Liuxing Runtime 的线程，需要有明确的注册机制。

不能默认所有操作系统线程都已经属于 Liuxing GC 管理范围。

# 18. Stop-the-World 与 Safepoint

## 18.1 Safepoint 机制

**正式决议：Compiler-inserted Safepoint。**

GC 采用 Stop-the-World 时，通过编译器插入的 Safepoint 协调线程暂停。

建议插入位置：

| 位置 | 策略 |
|---|---|
| 循环回边 | 插入 |
| 可能触发 GC 的分配操作 | 插入或执行等效检查 |
| 可能触发 GC 的 Runtime 调用 | 插入或执行等效检查 |
| 普通算术表达式 | 通常不需要 |
| 无 GC 操作的简单代码 | 不需要 |

函数调用边界是否需要插入，取决于调用点和被调用函数的 GC 安全性分析。

> **实现现状**：分配、`keep`/`scope_pop`、运行时调用与阻塞等待点已有安全点；
> 循环回边安全点已按上表落地（`gen_loop_body` / 值 `loop` 的 `lx_cont` 标签处，
> `Vec::push` 批量写入快路径每 1024 轮检查一次）。安全点以 `noinline` 调用作为
> 编译器内存屏障，根槽经 `volatile` 指针写入，停车即承诺此前写入对回收者可见；
> 单线程快路径只多一次 `lx_gc_mt_load()` 原子读。

## 18.2 STW 工作流程

1. 某个线程发起 GC 请求。
2. 其他线程运行到 Safepoint。
3. 线程保存必要状态并进入暂停状态。
4. GC 确认所有需要参与扫描的线程已经安全暂停。
5. 扫描所有 Root Stack。
6. 执行 Mark-Sweep。
7. 恢复所有暂停线程。

概念代码：

```c
while (condition) {
    /* loop body */

    lx_gc_safepoint();
}
```

> **Patch-01（P1-04）：** 仅“暂停”不够。safepoint 前必须把活跃的托管引用写入 `volatile` root slot，之后读回，否则 C 编译器可能让引用只活在寄存器里，GC 扫不到而被误回收。协议见 §24.4。

## 18.3 必须处理的问题

Safepoint 不只是暂停线程，还必须确保 GC 知道当前所有活跃引用。

需要结合：

- 精确 Root Stack。
- Safepoint 根集合信息。
- 线程状态管理。
- GC 请求同步。
- 线程注册与注销同步。

阻塞在外部 I/O 或 FFI 调用中的线程，也必须有专门的处理机制，避免 GC 无限等待。

具体外部阻塞线程协议尚待设计。

# 19. GC 触发与阈值调整

## 19.1 自动触发

**正式决议：Allocation Threshold Trigger。**

GC 根据托管堆使用量决定是否启动回收。

基本流程：

1. 分配对象。
2. 更新堆使用量。
3. 判断是否达到触发阈值。
4. 达到阈值后请求 GC。
5. 执行 Mark-Sweep。
6. 统计存活堆大小。
7. 调整下一轮阈值。

大对象分配需要特殊处理，避免一次分配就使堆使用量大幅超出阈值。

## 19.2 自适应阈值

**正式决议：Live Heap Proportional Growth。**

采用基于存活堆比例增长的自适应阈值。

候选公式：

\[
H_{\text{next}} =
L + \max(L \times G,\ M)
\]

其中：

- \(L\)：本轮 GC 后存活对象占用的堆空间。
- \(G\)：增长比例。
- \(M\)：最小增长空间。
- \(H_{\text{next}}\)：下一次 GC 触发阈值。

示例：

假设：

- 存活堆为 100 MB。
- 增长比例为 50%。
- 最小增长空间为 16 MB。

则：

\[
H_{\text{next}} =
100+\max(50,16)=150\ MB
\]

以上参数仅用于说明计算方法，不是已冻结的运行时常量。

> **Patch-01（P1-07）：** 阈值应与“已提交字节”比较，而不是与存活字节比较（非移动 GC 的堆不缩）。初值建议 `G = 0.5`、`M = 16 MiB`。见 §24.7。

## 19.3 手动 GC

**正式决议：只提供自动 GC。**

不向普通语言用户公开手动垃圾回收接口。

不提供公开的：

```lx
gc.collect()
```

GC 完全由 Runtime 管理。

未来可以提供内存统计和诊断工具，但不应因此改变普通用户的自动内存管理模型。

# 20. GC 内存分配器

## 20.1 非移动式 Mark-Sweep + Size Class

**正式决议：Non-moving Mark-Sweep + Size-Class Allocator。**

GC 使用分级尺寸分配器管理内存。

目标：

- 减少小对象分配成本。
- 降低外部碎片。
- 提高空闲块复用效率。
- 保持对象地址稳定。
- 为未来线程本地分配缓存预留空间。

基本分类：

| 对象类型 | 分配策略 |
|---|---|
| 小对象 | 对应尺寸的内存池 |
| 中等对象 | 对应尺寸的内存池 |
| 大对象 | 独立的大对象分配路径 |

回收后，对象内存归还对应尺寸类别的空闲空间。

## 20.2 Size Class 等级策略

**正式决议：固定尺寸等级（Fixed Size Classes）。**

根据用户最近确认的选择，采用预定义的一组固定尺寸等级。

概念示例：

```text
8
16
24
32
48
64
96
128
192
256
...
```

对象根据实际大小分配到能够容纳它的最小尺寸等级。

注意：

以上数字只是示例，最终尺寸表尚未确定。

正式尺寸表需要结合：

- 常见对象大小分布。
- 对象头开销。
- 内存对齐。
- GC 元数据。
- 内部碎片率。
- 分配器性能测试。

大对象的阈值及独立分配实现也尚未冻结。

> **Patch-01（P1-07）：** v0 建议：16 B 起、约 1.25 倍递增、512 B 止、16 B 对齐；512 B–32 KiB 走按页分配，超过 32 KiB 走独立大对象路径。见 §24.7。

# 21. C Backend 实现架构

建议将闭包和 GC 相关实现划分为以下模块：

```text
Liuxing Compiler
│
├── Frontend
│   ├── Lexer
│   ├── Parser
│   └── AST
│
├── Semantic Analysis
│   ├── Type Checker
│   ├── Capture Analysis
│   ├── Borrow Checker
│   ├── Lifetime Inference
│   └── Escape Analysis
│
├── Intermediate Representation
│   ├── HIR
│   └── MIR
│
├── Optimization
│   ├── Closure Optimization
│   ├── Environment Layout
│   ├── Inlining
│   ├── Devirtualization
│   └── Root Liveness Analysis
│
└── C Backend
    ├── Closure Codegen
    ├── GC Descriptor Codegen
    ├── Root Stack Codegen
    ├── Safepoint Codegen
    └── C Code Generation

Liuxing Runtime
│
├── Memory Allocator
│   ├── Size Classes
│   ├── Large Object Allocator
│   └── Free Lists
│
├── Garbage Collector
│   ├── Object Metadata
│   ├── Type Descriptor
│   ├── Mark
│   ├── Sweep
│   └── Threshold Controller
│
├── Root Management
│   ├── Thread Root Stack
│   └── Global Root Registry
│
└── Thread Coordination
    ├── Safepoint
    ├── Stop-the-World
    └── Thread Registration
```

## 21.1 编译器职责

编译器负责：

- 闭包捕获分析。
- 捕获环境生成。
- 嵌套捕获依赖分析。
- 环境逃逸分析。
- 环境存储位置决定。
- 环境字段布局。
- GC 描述符生成。
- Root Slot 生成。
- Root 生命周期管理。
- Safepoint 插入。
- 函数调用优化。

## 21.2 Runtime 职责

Runtime 负责：

- 托管对象分配。
- 对象清零。
- 对象元数据维护。
- GC Root 管理接口。
- Mark-Sweep。
- GC 触发判断。
- 自适应阈值。
- Size Class 分配。
- 多线程注册与协调。

编译器和 Runtime 之间通过稳定的内部 ABI 协作。

# 22. 性能优化原则

Liuxing 闭包与 GC 系统遵守以下优化原则。

## 22.1 闭包优化

- 无捕获闭包退化为普通函数。
- 已知调用目标尽可能直接调用。
- 运行时未知目标使用间接调用。
- 满足条件时自动内联。
- 尝试去虚拟化。
- 共享环境不重复分配。
- 只读环境满足条件时自动复用。

## 22.2 GC 优化

- 精确 GC，不保守扫描普通整数和浮点数。
- 编译期生成类型描述符。
- 使用显式 Root Stack。
- Root 生命周期尽量缩短。
- 分配时清零。
- Size Class 复用空闲块。
- Safepoint 使用低开销快速检查。
- 多线程使用独立 Root Stack。

## 22.3 未来优化方向

以下属于后续扩展，不是第一版已经确定的实现：

- Thread-local Allocation Buffer。
- 分代 GC。
- Concurrent Marking。
- Write Barrier。
- 并发 Sweep。
- 更高级的碎片整理机制。
- 自适应 GC 参数调优。

所有未来优化都必须保持既定的语言层借用和生命周期安全规则。

# 23. 尚待确定的设计事项

以下事项尚未获得正式决议，不应擅自认定。

> **FFI 阶段 3 进展（2026-12-16，`feat/ffi-stage3`）**：闭包与 FFI 交互的 v1 边界（闭包拒绝作 C 回调，`LX0323`）、函数指针回调（`extern fn` 形参位置 `fn(...): ...`，可传顶层 lx `fn`/`extern fn` 名）、外部线程自动注册/注销协议与 panic 屏障已定稿并落地，详见 `流星语言FFI阶段3设计-v1.md` 与教程 23.6；本节其余子项仍未定。
>
> **FFI 阶段 4 进展（2026-12-16，`feat/ffi-stage4`）**：补齐 `extern type` 外部不透明类型、`null` 与 `Ptr<T>` 判空/整数互转、extern 返回 `str`（NUL 终止 `const char*`，NULL→空串）、C 返回函数指针（按签名 trampoline 包成 `lx_closure`）、闭包/方法值回调（调用点静态环境槽，限同步调用）、C 适配层手工线程 `lx_ffi_thread_register/unregister` API，详见 `流星语言FFI阶段4设计-v1.md` 与教程 23.2/23.3/23.6；泛型/async/blocking 回调与长期保存的闭包回调仍不在支持范围。
>
> **FFI 阶段 5 进展（2026-12-16，`feat/ffi-stage5`）**：第一批回调/声明边界落地——泛型顶层 lx 函数作 C 回调（调用点推断 + 单态化实例 + C 适配器）、`fn mut` 回调放开（返回位置仍拒）、变参 C 函数 `...`（至少一个固定形参，额外实参限标量）、`extern type Handle<T>` 泛型标记与嵌套标记参数，详见 `流星语言FFI阶段5设计-v1.md` 与教程 23.1/23.3/23.6/23.7；`async`/`blocking` 回调、长期保存的闭包回调与 `Ptr` 解引用仍不在支持范围。
>
> **FFI 阶段 6 进展（2026-12-16，`feat/ffi-stage6`）**：第二批闭包回调长期保活落地——新增 `ffi_cb_keep` / `ffi_cb_release` 与线性句柄类型 `FfiCallback<fn(...): ...>`，全局 64 槽保活池 + 每签名 C ABI 适配函数族 + GC 永久根（`lx_gc_root_add/remove`），支持闭包跨函数返回、跨 GC、跨外部线程被 C 再次调用，槽满报错、释放后槽复用、句柄签名不匹配 `LX0321` / 类型误用 `LX0332`；`Ptr` 已拍板维持不透明句柄（方案 C：不引入 `unsafe`/解引用/算术/下标，读写走 C 适配层访问器），字符串/容器自动映射等仍不在支持范围，详见 `流星语言FFI阶段6设计-v1.md` 与教程 23.3/23.6/23.7。
>
> **FFI 阶段 7 进展（2026-12-16，`feat/ffi-stage7`）**：保活回调的 C `void *userdata` 透传落地——新增内建 `ffi_cb_userdata(handle) -> Ptr<()>`，为每个存活保活槽发放稳定、非空、互异的 C userdata 令牌（随 `ffi_cb_release` 失效、槽复用复用令牌地址）；C 回调按原签名（含用户写的 `Ptr<()>` userdata 形参）把 `void *` 原样传回 lx 闭包，支持任意参数位置与跨线程/GC 场景；`extern fn` 的 userdata 形参按 `Ptr` 契约标 `borrow`/`owned`；负向补 `LX0332`/`LX0210`/`LX0201`/`LX0321`；仍不提供裸函数指针回包成 `FfiCallback` 的 API，详见 `流星语言FFI阶段7设计-v1.md` 与教程 23.6/23.7。
>
> **FFI 阶段 8 进展（2026-12-16，`feat/ffi-stage8`）**：`Vec<T>` 借用映射落地——`extern fn` 的 `Vec<T>` 形参须标 `#[ffi(borrow = [...])]`（缺标注 `LX0322`、`owned` 报 `LX0319`），展开为 C 的 `T *data, int64_t len` 两份实参；元素限标量、`Ptr<T>` 与纯标量 struct（`Vec<str>`/嵌套容器/含非标量字段 struct 报 `LX0321`）；调用前 `lx_gc_keep(data)` 保住 GC 缓冲，不移动容器，C 可原地读写元素但不得保留指针或改长度；返回位置仍不支持 `Vec<T>`，详见 `流星语言FFI阶段8设计-v1.md` 与教程 23.1/23.2/23.7。
>
> **FFI 阶段 9 进展（2026-12-16，`feat/ffi-stage9`）**：切片借用映射落地——`extern fn` 的 `&[T]`/`&mut [T]` 形参须标 `#[ffi(borrow = [...])]`（缺标注 `LX0322`、`owned` 报 `LX0319`），`&[T]` 展开为 `T const *aN, int64_t aN_len`，`&mut [T]` 展开为 `T *aN, int64_t aN_len`；元素限标量、`Ptr<T>` 与纯标量 struct，非法元素/返回切片/回调形参切片报 `LX0321`；调用前 `lx_gc_keep(data)` 保活底层缓冲，不移动，C 可原地读写 `&mut [T]` 元素但不得改长度或保留指针；详见 `流星语言FFI阶段9设计-v1.md` 与教程 23.1/23.2/23.7。
> **FFI 阶段 10 进展（2026-12-16，`feat/ffi-stage10`）**：C 返回 `Vec<T>` 落地——`extern fn` 返回 `Vec<T>` 按值接收 C 视图结构体 `{const void *data; int64_t len;}`（生成原型用 `lx_ffi_vec_view`），退出阻塞期后立即深拷贝进 lx 托管 Vec（GC 开启走 `lx_gc_alloc` + `lx_gc_keep`）；元素限标量、`Ptr<T>` 与纯标量 struct（非法元素/回调返回 Vec 报 `LX0321`）；空视图得空 Vec，非法 data/len 或长度溢出 panic 终止；返回切片仍拒绝；详见 `流星语言FFI阶段10设计-v1.md` 与教程 23.1/23.2/23.7。
> **FFI 阶段 11 进展（2026-12-16，`feat/ffi-stage11`）**：回调函数指针边界补齐——C 返回函数指针的返回位置允许 `fn mut(...): ...`（C ABI 与 `fn` 相同，lx 按 `fn mut` 独占句柄语义使用，需绑定可变变量调用，参数/返回白名单不变）；验证并文档化 C 返回函数指针（`fn`/`fn mut`）可直接传入 `ffi_cb_keep` 保活为 `FfiCallback` 句柄（跨调用、GC 压力、释放链路），不再有「裸指针回包 API」缺口；详见 `流星语言FFI阶段11设计-v1.md` 与教程 23.1/23.6/23.7。
> **FFI 阶段 12 进展（2026-12-16，`feat/ffi-stage12`）**：`blocking fn` 作 C 回调落地——允许 `blocking fn` 直接作 extern 回调实参并经 `ffi_cb_keep` 保活（C 调用方是同步阻塞上下文，直接同步执行函数体，复用既有 C ABI 适配器与保活池）；`async fn` 仍 `LX0323`（C 无法驱动 Future），错误提示引导包一层同步/`blocking fn`；详见 `流星语言FFI阶段12设计-v1.md` 与教程 23.6/23.7。
> **FFI 阶段 13 进展（2026-12-16，`feat/ffi-stage13`）**：回调与 C 返回函数指针的返回位置支持 `Ptr<T>`——`fn(...): Ptr<T>` / `fn mut(...): Ptr<T>` 可作 extern 回调形参、C 返回函数指针与 `ffi_cb_keep` 保活回调的返回类型（C 侧 `void *`，lx 按不可复制不透明句柄返回、可判空）；`str`/`Vec<T>`/切片/嵌套回调返回仍 `LX0321`；详见 `流星语言FFI阶段13设计-v1.md` 与教程 23.6/23.7。
> **FFI 阶段 14 进展（2026-12-16，`feat/ffi-stage14`）**：C 变参额外实参支持 `Ptr<T>` 与 `str`/`&str`——`...` 额外实参在标量之外允许 `Ptr<T>`（按 `void *` 直传）与 `str`/`&str`（按 NUL 终止 `const char*` 临时拷贝传入，调用返回后释放），结构体/容器/函数指针仍 `LX0331`；详见 `流星语言FFI阶段14设计-v1.md` 与教程 23.1/23.7。
> **FFI 阶段 15 进展（2026-12-16，`feat/ffi-stage15`）**：纯标量 struct 字段放宽包含 `Ptr<T>`（及其定长数组）——带指针字段的 C struct 可按值传参/返回、作 `Vec<T>`/切片借用元素与回调参数/返回（C 侧 `void *`）；`str`/容器/嵌套字段仍 `LX0321`；详见 `流星语言FFI阶段15设计-v1.md` 与教程 23.1。
> **FFI 阶段 16 进展（2026-12-16，`feat/ffi-stage16`）**：`async fn` 作 C 回调与保活回调——适配器在 C 调用期间同步驱动 Future 至完成（非挂起直接调同步体；真挂起构造 poll env 并用 NULL waker 循环 poll，`sleep` 阻塞等待、`yield_now` 重 poll）；泛型函数仍 `LX0323`；详见 `流星语言FFI阶段16设计-v1.md` 与教程 23.6/23.7。
> **FFI 阶段 17 进展（2026-12-16，`feat/ffi-stage17`）**：容器元素放宽 `str` 与嵌套 `Vec<Vec<T>>`——`Vec<str>`/`&[str]` 借用以 `lx_str` 元素布局，C 返回 `Vec<str>` 逐元素深拷贝；嵌套 `Vec<Vec<T>>` 借用以外层 `lx_vec_<inner>` 布局，C 返回逐元素递归深拷贝内层；`Map`/`Set`、深层嵌套、struct 含 `str`/容器字段仍拒绝；详见 `流星语言FFI阶段17设计-v1.md` 与教程 23.1/23.2/23.7。
> **FFI 阶段 18 进展（2026-12-16，`feat/ffi-stage18`）**：C 变参 `...` 额外实参支持纯标量 struct——按值传入，C 侧 `va_arg(ap, S)` 按同布局读取，字段白名单同阶段 15；容器/含 `str` 或容器字段的 struct/函数指针仍 `LX0331`；详见 `流星语言FFI阶段18设计-v1.md` 与教程 23.1/23.7。
> **FFI 阶段 19 进展（2026-12-16，`feat/ffi-stage19`）**：C 变参 `...` 额外实参支持函数指针——顶层 fn/extern fn 裸名取函数地址，闭包走调用点静态槽，签名白名单同回调形参；容器/含 `str` 字段 struct/`FfiCallback` 句柄仍 `LX0331`；详见 `流星语言FFI阶段19设计-v1.md` 与教程 23.1/23.7。
> **FFI 阶段 20 进展（2026-12-16，`feat/ffi-stage20`）**：回调形参支持一层嵌套回调——C 签名渲染嵌套函数指针抽象声明符，适配器用 trampoline 将裸 C 函数指针包为 lx 闭包，覆盖顶层 fn/闭包/保活回调；更深嵌套与回调返回函数指针仍 `LX0321`；详见 `流星语言FFI阶段20设计-v1.md` 与教程 23.6/23.7。
> **FFI 阶段 21 进展（2026-12-16，`feat/ffi-stage21`）**：回调形参支持容器——`Vec<T>` 按 C `const T* + int64_t len` 接收并深拷贝成 lx 自有 Vec，`&[T]`/`&mut [T]` 按 `const T*`/`T* + int64_t len` 构造借用切片视图（元素白名单同阶段 17）；覆盖顶层 fn/闭包/保活回调，C 返回函数指针形参、嵌套回调形参与回调返回位置仍拒容器；详见 `流星语言FFI阶段21设计-v1.md` 与教程 23.6/23.7。
> **FFI 阶段 22 进展（2026-12-16，`feat/ffi-stage22`）**：回调与 C 返回函数指针的返回位置支持 `str`——C ABI 为 NUL 终止 `const char*`：lx 回调返回时 malloc 拷贝交 C 释放，C 函数指针返回经 trampoline 拷贝成托管 `lx_str`（NULL 视为空串）；`&str` 返回仍 `LX0321`；详见 `流星语言FFI阶段22设计-v1.md` 与教程 23.6/23.7。
> **FFI 阶段 23 进展（2026-12-16，`feat/ffi-stage23`）**：纯标量 struct 字段放宽包含嵌套纯标量 struct（深度上限 16 防递归），按值传参/返回、容器元素、回调参数/返回与变参额外实参一并生效；含 `str`/容器/引用字段仍 `LX0321`；详见 `流星语言FFI阶段23设计-v1.md` 与教程 23.1/23.7。
> **FFI 剩余边界拍板（2026-12-18，`docs/ffi-remaining-boundary`）**：`Map`/`Set` 直接映射与 C 返回切片从「缺口」移入《流星语言FFI剩余边界-v1》§3「已拍板不放开」——前者 C 侧无标准布局（拢成键值数组后自行建表），后者借用视图生命周期无法在 FFI 边界表达（C 返回数组统一走 `Vec<T>` 或 `Ptr<T>` + 长度）；`sema.rs` 返回分支的切片 `LX0321` 文案与 `&str` 拆开诊断。

## 23.1 闭包与类型系统

- 闭包环境中包含引用字段时，结构体复制的具体语义。
- 闭包消耗环境的特殊场景及对应静态分析规则。
- 闭包与 FFI 的交互方式。
- 闭包类型的泛型和类型推导规则。

## 23.2 闭包并发

- 线程安全类型约束的具体语法。
- 原子类型和同步原语。
- 跨线程传递闭包的具体规则。
- 多线程调用同一可变闭包的静态检查规则。

## 23.3 函数 ABI

- `LxFunction` 最终内存布局。
- 参数与返回值的统一传递约定。
- 函数指针的具体 C 类型生成策略。
- FFI 函数指针兼容方案。
- 泛型函数与闭包的 ABI 交互。

## 23.4 GC Runtime

- Size Class 最终尺寸表。
- 大对象分配阈值。
- 对象头具体布局。
- Mark Bitmap 或其他标记元数据结构。
- 空闲块管理策略。
- GC 增长比例和最小增长空间的最终参数。
- 分配失败时的处理机制。
- GC 元数据自身的内存管理方式。

## 23.5 多线程 GC

- Safepoint 的具体实现。
- 线程阻塞期间的 GC 协议。
- FFI 线程注册和注销协议。
- 线程退出时 Root Stack 清理。
- GC 请求协调机制。
- Root Registry 的并发访问方案。
- 线程状态与寄存器状态处理。

## 23.6 生命周期与借用

- 闭包环境内部引用字段的生命周期推导。
- 可变引用捕获与重借用的完整交互规则。
- 多个嵌套闭包共享可变环境时的借用分析。
- 环境字段动态索引的借用粒度。
- 闭包环境提升与引用身份的完整实现规则。

> **Patch-01（P1-08）：** 本清单缺少 Patch-01 暴露的四项——重入与别名、被引用变量随环境提升、寄存器根、非内存资源释放。见 §24.8。

---

# 24. v0 决议修订（Patch-01）

本节记录 Patch-01 对前文的修订。**修订条款优先于前文对应条款**，前文未提及的内容继续有效。

| 编号 | 主题 | 受影响章节 |
|---|---|---|
| P1-01 | 可变闭包：环境共享、句柄唯一 | §5.2、§5.3、§6、§7 |
| P1-02 | 函数类型 `mut` 标记 | §2.3、§5.1 |
| P1-03 | 提升即移动（referent promotion） | §4.1、§12 |
| P1-04 | Safepoint 寄存器根协议 | §18.2、§22.2 |
| P1-05 | 顶层可变变量 | §3.1、§8.1 |
| P1-06 | 非内存资源释放（`defer`） | 新增 |
| P1-07 | 运行时参数与小项 | §19.2、§20.2 |
| P1-08 | 新增待定事项 | §23 |
| P1-09 | 嵌套闭包返回的线性移交 | §7、§24.1 |

## 24.1 P1-01 可变闭包：环境共享，句柄唯一

**问题。** §5.3 要求调用期间对捕获环境建立排他性 `&mut` 借用；§6 又允许闭包值自由复制并共享同一环境。两者同时成立就是别名 `&mut`：

```lx
let c1 = create_counter()
let c2 = c1
c1()   // 通过 c1 建立 &mut
c2()   // 通过另一个存活别名再次 &mut 同一环境
```

若闭包体内经间接调用回到自身，还会出现嵌套 `&mut`（重入）。静态借用检查面对可复制句柄无法证明唯一性；引入运行时借用标志又违反 §5.3 的禁止条款。因此必须在复制规则上作取舍。

**修订。**

1. 纯读闭包（只读捕获）与无捕获闭包保持 §6：可自由复制，共享环境，调用只需共享借用。
2. 含可变捕获的闭包（下称可变闭包）在类型上带 `mut` 标记（§24.2），其值**不可复制**（non-Copy）：可以移动、可以 `&mut` 借出、可以作为返回值交出，但不能隐式产生第二个句柄。
3. **唯一性传播**：同一可变环境在任意时刻只允许存在一个可调用句柄。需要第二处使用时只能转移所有权，不允许复制。
4. **环境身份不变**：移动后新旧句柄指向同一个环境对象，不存在状态分裂。§6“不复制捕获环境中的实际状态”继续成立。
5. **调用规则**：从 `let` 绑定直接调用仍然合法（§5.2 的 Call 决议保留）。可变性属于环境，独占性由句柄唯一性保证；借用检查器在调用表达式内建立环境独占借用，作用域限定在该调用。绑定是否 `let mut` 只决定能否对句柄变量重新赋值，与调用无关。
6. **唯一性不因返回而破缺**：函数返回可变闭包时交出唯一所有权；嵌套场景中，中间闭包每返回一个内层闭包即视为一次移交，交出后不得再返回第二个指向同一可变环境的闭包。违反则报错，不做运行时检查。移交细则与例外见 §24.9。
7. **重入安全**：调用链间接回到同一句柄时，环境已被独占借用，借用检查阶段直接报错。

修订后的 §6 示例：

```lx no-run
// 设计草案：§24.2 的 `fn mut` 标记已进类型系统，但 `&mut fn mut(...)` 的调用与可变捕获句柄仍报 LX0245

fn create_counter(): fn mut(): i32 {
    let mut count = 0

    return () => {
        count += 1
        return count
    }
}

fn bump(c: &mut fn mut(): i32): i32 {
    return c()
}

fn main() {
    let counter = create_counter()

    print(counter())            // 1
    print(counter())            // 2

    // 交给别人使用时借出唯一访问权，作用域结束即归还
    print(bump(&mut counter))   // 3
    print(counter())            // 4
}
```

不再合法：

```lx
let counter2 = counter
// error[LX0101]: mutable closure value cannot be copied;
//                move it or borrow it with &mut
```

类型语法说明：`fn mut(): i32` 表示“会修改捕获环境、返回 `i32` 的闭包”。`fn(): i32 mut` 与之等价，但因与返回类型相邻、解析易歧义，最终采用 `fn` 后置标记的形式。

## 24.2 P1-02 函数类型增加 `mut` 标记

**问题。** 单一形式 `fn(...): T` 不区分调用是否修改捕获环境。于是间接调用点无法判断是否需要独占借用，并发检查与去虚拟化也失去依据。

**修订。**

```lx
fn(i32, i32): i32        // 普通函数、无捕获闭包、只读捕获闭包
fn mut(i32, i32): i32    // 含可变捕获的闭包
```

规则：

1. 标记是类型的一部分，两个方向都不做隐式转换：`fn(...)` 不能当 `fn mut(...)` 调用，`fn mut(...)` 也不能赋给 `fn(...)`。
2. 判定依据是捕获集合：只要含可变捕获（含 §7 的传递捕获），类型必须带 `mut`。
3. 按 §10，无捕获闭包退化为普通函数，类型永远是不带标记的 `fn(...)`。
4. 用户可见的函数类型仍只有 `fn(...)` 一种，不引入 `Fn`/`FnMut`/`FnOnce` 之类的名字或 Trait。
5. 借用位置写作 `&mut fn mut(...)`，读作“对可变闭包句柄的可变借用”。

## 24.3 P1-03 提升即移动

**问题。** §4.1/§12 只写“把环境提升到 GC 堆”。但捕获形式为 `&x`、`&mut x` 时，需要提升的不只是环境对象，还有被引用变量 `x` 的存储本身。若把栈副本留在原地，提升后同一变量存在两份状态，旧地址上的引用悬空，违反“不得改变变量身份”。

**修订。**

1. 提升定义为**存储位置迁移**，不是复制：变量从栈槽迁入新的托管对象（v0 采用变量级提升，`x` 成为单字段堆对象，形如 `LxBox<T>`），原栈槽立即失效。
2. 迁移后所有指向旧栈槽的引用、借用、指针作废。这是编译期可诊断的语义变化，不要求运行时修补。
3. 编译器在捕获分析阶段产出“随环境提升的变量集合”（referent promotion set），并以一次原子改写写入 MIR。
4. 同一变量被多个闭包以 `&mut` 捕获、且至少一个逃逸时，只允许一个环境拥有它，其余闭包持有指向该环境的引用；禁止各自提升出独立副本。
5. 违反上述约束报错，不做隐式复制。

```lx
fn make(): fn(): i32 {
    let mut x = 1
    let a = &mut x
    return () => x + 1
}
```

```text
error[LX0102]: promoted variable `x` is still borrowed by `a`;
               the stack slot dies when `x` moves to the heap
```

## 24.4 P1-04 Safepoint 的寄存器根协议

**问题。** §18.2 要求线程“保存必要状态”。但 C Backend 的寄存器分配由 C 编译器决定，活跃的托管引用若只存在于寄存器，GC 扫 Root Stack 时看不到，对象会被误回收。

**修订（实现约束，不改变语言层语义）。**

1. 每个 safepoint 前，把当时活跃的全部托管引用写入对应 Root Slot；safepoint 后从 slot 读回。
2. Root Slot 必须声明为 `volatile`，防止 C 编译器把“只写不读”的写入删除。
3. 写入集合与读回集合必须一致，由 Root Liveness Analysis 给出；safepoint 之后不再使用的引用不写。
4. safepoint 快速路径只读一个线程局部标志，不写 root slot。

```c
typedef void* lx_root_t;

/* 每个 safepoint 前：活跃引用落盘 */
lx_root_t volatile r_env = env;
lx_root_t volatile r_fn  = fn.function;

lx_gc_safepoint();

/* safepoint 后：从 slot 读回，使用期间不得被优化掉 */
env         = r_env;
fn.function = r_fn;
```

**实现补充（返回临时量保活）。** 表达式中的临时返回值（例如 helper 返回的 `str`/`Vec`/结构体）在函数返回边界执行 `lx_gc_scope_pop` 后会退出被调函数的根栈；调用方若把它暂存在结构体字面量字段、函数实参或数组/元组元素里，后续字段/实参求值触发 GC 时该临时量尚未进入任何已登记栈槽。运行时因此在返回前用 `lx_gc_set_ret` 记录返回值位型，`lx_gc_scope_pop` 恢复 keep/top 后按 GC 堆地址范围扫描返回值并把堆指针（含切片等内部视图指针）重新追加到外层 keepbuf，返回完成后再 `lx_gc_clear_ret`；C 后端 `gen_return` 的所有返回路径统一配对调用。

## 24.5 P1-05 顶层可变变量

**问题。** §3.1、§8.1 示例使用顶层 `mut count = 0`，等于无约束的全局可变状态，与 §8“普通闭包默认不能跨线程共享可变捕获环境”冲突。

**修订。**

1. 顶层声明统一写作 `let mut name = expr`；裸 `mut x = ...` 不再合法。
2. 顶层 `let mut` 产生全局可变量，默认线程受限：只能在其所属线程初始化与访问；跨线程访问须走 §8 尚未定稿的同步原语或原子类型。
3. 顶层可变量若被逃逸闭包捕获，按 §4 提升并纳入 Global Root Registry。
4. §8.1 示例中的 `mut count`、`mut name` 位于函数作用域或代码块内，视为局部变量，不构成全局状态，语义不变（写法同步改为 `let mut`）。

**实现现状（SPEC-CORE v0.81）。** 顶层 `let` / `let mut` 已按上述口径落地为可寻址全局变量：真实静态存储、运行期初始化拓扑排序（循环依赖 `LX0373`）、`&`/`&mut` 稳定地址、不可变写入 `LX0204`、非 Copy 移出 `LX0374`、非法槽类型 `LX0372`、初始化/线程归属运行期检查、GC 全局根槽扫描；`let` 不可变全局初始化后可跨线程读，`let mut` 全局归属初始化线程。详见 `SPEC-CORE.md` §10 第 6 条。

## 24.6 P1-06 非内存资源释放

**问题。** 本文定位为系统编程语言，但内存全由 GC 管理且不公开手动回收。文件句柄、锁、socket 若无确定性释放，长跑程序必然耗尽资源，与“系统编程语言要求的可预测性”矛盾。

**修订。**

1. 内存资源：仍只由 GC 管理，符合 §13。
2. 非内存资源：引入 `defer` 语句，按词法作用域建立、逆序执行，正常退出与提前 `return` 都执行。
3. 被 `defer` 的调用不得与返回值的借用冲突：借用检查保证 defer 体在作用域结束点执行时，返回值要么已确立所有权，要么已移交。
4. 不引入 `Drop`、析构函数或 finalizer，避免把资源释放与 GC 回收时机耦合。结构体持有的资源用显式 `close()` 处理。
5. FFI 边界：外部库分配的内存不属于托管堆，必须在 `defer` 中释放，不能依赖 GC。

```lx
fn read_config(path: str): str {
    let f = open(path)
    defer f.close()
    return f.read()
}
```

## 24.7 P1-07 运行时参数建议

以下为取值建议，不改变 §19/§20 的决议本身。

| 项目 | v0 建议值 |
|---|---|
| 最小 size class | 16 B |
| 递增比例 | 约 1.25 倍 |
| 最大 size class | 512 B |
| 中等对象 | 512 B – 32 KiB，按页分配 |
| 大对象 | 超过 32 KiB，独立 mmap/munmap |
| 对齐 | 16 B（覆盖 arm64 与 x86-64 的最小对齐） |
| GC 阈值比较口径 | 已提交字节，不是存活字节 |
| `G` / `M` 初值 | 0.5 / 16 MiB，可在 0.25 到 1.0 之间按分配速率调整 |
| 堆上限 | 支持配置 RSS 上限，逼近时强制 GC，仍不足则终止（panic） |
| 分配失败 | 先 GC 重试一次，再失败 `panic("out of memory")` 终止，不做 unwinding；与 `SPEC-CORE.md` §13 对齐 |
| 阻塞点 | 新增 `lx_gc_blocking_enter()` / `lx_gc_blocking_exit()`，包住外部 I/O、FFI、锁等待；进入后该线程 Root Stack 视为稳定，GC 不等待它。**已实现**：enter 调 `lx_gc_mark_waiter()`，exit 先 `lx_gc_unmark_waiter()` 再减阻塞计数；codegen 对每次 `extern fn` 调用自动包 enter/exit（实参与 borrow 实参 keep 在 enter 之前） |

## 24.8 P1-08 新增待定事项

以下问题在 Patch-01 过程中暴露，§23 未覆盖，正式加入待定清单：

1. 已移交字段在返回方只读访问的跨线程条件（与 §8 的线程安全约束联动）。
2. 循环中的提升：同一声明在多轮迭代里被不同闭包捕获时，提升对象的合并与复用规则。
3. `fn mut` 与泛型、高阶函数的类型推导：`fn mut(T): U` 作为泛型参数的子类型关系。
4. `defer` 与返回借用、`&mut` 返回值的交互细节。
5. `volatile` root slot 在 ARM64 上的内存序与编译器屏障要求。
6. GC 堆上限与 RSS 联动、强制 GC 的判定时机。
7. 弱引用与缓存场景（v1 后再考虑，v0 明确不支持）。

## 24.9 P1-09 嵌套闭包返回：隐式线性移交

**问题。** P1-01 规定了“同一可变环境只能有一个可调用句柄”，但没有回答两件事：嵌套场景下**如何**产生第二个句柄，以及被移交之后返回方还能做什么。只留一句原则，实现会各自给出不同判定，用户也不知道 §7 的场景该怎么写。

**备选与取舍。**

| 方案 | 问题 |
|---|---|
| A 显式 `take` / `consume` | 要新增用户语法；`take` 的粒度是捕获集合而非单个值，定义困难；把所有权问题转嫁给用户纪律，与“不写捕获列表、语言层统一”冲突 |
| B 隐式线性移交（采用） | 无需新语法、无需运行时借用标志，检查成本等价于“不能从 `&mut self` 移出值”；只需两条细则避免误伤 |
| C 禁止一切多次返回 | 连同“每次调用新建状态后返回”的合法工厂模式一起禁掉，§7 的常见用法全部不可用 |

**修订。**

1. **移交在逃逸点自动发生。** 内层闭包作为返回值离开当前调用帧时，它实际访问的可变捕获字段的所有权随之转移给内层闭包；返回方对这些字段的句柄降为只读，可继续读取，不可修改、不可再移出。
2. **转移粒度是字段。** 单位不是整个环境，而是 §8.1 的字段级路径。中间闭包持有多个可变捕获时，移交其中一个字段不影响其余字段。
3. **每次调用新建的状态不受限制。** 在中间闭包本次调用内部新建的可变变量（包括内层闭包体内部新建的），属于该次调用特有的环境，随该次返回值一起逃逸，不构成“重复移交”。工厂模式与迭代器适配器继续合法。
4. **重复返回同一预存状态报错。** 中间闭包第二次返回指向已被移出字段的闭包，是编译错误，不做运行时检查。诊断码 `LX0103`。
5. 已移交字段仍可在返回方只读访问（§8.1 共享借用），但只读句柄不得跨线程共享，除非底层类型满足 §8 的线程安全条件。
6. 需要多次返回并共享同一可变状态，属于 §8 并发原语的范畴；v0 不提供 `Rc<Cell>` 之类的运行时容器，也不放宽本条。

示例，合法的一次性移交：

```lx
fn create_counter(): fn mut(): fn mut(): i32 {
    let mut count = 0
    return () => {
        return () => {
            count += 1
            return count
        }
    }
}

let mid = create_counter()
let c = mid()        // count 的所有权移交给 c
print(c())           // 1
```

```lx
// 非法：第二次返回试图再次交出 count
let x = mid()        // error[LX0103]: mutable capture `count`
                     // was already moved out by a previous return
```

**实现要点。** 借用检查器为每个闭包值维护“已移出字段集合”（move-out set），在返回语句处做并集，在调用点检查捕获需求是否与该集合相交。该集合与 §24.3 的 referent promotion set 同源计算，不额外增加一遍分析。

**建议下一步。** 本文件目前是“闭包 + GC”子系统规范。继续细化 GC 之前，应先冻结最小核心三件套：语法全集、类型系统（struct/enum/泛型/字符串与数值类型）、所有权与移动语义；否则 P1-01、P1-02 与 P1-09 的规则缺少类型系统落点。

---

# 附录 A：正式设计决议汇总

| 设计项目 | 正式决议 |
|---|---|
| 闭包语法 | `(args) => ...`、`fn(args) {}` |
| 返回类型标记 | `:` |
| 捕获策略 | Auto |
| 闭包逃逸 | Promote |
| 可变捕获调用 | Call |
| 函数与闭包类型 | Unified |
| 闭包复制 | Shared Environment |
| 嵌套捕获 | Transitive Capture |
| 并发安全 | Strict Borrow Checking |
| 用户层函数类型 | 只保留 `fn(...)` |
| 可变环境借用 | 调用期间独占借用 |
| 环境借用粒度 | Field-level Borrowing |
| 环境布局 | Single Contiguous Environment |
| 字段布局 | Automatic Environment Layout |
| 只读环境复用 | Auto |
| 环境回收 | Pure Tracing GC |
| 无捕获闭包 | 自动退化为普通函数 |
| 函数值表示 | 函数指针 + 环境指针 |
| 调用优化 | Automatic Call Optimization |
| 环境分配 | Automatic Environment Allocation |
| GC 算法 | Tracing GC |
| 第一版回收算法 | Non-moving Mark-Sweep |
| GC 精度 | Precise GC |
| GC 执行模式 | Stop-the-World |
| GC 描述符 | Compile-time Static Generation |
| GC 分配接口 | Unified Typed Allocation |
| 对象初始化 | Zero Initialization |
| 初始化保护 | GC Root Stack |
| Root Stack | Thread-local Root Stack |
| 全局根管理 | Global Root Registry |
| 线程暂停 | Compiler-inserted Safepoint |
| GC 触发 | Allocation Threshold |
| 阈值调整 | Live Heap Proportional Growth |
| 手动 GC | 不向普通用户公开 |
| 内存分配器 | Size-Class Allocator |
| Size Class 策略 | Fixed Size Classes |

# 附录 A.1：Patch-01 修订决议

| 设计项目 | Patch-01 决议 |
|---|---|
| 纯读闭包与无捕获闭包 | 保持可复制、共享环境（§6 原义） |
| 可变闭包复制 | 禁止（non-Copy），只能移动或 `&mut` 借出 |
| 可变环境句柄 | 任意时刻唯一可调用句柄，第二个句柄只能通过移交获得 |
| 可变闭包调用 | 不要求绑定声明 `mut`（§5.2 保留） |
| 函数类型 | `fn(...)` 与 `fn mut(...)` 两态，仍不引入 Trait |
| 逃逸提升 | 提升即移动，含被引用变量迁移，旧引用与栈槽作废 |
| 嵌套闭包返回 | 逃逸点自动线性移交，粒度为字段；同一次调用内新建的状态可随返回值逃逸 |
| Safepoint | 活跃引用写入 `volatile` root slot 并读回，写入集合由活跃性分析决定 |
| 顶层可变量 | `let mut` 声明，默认线程受限 |
| 非内存资源 | `defer` 逆序释放，不引入 Drop 与 finalizer |
| Size Class | 16 B 起、约 1.25 倍递增、512 B 止、16 B 对齐 |
| GC 阈值 | 与已提交字节比较；`G = 0.5`、`M = 16 MiB` |
| 分配失败 | 先 GC 重试一次，再失败 `panic` 终止（v0.3 与 SPEC-CORE 对齐） |

# 附录 B：设计原则总结

Liuxing 的闭包系统采用统一函数类型、自动捕获、自动生命周期管理和共享环境模型。

Liuxing 的第一版 GC 采用精确、非移动式、Stop-the-World Mark-Sweep，通过编译器静态生成的类型描述符和显式 Root Stack 实现安全的 C Backend 垃圾回收。

二者共同遵循以下原则：

**用户负责表达程序意图，编译器负责静态分析与优化，Runtime 负责自动内存管理。**

最终目标是让 Liuxing 同时拥有现代高级语言的表达能力，以及系统编程语言所要求的性能、可预测性和底层控制能力。
