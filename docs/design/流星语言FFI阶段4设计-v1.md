# 流星语言 FFI 阶段 4 设计 v1：补完 v1 边界

> 本文件是**设计稿**，承接 `流星语言FFI设计-v1.md` 与 `流星语言FFI阶段3设计-v1.md` 中明确留到后续的边界项。
> 文中 Liuxing 片段用 `text` 围栏，C 片段用 `c`/`text` 围栏，不参与 `lx check` 编译校验。
> 基线：阶段 0–3 已落地（`crates/lx/tests/ffi.rs` 24 例全绿）。本稿定阶段 4 的实现口径。

## 0. 结论摘要

阶段 4 把此前文档中标注“暂不支持”的 FFI 边界按可落地、可回归的范围补齐：

1. **`extern type Name;`**：外部不透明类型声明，只作 `Ptr<Name>` 的类型标记，不生成 C typedef；
   直接当值类型报 `LX0328`，缺分号 `LX0316`，与 struct/enum/type alias 重名 `LX0231`，可 `pub`。
2. **`null` 字面量与 `Ptr<T>`**：`null` 只在期望类型为 `Ptr<T>` 时成立（`let p: Ptr<FILE> = null`、
   `Ptr` 形参、`p == null` / `null != p`、`null as Ptr<T>`）；无法推断类型报 `LX0329`。
   `Ptr<T>` 与整数可显式互转（`p as usize` / `addr as Ptr<T>`），不同 `Ptr` 标记也可显式互转；
   `as` 按值消费 `Ptr`（P8：`Ptr` 不 Copy），仍不解引用、不算术、不下标。
3. **extern 返回 `str`（P4 方案 A）**：C 侧返回 NUL 终止 `const char*`，调用返回并退出阻塞点后
   `lx_ffi_str_cstr` 用 `strlen` + `lx_ffi_str_copy` 拷贝进托管堆，`NULL` 映射为空串 `""`；
   返回 `&str` 等引用仍报 `LX0321`。
4. **C 返回函数指针给 lx**：`extern fn f(): fn(...): ...` 支持；C 原型按返回函数指针的声明发射
   `extern Ret (*f(params))(fnparams);`。调用点用按签名缓存生成的 trampoline
   `lx_cfn_tramp_*` 把裸 C 函数指针包成普通 `lx_closure`（函数指针放在 `.env`，`.fn` 指向
   trampoline，首参 `void *env` 取回再按 C ABI 调用，`str` 参数转 `(const char*, int64_t)`）；
   C 返回 `NULL` 时调用报 `panic: null function pointer` 并 abort。
5. **闭包/方法值回调**：回调实参不再限定顶层裸名，任何求值为匹配 `fn(...)` 的表达式
   （闭包字面量、闭包变量、捕获外层变量闭包）均可传；调用点求值成 `lx_closure` 存进该调用点的
   静态槽 `lx_ffi_cb_slot_*`，生成的 `lx_ffi_cbclo_*` 适配器负责线程 enter/leave、panic 屏障、
   `str` 托管拷贝并从槽里按 lx 闭包约定调用；闭包环境在调用期间 `lx_gc_keep`。限制：只保证
   C 在 `extern fn` 调用返回前同步调用，不能长期保存或同调用点并发/重入（会覆盖静态槽）。
   顶层泛型函数、`async`/`blocking` 仍拒绝 `LX0323`（C 侧无法驱动状态机/阻塞池，需包一层同步 fn）。
6. **手工线程注册/注销 API**：运行时导出非 static 的 `int lx_ffi_thread_register(void)`（首次登记
   返回 1，已登记返回 0）与 `void lx_ffi_thread_unregister(int token)`（token 非 0 才注销）；
   C 适配层声明后即可在自建线程里登记一次、多次调用 lx 回调、线程结束前注销；未手工登记时
   生成的适配器仍自动 enter/leave。

## 1. 类型与语法

### 1.1 `extern type`

```text
extern type FILE;
pub extern type Conn;

#[ffi(symbol = "fopen_wrap")]
extern fn open(p: Ptr<FILE>): Ptr<Conn>;
```

- parser：`Tok::Extern` 且后随 `Ident("type")` 进入 `extern_type_decl`，语法 `extern type <Ident>;`；
  缺分号沿用 `LX0316`；带属性报 `LX0281`。
