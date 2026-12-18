# 流星语言 trait 异步方法支持 trait object 设计 v1

> 状态：实现中；适用版本 v1.06。目标：带 `async fn` 的 trait 可作为 trait object（`&dyn` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>`）调用异步方法并 `.await`，不改变既有 async 状态机与对象安全的其他约束。

## 1. 语法与语义

- 对象安全放宽：trait 的 `async fn` 方法不再触发 `LX0264`；`&dyn Trait`、`&mut dyn Trait`、拥有式 `dyn Trait`、`Box<dyn Trait>` 均可构造。
- 通过 trait object 调用 async 方法返回匿名 Future（类型层面 `Future<T>`，`T` 为该 trait 方法在 trait object 绑定下的返回类型），只能在 async 上下文或任务体里 `.await`；未 `.await` 的 Future 仍按既有规则丢弃/诊断。
- 调用 `.await` 沿用既有异步方法挂起口径：语句位置（`let x = obj.fetch().await;` / 表达式语句）按状态机边界挂起；嵌套位置仍报 `E0408`。
- 接收者语义：
  - `&self` / `&mut self` 方法保持对象安全；`&mut self` 仍只能通过 `&mut dyn Trait` 调用（`LX0204`）。
  - async 方法 Future 的环境保存接收者指针（`&self`/`&mut self`）与实参值，生命周期口径与具体类型 async 方法一致：调用方负责在 `.await` 完成前保持接收者存活。
- 兼容范围：
  - 同步方法、`blocking` 方法、async 方法可混在同一 trait；vtable 仅对 async 方法使用擦除 Future 槽。
  - 支持 trait 泛型参数、关联类型绑定、trait 默认 async 方法（具体类型未覆盖时由默认体生成状态机）与多实现类型。
  - 既有边界保持：async trait 方法自身不能带泛型（`LX0301`）、泛型 impl 目标/内建类型上的 async trait 方法（`LX0301`）、泛型方法对象安全（`LX0264`）。
  - 内置 trait（`Display`/`Eq`/`Hash`/`Ord`）无 async 方法，不受影响。

## 2. ABI 与 codegen

- vtable 异步槽统一返回擦除后的 `lx_future *`：
  - 结构体字段：`lx_future *(*method)(void *, 参数...)`；
  - `lx_dyn_call_<key>_<method>` inline helper 同样返回 `lx_future *`；
  - 同步方法槽保持原返回类型不变。
- 每个具体实现类型为异步方法生成 shim `lx_vt_shim_<key>_<mangle>_<method>`：
  1. 按具体方法状态机的 env 布局分配 GC 环境 `lx_fe_<stem>`，填入 `f_self` 与参数槽，初始化 `_state = 0`、所有 `_pK` 挂起槽与标志位；
  2. 分配 `lx_future`（结果槽按具体返回类型追加 `sizeof(ret)`），设置 `fn = &lx_<stem>_poll`、`cancel = &lx_<stem>_cancel`、`env`；
  3. 返回 `lx_future *`。
- shim 定义延后到 poll 状态机与 env typedef 之后发射（vtable 先用前置声明引用），避免依赖未定义的结构体；poll 状态机仍由 `compute_suspending` / `ensure_async_method_poll` 生成。
- dyn 调用点（`call_field` 的 dyn 分支与 `gen_async_future_expr` 的 dyn 分支）复用同一套 dyn 方法解析：
  - 返回代码为 `lx_dyn_call_<decl_key>_<method>(...)`（祖先 trait 先上转型），类型为 `CTy::Future(Box::new(ret))`；
  - `peek_ty` 对 dyn 异步方法调用返回 `CTy::Future(Box::new(ret))`，使 `gen_sm_boundary` 正确取得内层返回类型并写入结果槽；
  - `gen_sm_boundary` 通过 `gen_async_future_expr` 取得 `lx_future *`，在语句位置挂起/恢复，与具体类型异步方法 `.await` 走同一条状态机路径。

## 3. sema

- `check_dyn_trait`：删除对 `sig.is_async` 的 `LX0264` 对象安全拒绝；保留泛型方法、接收者非 `&self`/`&mut self`、裸 `Self`、父 trait 对象安全等检查。
- `dyn_method_call`：删除对 async 方法的防御性 `LX0264`；`MethodInfo.is_async` 继续透传，`user_method` 返回 `Ty::Future(Box::new(ret))`，`.await` 类型检查与 `E0404`/`E0408` 等既有规则自然生效。
- 其他 async 限制不变：`check_fn`/`check_trait_impl_sig` 的 `LX0301`、`LX0302`、`E0520` 等。

## 4. 诊断

- 不再因 trait 含 async 方法而报 `LX0264`。
- 仍报 `LX0264`：泛型方法、非 `&self`/`&mut self` 接收者、参数/返回裸 `Self` 等对象安全违规。
- 沿用既有诊断：`E0404`（非 async 上下文 await 匿名 Future）、`E0408`（嵌套 await）、`LX0204`（`&mut self` 需要 `&mut dyn`）、`LX0301`、`LX0302`、`LX0257`、`E0520`。

## 5. 验收锚点

- 正向：
  - `tests/core/trait_async_dyn.lx` + `crates/lx/tests/trait_async_dyn.rs`：
    - `&dyn Trait` 调用 async 方法并 `.await`（多实现类型、带参数与返回值）；
    - `&mut dyn Trait` 调用 `&mut self` async 方法；
    - 拥有式 `dyn Trait` / `Box<dyn Trait>` 调用 async 方法；
    - trait 默认 async 方法经 trait object 调用；
    - trait 泛型参数 / 关联类型与 async 方法组合；
    - 同一 trait 混用同步方法与 async 方法、继承父 trait 的 async 方法；
    - async 方法内部 `yield_now()` 时经 trait object `.await` 能真挂起（状态机边界）。
  - `examples/types/trait_async_dyn.lx` 可 `lx run`。
- 负向：
  - 泛型 async trait 方法仍 `LX0301`；泛型方法 trait object 仍 `LX0264`；
  - `&dyn` 上 `&mut self` async 方法未用 `&mut dyn` 报 `LX0204`；
  - 嵌套位置 `obj.fetch().await` 报 `E0408`。
- 文档：教程 12.4/12.5、SPEC 版本 v1.06 与对象安全/异步条款、旧设计稿边界说明、`22.reference.md`、PROGRESS/README/TASKS 同步。
