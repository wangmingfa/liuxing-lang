# 跨模块常量用于函数默认参数时 split C 单元未声明（v1）

## 背景与现象

在 `packages/lxui/dsl.lx` 给 `<hud>` 标签写默认参数 `right~: f32 = HUD_DEFAULT_RIGHT`、`top~: f32 = HUD_DEFAULT_TOP`（常量来自 `use @hud::...`），`lx check packages/lxui` 全部通过（208 passed），但运行任何调用该标签的示例时 `cc` 编译 split 生成的 `u_root.c` 失败：

```text
error: use of undeclared identifier 'v_HUD_DEFAULT_RIGHT'
error: use of undeclared identifier 'v_HUD_DEFAULT_TOP'
```

`lx check` 只做前端语义检查，不生成/编译 C，因此这个问题不会在 `lx check` 阶段暴露。

## 复现口径

- 在独立模块（编译单元，如 `packages/lxui/dsl.lx`）中导入另一模块常量，并把它用作带 `~` 默认值的函数参数默认值；
- 示例（`lx run`）调用该函数且不显式传该参数；
- 同一常量在根模块函数的默认参数里引用或仅用于表达式（探针 `p=${HUD_PENDING_TEXT} r=${f()}`）可以正常编译运行，问题出现在非根 split 单元引用 `use @模块::CONST` 常量时：生成的 `v_<CONST>` 标识符在该 C 单元没有声明/定义。

## 根因与改动

编译器代码生成把默认参数展开后的常量引用降成 `v_<CONST>` 变量，但跨模块导入常量的 C 声明未随 split 单元输出（待修编译器侧）。本次在 `packages/lxui/dsl.lx` 的 `hud` 标签中把默认值改为与常量同值字面量（`8.0f32`、`7.0f32`、`"-- FPS"`），并移除了对 `@hud` 常量的导入；`hud_embed`/`hud_overlay` 函数仍正常跨模块调用。

## 后续检查顺序

1. `lx check` 通过后仍要用 `lx run` 实际编译一个调用点（尤其新增默认参数/跨模块常量）；
2. 看到 `v_<NAME>` undeclared 时先查 `use @模块::常量` 是否进入非根 split 单元的函数默认参数或函数体；
3. 临时规避用同值字面量；编译器修复后应补一条「跨模块常量作默认参数」的回归测试。
