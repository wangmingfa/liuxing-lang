# 根文件直接项缓存 span 按绝对偏移落盘：命中旧缓存后命名实参未归一（v1）

## 背景与现象

在 worktree 里修改被依赖包（`packages/lxui`）多个带 `~` 默认值命名参数的函数签名后，运行示例时 C 编译报：

```text
error: too few arguments to function call, expected 2, have 1
error: incompatible type 'double' for 'vec'
```

换全新缓存根（`LX_CACHE_ROOT=/tmp/lx-cache-clean`）或关闭缓存（`LX_NO_FRONTEND_CACHE=1`）后立刻通过，
因此与业务代码无关。最小复现（单文件，无模块）：

```lx
fn f(a~: i32 = 1, b~: i32 = 2): i32 {
    return a + b
}

fn helper(): i32 {
    return f(b = 5)
}

fn main(): i32 {
    println(helper())
    return 0
}
```

首次 `lx run` 后，在文件顶部插入 20 行注释再运行：`frontend-cache: 4 hit, 0 miss`，生成的 C 调用
`lx_f(5)`（只传 1 个位置实参）→ C 报 `expected 2, have 1`。

## 根因

`fcache::Session` 的根文件直接项缓存键只包含编译器指纹、`root-path`、该项源码文本（含依赖接口与
AST 编码），**不包含该项在根文件内的起始偏移**；但 `UnitCache` 里的 span 经 `Enc::span` →
`SourceMap::cache_span` 存成「根文件路径 + 文件内绝对偏移」。

插行后项文本逐字不变 → 同 key 命中；解码还原出的 `lowered`/`let_types`/`raise_sites` 等键仍停在旧
偏移 → `lower.rs::lower_calls` 按调用点 span 查不到条目 → 命名实参/默认值不归一 → codegen 按源码
原始实参发 C 调用；诊断 span 也同样指向插行前的位置。

## 修复

- `crates/lx/src/astcodec.rs`：`Enc`/`Dec` 新增 `span_base: Option<(&str, usize)>` 与
  `with_span_base(path, base)`；`Enc::span` 对 `cache_span` 返回路径等于根文件路径的 local span
  减 `base`，`Dec::span` 在 `restore_span` 前加回 `base`。所有内嵌 span 都走这两个入口。
- `crates/lx/src/fcache.rs`：`root_item_base(sm, item)` 取项（含前置属性）在根文件内起点；
  新增 `Session::get_root`/`put_root` 带基准编解码；根项键前缀 `lx-frontend-root-v7` → `v8`。
- `crates/lx/src/module.rs`：新增 `SourceMap::root_path()`。
- `crates/lx/src/sema.rs`：`bodies_cached`/`check_body_with_cache` 根项分支改走 `get_root`/`put_root`，
  顶层模块仍走无基准的 `get`/`put`。
- 回归：`crates/lx/tests/frontend_cache.rs` 新增
  `frontend_cache_root_item_survives_line_shift_above` 与
  `frontend_cache_root_diagnostic_span_tracks_line_shift`；前者在旧代码上失败（命中缓存产物与首次不一致）。

## 排查清单

- 改了 `.lx` 包源码签名后示例 C 报实参个数/类型不符：先用全新 `LX_CACHE_ROOT` 或
  `LX_NO_FRONTEND_CACHE=1` 隔离，再判断是不是根文件项命中旧缓存。
- 前端缓存里按「文件内绝对偏移」存的 span，键必须含对应基准，或改成相对项/表达式起点；
  不要往键里塞偏移（插一行就会让其后所有项 miss，退化成全量失效）。
- 重编 lx 自身会让 `LX_FRONTEND_HASH` 变化、整批前端缓存失效；但 worktree 只改 `.lx` 包源码时
  编译器指纹不变，陈旧缓存会被真正读到。
