# 流星语言 FFI 阶段 6 设计 v1：闭包回调保活池（第二批）

> 本文件是**设计稿**，承接 `流星语言FFI阶段4设计-v1.md` 与 `流星语言FFI阶段5设计-v1.md`
> 留出的「闭包回调长期保存」边界。Liuxing/C 片段用 `text` 围栏，不参与 `lx check` 编译校验。
> 基线：阶段 0–5 已落地（`crates/lx/tests/ffi.rs` 34 例全绿）。第二批含两项：本稿的闭包回调保活池
> 与 `Ptr` 路线拍板（方案 C：维持不透明句柄，不引入 `unsafe`/解引用/算术/下标，读写走 C 适配层访问器；
> 本稿不动 `Ptr` 实现，`LX0326`/`LX0327` 不变）。

## 0. 结论摘要

阶段 4 的闭包回调走「调用点静态环境槽」：只在 `extern fn` 调用返回前同步调用安全，C 保存函数指针后
再次调用会悬垂/覆盖。本阶段新增显式保活机制，不改变同步回调路径：

1. **内建 API**：`ffi_cb_keep(cb) -> FfiCallback<fn(...): ...>` 把顶层同步非泛型 `fn` 或闭包登记进
   全局保活池；`ffi_cb_release(handle)` 释放池槽并摘掉闭包环境的 GC 永久根。
2. **线性句柄类型**：`FfiCallback<fn(...): ...>` 为 Move 值（不 Copy），只接受一个回调签名类型实参；
   `ffi_cb_release` 消费句柄，重复使用/释放由 Move 检查拦截（`LX0201`）。句柄可传给 `extern fn` 的
   回调形参（按签名校验，不移动句柄），不当作普通 lx `fn` 值使用（`LX0211`）。
3. **运行时保活池**：固定 64 槽，槽内保存 `lx_closure`（fn/env）与该槽对应签名族的 C ABI 适配指针；
   闭包 env 非空时登记进 GC 永久根表（`lx_gc_root_add`），跨调用返回、GC、外部线程都可达；池满时
   stderr 打印 panic 并 `abort()`；`ffi_cb_release` 清槽并 `lx_gc_root_remove`，槽可复用。
4. **每签名适配函数族**：按回调 `CTy::Closure` 签名去重生成 `lx_ffi_keep_cb_invoke_sX`、64 个槽号固定的
   C ABI 小包装 `lx_ffi_keep_cb_sX_sK`、适配指针表与 `lx_ffi_keep_cb_save_sX`；适配器保留阶段 3/4 的
   线程 enter/leave、GC scope、panic 屏障与 `str`/`&str` 参数拷贝。
5. **错误码**：`LX0332` 表示 `FfiCallback` 类型实参不是回调签名、`ffi_cb_keep` 实参不是 `fn`/闭包、
   `ffi_cb_release` 实参不是句柄；`LX0323` 拒绝 `async`/`blocking`/泛型顶层函数直接保活；
   `LX0321` 拒绝句柄签名与 extern 回调形参不匹配；`LX0238` 拒绝 `FfiCallback` 类型实参个数不对。

## 1. 语义与 API

### 1.1 `ffi_cb_keep(cb)`

- 实参：一个非泛型、非 `async`/`blocking` 的顶层 `fn` 裸名，或任意求值为 `fn(...): ...` 的闭包
  （闭包字面量/变量、捕获闭包、`fn` 可协变到 `fn mut`）。
- 返回：`FfiCallback<fn(...): ...>`，内部签名与实参回调类型一致。
- 顶层 `async`/`blocking` 或泛型函数直接传入报 `LX0323`（无期望签名可推断 / C 无法驱动状态机）；
  非回调类型报 `LX0332`；实参个数不等于 1 报 `LX0210`。
- `ffi_cb_keep` 求值时把闭包值写入运行时池槽，若 `env != NULL` 调 `lx_gc_root_add(env)`；
  因此闭包捕获变量在创建它的函数返回、源绑定离开作用域后仍然存活。

### 1.2 `ffi_cb_release(handle)`

- 实参：`FfiCallback<...>` 句柄；sema 以 Move 语义消费该值（不可 Copy，释放后再用报 `LX0201`）。
- 非句柄实参报 `LX0332`，实参个数不等于 1 报 `LX0210`。
- 运行时清空槽内闭包与适配指针、标记槽空闲；若槽内闭包 `env != NULL` 调 `lx_gc_root_remove(env)`。
- 重复释放的普通写法由 Move 检查拦截（`LX0201`）；若句柄经非 Copy 之外的方式未经过 sema 检查则不保证。

### 1.3 句柄传给 `extern fn` 回调形参

