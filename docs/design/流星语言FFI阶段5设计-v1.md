# 流星语言 FFI 阶段 5 设计 v1：回调与声明边界第一批

> 本文件是**设计稿**，承接 `流星语言FFI设计-v1.md`、`流星语言FFI阶段3设计-v1.md` 与
> `流星语言FFI阶段4设计-v1.md` 留出的边界项。Liuxing/C 片段用 `text` 围栏，不参与 `lx check` 编译校验。
> 基线：阶段 0–4 已落地（`crates/lx/tests/ffi.rs` 30 例全绿）。本稿定阶段 5 第一批的范围与口径。

## 0. 结论摘要

阶段 5 第一批补齐四类此前被明确拒绝或未开放的 FFI 边界，仍保持“单态化 + C ABI 适配器”的既有实现路线：

1. **泛型顶层 lx 函数作 C 回调**：sema 用期望的 `fn(...): ...` 签名对泛型函数形参/返回做 `unify`，
   推断类型实参并校验 trait 约束（失败 `LX0249`，推断不到 `LX0323`，实例化后签名不匹配 `LX0321`）；
   codegen 在调用点按推断出的 `CTy` 走 `instantiate_generic` 生成单态实例，再为实例名生成
   C ABI 适配器 `lx_ffi_cb_<实例名>`。`unify_type` 补 `Ptr<T>` 与 `CTy::Ptr` 的推断。
2. **`fn mut` 回调**：`extern fn` 的回调形参不再拒绝 `is_mut`，即允许 `fn mut(...)` 位置；顶层 `fn`、
   闭包与可变闭包都可传入（`fn` 可协变为 `fn mut`），签名仍逐项比对；`borrow`/`owned` 标注仍拒 `LX0319`。
   C 返回函数指针的返回位置 `fn mut(...)` 仍拒 `LX0321`（不做反向放开）。
3. **变参 C 函数 `...`**：`FnDecl.is_variadic` 从 parser 贯通到 `FnInfo`/`FfiInfo`/`ExternSig`；
   语法只允许 `extern fn` 参数表末尾、且 `...` 前至少一个具名固定形参（违反 `LX0330`）。
   sema 调用检查放松为“至少固定形参数”，额外实参只允许标量（整数/`bool`/`char`/`f64`，
   否则 `LX0331`）；codegen 声明追加 `, ...`，调用点额外实参按自身标量 C 类型落临时量直传。
4. **`extern type` 泛型参数**：`extern type Handle<T>;` 可声明泛型外部标记；sema 记录每个外部类型的
   泛型参数个数，新增 `lower_marker_ty` 递归处理 `Ptr<...>` 内的外部类型标记及嵌套标记实参，
   实参个数不匹配报 `LX0238`；直接当值类型仍报 `LX0328`。docgen 渲染泛型参数。

## 1. 泛型顶层函数回调

### 1.1 sema

- `check_ffi_callback_arg` 对裸顶层函数名先拒 `async`/`blocking`（`LX0323`），再分两条：
  - 非泛型：保持阶段 3/4 的逐项签名比较；
  - 泛型：对 `info.params` 与回调形参、`info.ret` 与回调返回调用 `unify` 得到 `HashMap<String, Ty>`；
    每个泛型参数必须推断到具体类型（缺失 `LX0323`，提示包一层非泛型 fn）；若函数声明带
    `bounds`，用 `satisfies(t, bound)` 校验（不满足 `LX0249`）；最后 `substitute` 出实例签名
    与期望签名比较，不一致 `LX0321`。
- 错误码口径：推断不到 `LX0323`；签名不一致 `LX0321`；约束失败 `LX0249`。

### 1.2 codegen

- `is_top_level_fn_cb` 把 `generic_fns` 中存在的非 async/blocking 名字也算作可直接转换的顶层回调，
  避免落入闭包静态槽路径。
- `ffi_callback_expr(a, want)` 若命中 `generic_fns`：用 `want: CTy::Closure{params, ret}` 与泛型声明
  跑 `unify_type`（补齐 `Ptr<T>` ↔ `CTy::Ptr` 分支），调用 `instantiate_generic` 得到实例 C 名，
  再 `ensure_ffi_callback_wrapper(&实例名)` 生成并返回 `&lx_ffi_cb_<实例名>`。
- `ensure_ffi_callback_wrapper` 复用既有适配器生成逻辑（线程 enter/leave、GC scope、panic 屏障、
  `str` 拷贝、Ptr 按 `void *` 传），只是内层调用变成 `lx_<实例名>(...)`。

