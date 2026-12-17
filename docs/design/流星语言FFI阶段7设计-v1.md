# 流星语言 FFI 阶段 7 设计 v1：保活回调的 C `void *userdata` 透传

> 本文件是**设计稿**，承接 `流星语言FFI阶段6设计-v1.md` 明确留出的 `void *userdata` 边界。
> Liuxing/C 片段用 `text` 围栏，不参与 `lx check` 编译校验。基线：阶段 0–6 已落地、
> `Ptr<T>` 路线已拍板方案 C（不透明句柄，不引入 `unsafe`/解引用/算术/下标），
> FFI 集成测试 39 例全绿。

## 0. 结论摘要

C 库常见注册模式 `register(cb, void *userdata)`：C 保存回调指针和 userdata，回调触发时把同一个
`void *` 原样传回给回调。阶段 6 的保活句柄解决了「闭包状态跨调用/跨线程存活」，但 C 侧拿不到
与句柄关联的 userdata 指针，调用方只能传 `null` 或在 C 适配层用全局变量绕。

本阶段新增一个内建函数，不改变 C 回调签名匹配规则，也不改动阶段 6 的保活池槽与适配器：

- `ffi_cb_userdata(handle: FfiCallback<fn(...): ...>) -> Ptr<()>`：返回该保活槽对应的
  C `void *userdata` 令牌，存活期间**非空、稳定、不同存活句柄互异**，随 `ffi_cb_release` 失效。
- lx 回调签名仍按 C 原型**完全一致**地写出 `Ptr<()>` userdata 形参（可在末尾/开头/任意位置，
  多个 `Ptr` 亦可）；阶段 6 的保活适配器本来就会把 C 传入的全部实参按序转给 lx 闭包，因此
  C 回调收到的 `void *` 会原样进入闭包的 `Ptr<()>` 形参，闭包可以忽略它或用来做身份匹配/回传。
- 不做「自动省略 userdata 尾参」的隐式适配：保持 lx FFI 一贯的「回调签名与 C 原型逐项一致」规则，
  避免额外生成一套省略版适配器，也让 userdata 在任意位置都自然支持。

## 1. API 语义

### 1.1 `ffi_cb_userdata(handle)`

- 实参：`FfiCallback<...>` 句柄；sema 用 `read_arg_expect` **只读不移动**（取令牌后仍可把句柄传给
  `extern fn` 回调形参或交给 `ffi_cb_release`）。
- 返回：`Ptr<()>`（C 侧 `void *`）；令牌是指向保活池固定令牌数组槽位的真实地址：
  - 句柄对应的池槽使用中时：非 `NULL`；
  - 同一句柄重复调用返回同一地址；
  - 同时存活的不同句柄（不同槽位）返回不同地址；
  - 句柄释放后令牌失效；槽被后续 `ffi_cb_keep` 复用时复用该槽的令牌地址（C 侧仍必须在
    `ffi_cb_release` 前取消注册并停止保存回调指针与令牌，与阶段 6 契约一致）。
- 错误码：实参个数不为 1 报 `LX0210`；实参不是 `FfiCallback` 句柄报 `LX0332`；
  `ffi_cb_release` 之后再用句柄报 `LX0201`（阶段 6 Move 检查）。
- 适用范围：只有 `ffi_cb_keep` 返回的保活句柄有 userdata 令牌。直接传给 `extern fn` 的同步
  闭包/顶层 `fn` 没有句柄令牌，仍按普通 `Ptr<()>` 传 `null` 或调用方自己的 C 指针；需要 C 可
  长期持有的 userdata 身份时先用 `ffi_cb_keep` 转成保活句柄。

### 1.2 C 侧传参契约

- `extern fn` 的 userdata 形参类型为 `Ptr<()>`（或对应不透明标记 `Ptr<T>`），按阶段 2 的
  `Ptr` 所有权契约必须显式标 `borrow = ["data"]`（C 只持有不释放）或 `owned`（C 负责释放；
  池令牌是运行时静态内存，不应按 owned 交给 C 释放，推荐 `borrow`）；缺标注仍是 `LX0322`。
- 回调形参必须写出 C 原型的全部参数，包括 userdata 所在位置的 `Ptr<()>`（例如
  `fn(i32, Ptr<()>): i32` 或 `fn(Ptr<()>, i32): i32`）。签名字面不一致仍按 `LX0321` 拒绝。
- C 回调适配器（阶段 3/4/6 的顶层函数适配器、调用点静态槽闭包适配器、保活池适配器）已统一把
  `CTy::Ptr` 参数映射为 `void *` 并按序转发给 lx 函数/闭包；因此本阶段无需新增 C 适配器形态，
  只需在 `ffi_cb_keep` 闭包里带 `Ptr<()>` 形参并在注册时传 `ffi_cb_userdata(handle)`。

## 2. 实现

### 2.1 sema（`crates/lx/src/sema.rs`）