- sema：`extern_types: HashSet<String>` 与 struct/enum/alias 同表查重；`Ptr<T>` 的实参若解析到
  `extern type` 键，直接生成 `Ty::Named{name:key,args:[]}`（模块路径 `@m::FILE` 同样解析并查 pub 可见性）；
  一般类型路径遇到 `extern type` 报 `LX0328`。
- codegen：`cty_of(Ptr<...>)` 对内部 `cty_of` 失败时用 `CTy::Named("extern_<raw>")` 占位，
  `Ptr` 的 C 类型仍是 `void*`；不需要生成任何外部类型别名。

### 1.2 `null` 与转换

- `null` 不作为关键字：未遮蔽的单段路径 `null` 在 sema 按期望类型识别（被局部量/常量/全局量/函数名
  遮蔽时仍走普通名字解析）；codegen 输出 `((void*)0)`。
- 比较 `==`/`!=` 特判：一侧 `null` 时只读另一侧类型并要求是 `Ptr<T>`（否则 `LX0221`）；
  两侧都是 `null` 报 `LX0329`。
- `castable` 新增 `(Ptr, Int)` / `(Int, Ptr)` / `(Ptr, Ptr)`；codegen：整数→Ptr 走
  `(void*)(uintptr_t)x`，Ptr→整数走 `(<int>)(uintptr_t)x`，Ptr→Ptr 走 `(void*)x`。

## 2. 字符串返回与 C 函数指针返回

- `extern fn` 返回类型检查：`Ty::Str` 放行；`Ty::Ref` 拒绝；`Ty::Fn` 按回调形参同一套白名单检查
  参数与返回（`is_mut` 拒绝），并放行。
- `extern_c_decl`：返回 `CTy::Str` 写 `extern const char *sym(...);`；返回 `CTy::Closure` 写
  `extern Ret (*sym(params))(fnparams);`。
- `emit_extern_call`：返回 `str` 时先拿 `const char *_ffi_r`，退出阻塞点后 `lx_ffi_str_cstr` 拷贝并
  `lx_gc_keep`；返回 `Closure` 时按 `callback_sig_parts` 声明函数指针局部量，再用
  `ensure_cfn_trampoline` 生成的 trampoline 包装成 `lx_closure{fn=tramp, env=raw}`。

## 3. 回调扩展与线程 API

### 3.1 闭包回调

- sema：`check_ffi_callback_arg` 对非顶层裸名的表达式不再直接报 `LX0323`，交给常规实参类型检查
  比对 `Ty::Fn` 签名；顶层泛型/async/blocking 仍报 `LX0323`。
- codegen：`is_top_level_fn_cb` 为真的走原有静态适配器；否则在 `emit_extern_call` 中求值实参为
  `lx_closure _ffi_clo<i>`，写入新的调用点静态槽 `lx_ffi_cb_slot_N`，并对 `.env` 做 `lx_gc_keep`；
  `ensure_ffi_closure_callback_wrapper` 生成 `lx_ffi_cbclo_<id>`，内部 `lx_closure _c = slot;`
  后按 `ret (*)(void*, lx_params...)` 调用，含线程 enter/leave、GC scope、panic 屏障、`str` 拷贝。
- 限制写入教程 23.6/23.7：静态槽按调用点一份，只支持同步回调，不能长期保存或同调用点并发/重入。

### 3.2 手工线程 API

- 运行时新增全局符号 `lx_ffi_thread_register` / `lx_ffi_thread_unregister`（原先 `lx_ffi_thread_enter/leave`
  保持 static 不变）；适配器进入时检测到线程已登记会自动走 `registered=0` 分支。
- 只导出 C 符号，不在 `core/ffi.lx` 暴露为 lx 内建，避免 lx 业务代码误操作线程生命周期。

## 4. 验证与剩余边界

- 集成测试 `crates/lx/tests/ffi.rs` 新增阶段 4 正向 5 例（extern type/null/Ptr 转换、str 返回、
  C 返回函数指针、闭包回调、手工线程 API）与负向 7 例（LX0328/0316/0231/0329/0221/0235/0321），
  并更新原负向用例中已放行的闭包回调和 fn 返回项。
- 示例 `examples/ffi/ffi_opaque.lx`、回归夹具 `tests/core/ffi_stage4.lx`；教程 23.2/23.3/23.6/23.7 同步。
- 仍未做：泛型顶层函数/`async`/`blocking`/`fn mut` 回调、闭包回调异步保活与并发槽隔离、
  变参 C 函数、`Ptr` 算术/解引用、`extern type` 泛型参数、自动字符串/容器映射。