## 2. `fn mut` 回调

- sema `analyze_ffi` 回调形参检查移除 `is_mut` 拒绝分支，保留 `borrow`/`owned` 的 `LX0319`；
  回调形参/返回白名单、嵌套回调与返回位置 `fn mut` 拒绝（`LX0321`）不变。
- codegen 既有的回调适配器不区分 `fn`/`fn mut` 源类型（C ABI 相同），原有顶层函数适配器与
  闭包静态槽适配器直接复用；调用实参经常规类型检查 `fn → fn mut` 协变即可通过。

## 3. 变参 C 函数

- AST：`FnDecl` 加 `is_variadic: bool`；`ExternTypeDecl` 加 `generics: Vec<GenericParam>`。
- parser：`params(allow_variadic)` 识别 `Tok::DotDot` + `Tok::Dot` 形式的 `...`（词法器无独立 Ellipsis），
  只接受 `extern fn`（否则 `LX0330`）、`...` 前须已有至少一个形参（否则 `LX0330`）、
  `...` 后只能是可选尾逗号与 `)`（否则 `LX0330` 并容错跳到 `)`）。
- sema：`FfiInfo` 与 `extern_syms` 纳入 `is_variadic`（同符号去重比较也须一致）；
  `analyze_ffi` 兜底拒绝零固定形参的变参声明；调用 arity 检查对变参改为 `args.len() >= params.len()`，
  固定实参走原有 borrow/owned/callback 检查，额外实参每个经 `expr` 求值并限定为标量
  （`Ty::Int(_) | Ty::Bool | Ty::Char | Ty::Float(F64)`，否则 `LX0331`）。
- codegen：`ExternSig.is_variadic` 贯通 `collect_extern`；`extern_c_decl` 在参数表后追加 `, ...`；
  `emit_extern_call` 对 `i >= params.len()` 的额外实参按自身求值类型落临时量并直传 cargs
  （由 C 默认实参提升处理）。

## 4. `extern type` 泛型参数

- AST/parser：`extern type Name<T, ...>;` 通过既有 `self.generics()` 解析并存入 `ExternTypeDecl.generics`；
  缺分号仍 `LX0316`。
- sema：`extern_type_generics: HashMap<String, usize>` 记录每个外部类型键的参数个数；新增
  `lower_marker_ty` 处理 `Ptr<T>` 的标记实参：若路径命中外部类型，校验可见性与实参个数
  （不匹配 `LX0238`），递归降低每个标记实参（因此 `Ptr<Handle<FILE>>`、`Ptr<Pair<FILE, Handle<FILE>>>`
  均合法），否则回落 `lower_ty_at`；一般路径仍按原逻辑拒绝直接值类型 `LX0328`。
- codegen：`Ptr` 统一落 `void*`；`cty_of` 对内部无法映射为 CTy 的外部标记继续 `extern_<raw>` 占位，
  不生成 C typedef；运行期 ABI 与阶段 4 一致。
- docgen：`extern type` 条目渲染泛型参数列表 `<T, U>`。

## 5. 明确不在本批范围

- `async`/`blocking` 作 C 回调仍拒 `LX0323`。
- 闭包回调仍使用调用点静态环境槽，只保证同步调用：不提供跨调用保活句柄/释放 API，不做并发隔离/槽池。
- `Ptr<T>` 解引用、算术、下标仍禁止（`LX0326`/`LX0327`）。
- 字符串/容器自动类型映射仍不做；`extern fn` 声明本身仍不支持泛型参数。
- C 返回函数指针的返回位置当时拒绝 `fn mut(...)`（阶段 11 已放开，见 `流星语言FFI阶段11设计-v1.md`）。

## 6. 测试与文档

- 集成测试 `crates/lx/tests/ffi.rs`：新增阶段 5 正向 3 例（变参 C 函数含 `f64` 变参、
  泛型顶层函数 + `fn mut` 回调、`extern type` 泛型与嵌套标记）与负向 12 例（`LX0330`/`LX0331`/
  `LX0210`/`LX0238`/`LX0328`/`LX0323`/`LX0321`/`LX0249`）；阶段 3 原 `cb_generic`/`cb_fn_mut` 负例随支持移除。
- 示例 `examples/ffi/ffi_stage5.lx`、回归夹具 `tests/core/ffi_stage5.lx`；教程 23.1/23.3/23.6/23.7 同步；
  `docs/design/DESIGN.md` 与 `流星语言FFI设计-v1.md` 追加阶段 5 进展。