- sema 外部函数调用的回调实参检查继续只读不移动句柄（`read_arg_expect`）；若实参类型是
  `FfiCallback<T>`，比较 `T` 与期望回调类型 `Ty::Fn` 的 `render()`，不一致报 `LX0321`。
- 普通顶层函数/闭包实参路径不变：顶层函数直接生成/复用适配器，闭包走调用点静态槽（限同步）。
- `FfiCallback<...>` 是独立名义类型，不能直接传给普通 lx `fn(...)` 形参（`LX0211`），
  也不能像 `fn` 值那样写 `cb(x)` 调用（sema 不是可调用类型）。

## 2. 代码生成与运行时

### 2.1 sema

- `lower_ty_at` 识别 `FfiCallback<fn(...): ...>`：类型实参个数必须为 1（`LX0238`），
  类型实参必须是 `Ty::Fn { .. }`（否则 `LX0332`），结果表示为
  `Ty::Named { name: "FfiCallback", args: vec![Ty::Fn{..}] }`。
- 复制分类中 `FfiCallback` 归 `Class::Move`（线性值，禁止隐式复制）。
- 内建调用 `ffi_cb_keep` / `ffi_cb_release` 在 `call` 分派中先行处理（同 `last_error`/`yield_now` 位置），
  实参求值走 `read_arg_expect` / `expr`：`keep` 只读不移动回调实参，`release` 按 Move 消费句柄。

### 2.2 codegen

- `cty_of` 把 `FfiCallback` 映射为 `CTy::I64`（句柄即池槽号，1 起，0 无效）；`peek_ty` 对
  `ffi_cb_keep` 返回 `CTy::I64`、`ffi_cb_release` 返回 `CTy::Unit`。
- `ffi_cb_keep` 生成
  `__extension__ ({ lx_closure _kcN = <closure>; lx_ffi_keep_cb_save_sX(_kcN); })`，
  其中顶层函数实参经 `closure_arg_value` 包装成 `lx_closure`；签名族 `sX` 由
  `ensure_ffi_keep_cb_sig(&CTy::Closure{..})` 去重分配。
- `ffi_cb_release` 生成 `lx_ffi_keep_cb_release((int64_t)(handle))`。
- `emit_extern_call` 回调实参分支：`is_top_level_fn_cb` 仍直接走 C 符号/顶层适配器；其余实参先求值，
  若结果 `CTy::I64`（即保活句柄），落临时 `int64_t _ffi_kcbN = ...`，以
  `(ret (*)(C参数...))lx_ffi_keep_cb_ptr(_ffi_kcbN)` 作为实参——不占用调用点静态槽、不额外
  `lx_gc_keep`；否则沿用阶段 4 静态槽闭包路径。
- `emit_ffi_keep_cb_sig` 在输出阶段（静态槽声明之后、lambda 前向声明之前）为每个签名字族生成：
  - `static ret lx_ffi_keep_cb_invoke_sX(int64_t _cb_id, C参数...)`：线程 enter/leave、GC scope
    push/pop、panic `setjmp` 屏障、`str`/`&str` 参数 `lx_ffi_str_copy`；从槽读闭包
    `lx_closure _c = lx_ffi_keep_cb_load(_cb_id);`，若 `_c.fn == NULL` 打印
    `panic: FFI 保活回调句柄无效或已释放` 并 `abort()`；按签名调用 `_c.fn(_c.env, ...)`；
  - N = 64 个固定槽号小包装 `static ret lx_ffi_keep_cb_sX_sK(C参数...)`，转发
    `lx_ffi_keep_cb_invoke_sX(INT64_C(K+1), ...)`；
  - 适配指针表 `lx_ffi_keep_cb_adapters_sX[64]` 与
    `lx_ffi_keep_cb_save_sX(lx_closure c)`（reserve 槽 → bind 适配指针 → 返回槽号）。

### 2.3 运行时（C 生成代码固定段）

- `#define LX_FFI_KEEP_CB_MAX 64`，全局 `lx_closure lx_ffi_keep_cb_slots[64]`、
  `void *lx_ffi_keep_cb_adapters[64]`、`int lx_ffi_keep_cb_used[64]` 与互斥锁
  `pthread_mutex_t lx_ffi_keep_cb_mtx`。
- `lx_ffi_keep_cb_reserve(c)`：加锁找第一个空闲槽并标记使用、写槽与清空适配指针；无空槽则 stderr
  打印 `panic: FFI 回调保活池已满（最多 64 个，请先释放不再使用的 ffi_cb_release 句柄）` 并
  `abort()`；解锁后若 `c.env` 非空调用 `lx_gc_root_add(c.env)`。
