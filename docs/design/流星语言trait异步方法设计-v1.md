# 流星语言 trait 方法 async / blocking 支持设计 v1

> 状态：已实现；适用版本 v1.04（async 方法的 trait object 支持已在 v1.06 由《流星语言 trait 异步对象设计 v1》放宽；泛型实现目标与泛型自由 `async fn` 已在 v1.54 开放，trait 声明中的泛型 async 方法与内建类型 async 方法仍为 `LX0301`）。目标：trait 方法声明/impl/默认体支持 `async fn` 与 `blocking fn`，沿用既有 async 状态机与 blocking 调用约束。

## 1. 语法与语义

- trait 方法声明可在 `fn` 前写 `async` 或 `blocking`：
  - `async fn fetch(&self, x: i64): i64;`
  - `async fn twice(&self, x: i64): i64 { let a = self.fetch(x).await; self.fetch(a).await }`
  - `blocking fn work(&self, x: i64): i64;`
- impl 方法必须与 trait 声明的 `async` / `blocking` 修饰一致（不一致报 `LX0257`）；`async` 与 `blocking` 互斥（同时写报 `LX0302`）。
- `async` trait 方法：
  - 具体类型 impl 提供 `async fn`，或回落 trait 的默认 `async` 方法体；
  - 调用返回 Future，需 `.await`；在 async 上下文/状态机中按现有 async 方法单态化生成；
  - 支持泛型 trait 参数与关联类型在默认 async 方法体/返回类型中按实例替换（如 `trait Producer<T> { async fn make(&self): T; async fn make_twice(&self): T { ... } }`）；
  - 泛型约束 `C: Fetcher` 的静态分派可调用 async 方法（沿用既有方法调用类型检查与 Future 返回）；
  - ~~带 async 方法的 trait 不满足对象安全：`&dyn` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>` 报 `LX0264`~~（v1.06 起已放宽，见《流星语言 trait 异步对象设计 v1》）。
- `blocking` trait 方法：
  - 是同步方法上的运行时策略标记，沿用既有 blocking 调用检查：async 上下文直接调用报 `E0520`；
  - 默认方法体、泛型约束分派、trait object 调用都按普通同步方法生成/派发（blocking 方法仍满足对象安全）。
- 边界（沿用现有 async v0 限制）：
  - trait 声明中的 `async` 方法自身带泛型参数仍不支持（`LX0301`，v1.54）；
  - 泛型 impl 目标上的 async trait 方法与默认 async 方法自 v1.54 起支持（含方法自身泛型参数，按实例单态化生成状态机）；
  - 内建类型（含 `Vec`/`Map`/`Set`）上的 async trait 方法仍不支持（`LX0301`）；
  - trait 默认方法体沿用既有口径不做完整 sema 体检查（由 impl 回落代码生成时校验签名）。

## 2. AST / parser / docgen

- `ast::FnSig` 增加 `is_async: bool`、`is_blocking: bool`（与 `FnDecl` 同名字段）。
- `parser::trait_decl` 在方法 `fn` 前解析 `async` / `blocking` 前缀并写入 `FnSig`；impl 方法沿用 `fn_decl` 已有解析。
- `docgen::sig_fnsig` 输出 `async` / `blocking` 关键字以及方法泛型参数文本，reference/文档渲染一致。

## 3. sema

- trait 声明校验（签名循环）：
  - `m.is_async && m.is_blocking` → `LX0302`；
  - `m.is_async && !m.generics.is_empty()` → `LX0301`（泛型 async trait 方法暂未实现）。
- impl 方法注册循环：async 限制从「trait impl 一律禁止」放宽为「仅禁止泛型方法 / 泛型 impl 目标 / 内建目标上的 async」，与固有 impl 的 async v0 口径一致；具体用户类型上的 async trait impl 允许进入既有 `check_fn` async 状态机检查（self 绑定、`.await` 合法性、await 位置等）。
- `check_one_trait_method_sig`：
  - 去掉对 trait 方法 `async` / `blocking` 的拒绝；
  - 新增修饰匹配检查：`m.is_async != tsig.is_async` 或 `m.is_blocking != tsig.is_blocking` 报 `LX0257`（消息说明 trait 要求与 impl 写法）。
- `check_trait_impl_sig`：
  - v1.54 起泛型 impl 目标上的 async trait 方法（含 impl 提供与默认体回落）不再拦截，由 codegen 按实例登记并延迟生成 poll。
- MethodInfo 标志透传：
  - 默认方法回落 MethodInfo 的 `is_async` / `is_blocking` 取 `dsig`；
  - 泛型约束方法调用（`__bound__`）MethodInfo 取 `sig.is_async` / `sig.is_blocking`；
  - trait object 方法调用（`__dyn__`）同样透传（async 已由对象安全拦截）。
- 对象安全：`check_dyn_trait` / `dyn_method_call` 的 async 限制已在 v1.06 移除（见《流星语言 trait 异步对象设计 v1》）；泛型方法等其他对象安全约束保留。
- 既有 async 方法调用检查（`user_method` / `check_fn`）复用 MethodInfo 的 `is_async` 返回 `Ty::Future`、`.await` 上下文校验与 `E0520` blocking 调用检查，无需新逻辑。

## 4. codegen

- trait 默认方法合成 `FnDecl` 时复制 `m.is_async` / `m.is_blocking`（此前写死 `false`）。
- 具体目标（非泛型 impl 目标）的 trait 默认方法回落：
  - `MethodSig.is_async = ddecl.is_async`；
  - `ddecl.is_async` 时不再走 `fallback_methods` 同步体发射，而是登记到 `async_method_decls[(sym_method)] = (key, ddecl)`，由既有 `compute_suspending`/`ensure_async_method_poll` 生成状态机 poll 与 Future 构造；
  - 若 trait 带泛型实参或关联类型绑定，把 `impl_trait_subst` / `assoc_map` 按 stem 存进 `async_method_subst` / `async_method_assoc`；`ensure_async_method_poll` 生成 poll 期间临时挂到 `self.subst` / `self.assoc_cty`，结束后恢复，保证默认 async 方法体里的 `T` / `Self::Out` 正确替换。
- 具体 impl 提供的 async trait 方法：已进入 `methods` 表（`is_async = m.is_async`）与 `async_method_decls` 扫描路径，复用既有 async 方法状态机生成；blocking 修饰不改变代码生成（与普通同步方法一致）。
- `compute_suspending` 中 `async_method_decls` 由 impl 方法与上述默认 async 方法共同组成，按 stem 生成 poll；调用点 `emit_async_method_future` 通过 `MethodSig.is_async` 与相同 stem 找到 Future/poll。
- 泛型 impl 目标上的 async 默认方法由 codegen 的实例登记表接管，按目标实例与 trait 实参生成状态机 poll。

## 5. 诊断

- `LX0257`：impl 方法 `async` / `blocking` 修饰与 trait 声明不一致。
- `LX0302`：trait 方法同时标 `async` 与 `blocking`。
- `LX0301`：trait 声明中的泛型 async 方法（方法自身带类型参数）、内建类型 async 方法（沿用既有 async v0 口径）；泛型 impl 目标与泛型自由 `async fn` 自 v1.54 起不再报此码。
- ~~`LX0264`：带 async 方法的 trait 作为 trait object（`&dyn` / `Box<dyn>` 等）~~（v1.06 起不再报错，见《流星语言 trait 异步对象设计 v1》）。
- `E0520`：async 上下文调用 blocking trait 方法（沿用既有 blocking 检查）。
- `E0408`：嵌套位置 `.await` 等既有 async 约束保持生效。

## 6. 验收锚点

- 正向：
  - `tests/core/trait_async_methods.lx` + `crates/lx/tests/trait_async_methods.rs`：
    - `async fn` trait 声明/impl/默认 async 方法体（await 其他方法、多目标回落）；
    - 泛型 trait + async 方法（`Producer<T>` 默认体 `let v: T = ...await`）；
    - 关联类型 `Self::Out` 与 async 默认方法；
    - async 默认方法调用同步默认方法；
    - 泛型约束 `C: Fetcher` 调用 async 方法；
  - `tests/core/trait_blocking_methods.lx`：
    - `blocking fn` trait 声明/impl/默认体回落、泛型约束分派、trait object 调用；
  - `examples/types/trait_async_methods.lx`、`examples/types/trait_blocking_methods.lx`。
- 负向：
  - impl 缺少/多写 `async` 或 `blocking` 修饰 → `LX0257`；
  - trait 方法同时 `async blocking` → `LX0302`；
  - trait 声明中的泛型方法 + async、内建类型 async → `LX0301`；泛型 impl 目标 async（含默认体）与泛型自由 `async fn` 自 v1.54 起为正向用例；
  - ~~`&dyn` / `Box<dyn>` 带 async 方法的 trait → `LX0264`~~（v1.06 起改为正向支持，见新设计稿）；
  - async 上下文调用 blocking trait 方法 → `E0520`。
- 文档：教程 12.4/12.5 增补；SPEC §4.3 第 14 条与诊断表、版本 v1.04；设计稿本文件；`22.reference.md` 重生成；PROGRESS/README/TASKS 同步。