- 在 `ffi_cb_keep` / `ffi_cb_release` 内建分派之后新增 `ffi_cb_userdata` 分支：
  - 参数个数校验（`LX0210`，多余实参按 `expr_nc` 收尾避免级联噪声）；
  - `read_arg_expect(&args[0], None)` 只读取类型，不标 Move；
  - 类型必须是 `Ty::Named { name: "FfiCallback", .. }`，否则 `LX0332`；
  - 返回 `Ty::Ptr(Box::new(Ty::Unit))`（与 `Ptr<()>` 的注解类型兼容）。

### 2.2 codegen（`crates/lx/src/codegen.rs`）

- `peek_ty`：`ffi_cb_userdata` 返回 `CTy::Ptr(Box::new(CTy::Unit))`。
- 内建调用分派：生成 `lx_ffi_keep_cb_userdata((int64_t)(handle))`，返回同类型；
  参数个数错时输出 `NULL` 并报 `LX0210`。
- 运行时（紧接 `lx_ffi_keep_cb_release` 之后）：
  - `static unsigned char lx_ffi_keep_cb_tokens[LX_FFI_KEEP_CB_MAX];`（每槽 1 字节占位，
    仅借地址作为不可解引用的透明令牌）；
  - `static void *lx_ffi_keep_cb_userdata(int64_t id)`：范围检查后加
    `lx_ffi_keep_cb_mtx`，仅当 `lx_ffi_keep_cb_used[id - 1]` 为真时返回
    `(void *)&lx_ffi_keep_cb_tokens[id - 1]`，否则返回 `NULL`；解锁后返回。
  - 令牌不参与 GC 管理（不指向 GC 对象），不随槽释放清零或重新分配；释放/复用语义见 §1.1。

## 3. 契约与边界

- **释放顺序**：与阶段 6 相同，`ffi_cb_release` 前必须确保 C 侧已停止保存/调用回调函数指针与
  userdata 令牌（典型流程：先调用 C 侧 `unregister(cb, ffi_cb_userdata(cb))` 或 `clear()`，
  再 `ffi_cb_release(cb)`）。释放后 C 再调用旧回调指针会命中阶段 6 的空槽 panic 或调到复用槽的
  新回调；旧令牌地址也可能对应复用槽的新回调身份。
- **token 不可解引用**：`Ptr<()>` 仍是阶段 6 拍板的方案 C 不透明句柄，不引入 `unsafe`/解引用/
  算术/下标；令牌只用于 C 侧 `void *userdata` 的透明传递与身份比较。
- **不自动省略 userdata 形参**：lx 回调签名必须完整写出 `Ptr<()>` 参数，避免同一 C 回调形参
  在有无尾参之间产生隐式重载/歧义；如果 C API 的 userdata 在参数表开头或中间，按实际位置写即可。
- **明确不在本阶段范围**：
  - 把 C 裸函数指针（如 `get_cb()` 返回值）重新包回 `FfiCallback` 的 API 仍未做（C 返回函数
    指针仍按阶段 4 包装成普通 `lx_closure` 使用）。
  - 保活池仍固定 64 槽、无自动扩容/淘汰；无 `void *userdata` 到 lx 闭包环境的自动注入
    （闭包捕获状态与 C userdata 令牌是两条正交通道）。
  - `async`/`blocking` 回调、`Ptr` 解引用/算术/下标等既定边界不变；容器映射中的 `Vec<T>` 借用
    形参已由阶段 8 补齐（见 `流星语言FFI阶段8设计-v1.md`，仅形参、标量/Ptr/纯标量 struct 元素）。

## 4. 测试与文档

- `crates/lx/tests/ffi.rs` 新增阶段 7 测试（FFI 套件共 42 例）：
  - 正向 `stage7_userdata_token_roundtrips_through_c_callback`：令牌非空/重复取相同/不同存活句柄
    互异；`register(cb, ffi_cb_userdata(cb))` 后 C 回传，lx 闭包 `Ptr<()>` 形参判空并计算；
    C 侧保存的 userdata 与 lx 再取令牌相等。
  - 正向 `stage7_userdata_leading_parameter_and_cross_thread_gc`：userdata 在参数表首位
    （`fn(Ptr<()>, i32): i32`）同样透传；外部 pthread 线程在 main 线程 GC 压力后调用回调，
    带 userdata 令牌的回调仍返回正确结果。
  - 负向 `stage7_negative_diagnostics`：`LX0332`（非句柄）、`LX0210`（arity）、`LX0201`
    （release 后再取）、`LX0321`（保活闭包漏写 userdata 形参、签名不一致）。
- 示例 `examples/ffi/ffi_callback_userdata.lx`、回归夹具 `tests/core/ffi_callback_userdata.lx`；
  教程 23.6 新增「保活回调的 C `void *userdata`：`ffi_cb_userdata`」小节并更新 23.7 边界；
  `docs/design/DESIGN.md`、`流星语言FFI设计-v1.md` 追加阶段 7 进展；
  阶段 6 设计稿的 userdata 边界注明已由阶段 7 补齐。