- `lx_ffi_keep_cb_bind(id, adapter)` / `lx_ffi_keep_cb_ptr(id)` / `lx_ffi_keep_cb_load(id)` 都在锁内
  访问槽表；`load` 对无效/空闲槽返回空闭包 `{0}`。
- `lx_ffi_keep_cb_release(id)`：锁内清空槽、清空适配指针并取出原闭包，解锁后对原闭包 `env` 调
  `lx_gc_root_remove(env)`。
- 永久根表 `lx_gc_proots` 由 GC `mark_all` 扫描，因此池槽内闭包环境在 GC 下存活；外部线程调用时
  适配器 `lx_ffi_thread_enter` 自动登记线程，`lx_gc_scope_push` 提供本次调用临时根。

## 3. 契约与边界

- **释放顺序契约**：`ffi_cb_release` 前必须保证 C 侧已停止保存/调用该函数指针，且没有并发回调正在
  使用该槽。释放后 C 侧再调用旧函数指针是无效用法：若槽仍空闲，适配器检测到空闭包并 panic
  `FFI 保活回调句柄无效或已释放`；若槽已被新 `ffi_cb_keep` 复用，则会取到新槽内容（可能签名不同），
  编译器无法追踪 C 侧保存的裸函数指针。
- **池容量**：64 个槽由所有回调签名共享；池满时直接中止（不做自动扩容或回收最旧槽），避免静默丢弃
  保活回调。需要更多长期回调时应在 lx 侧分批使用并及时 `ffi_cb_release`，或改用 C 侧带用户数据指针的
  接口（本阶段不做 `void *userdata` 绑定）。
- **生成代码体积**：每个新出现的回调签名生成 64 个小包装函数与 64 项适配表；当前测试签名少，
  体积可接受；若后续签名种类显著增长，可把 64 个包装收敛为按槽分派表（当前未做）。
- **明确不在本批范围**：
  - `Ptr<T>` 解引用/算术/下标：**已拍板（2026-12-16，方案 C）维持禁止**——`Ptr<T>` 只作不透明句柄，
    不引入 `unsafe` 块、解引用、指针算术或下标（`LX0326`/`LX0327` 保持不变）；需要读写指针指向的
    C 内存时，在 C 适配层写访问器函数（接收 `Ptr<T>` 或对应句柄参数，在 C 内访问字段/数组并把结果
    按标量/结构体/字符串契约返回），lx 侧只传句柄和长度。该路线与 MoonBit 的 `#external` 不透明
    句柄 + C wrapper 做法一致：原始指针操作留在 C 侧，lx 侧不开放裸指针访存。若后续出现必须由
    lx 侧直接扫描/修改 C 数组的场景，再单独重新提案（届时另行评估最小 `unsafe` 方案）。
  - `async`/`blocking` 回调仍 `LX0323`（C 无法驱动 lx 状态机）。
  - 字符串/容器自动类型映射仍不做；`extern fn` 声明本身仍不支持泛型参数。
  - C 返回函数指针的返回位置 `fn mut(...)` 仍拒 `LX0321`。
  - 不提供 `void *userdata` 透传或把裸函数指针从 C 重新包回 `FfiCallback` 的 API
    （前者已由阶段 7 的 `ffi_cb_userdata` 补齐，见 `流星语言FFI阶段7设计-v1.md`；后者仍未做）。

## 4. 测试与文档

- 集成测试 `crates/lx/tests/ffi.rs` 新增阶段 6 正向 4 例 + 负向 11 例（共 39 例）：
  - 捕获闭包经 `make_adder` 返回保活句柄，多句柄同调用点、GC 压力（`LX_GC_THRESHOLD=8192` +
    5000 轮模板字符串）后 C 再次调用仍返回正确的捕获值；
  - 保活句柄注册后由 C 外部 pthread 线程调用，main 线程 GC 压力期间仍有效；
  - `str` 回调签名（`const char* + int64_t` 拷贝适配）、80 次创建/释放复用超过 64 槽、顶层 `fn` 保活；
  - 保活回调内 panic 经 panic 屏障打印并 abort；
  - 负向：`LX0332`（非回调、release 非句柄、`FfiCallback<i32>`）、`LX0210`（arity）、`LX0323`
    （async/泛型顶层函数）、`LX0201`（重复 release 移动）、`LX0321`（句柄签名不匹配）、`LX0238`
    （类型实参个数）、`LX0211`（句柄当普通 fn 值传参）。
- 示例 `examples/ffi/ffi_callback_keep.lx`、回归夹具 `tests/core/ffi_callback_keep.lx`；教程 23.6/23.7 同步；
  `docs/design/DESIGN.md` 与 `流星语言FFI设计-v1.md` 追加阶段 6 进展。
