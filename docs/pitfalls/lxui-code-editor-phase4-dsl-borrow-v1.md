# lxui 代码编辑器阶段 4：DSL 可选参数、布尔 false 与借用检查踩坑 v1

## 背景与验收目标

代码编辑器阶段 4 新增 `<code-editor>` UI DSL 标签与 `CodeEditorInteraction` 有状态封装，目标：

- `ui` 模板 `<code-editor props="${p}" w="..." h="..."/>` 与空白缺省 `<code-editor/>` 均可编译、渲染；
- 受控视图 `code_editor(props)` 与 DSL 传入 `props` 的渲染像素一致；
- 新增 `packages/lxui/examples/code_editor_interaction_demo` 与定向 Rust 回归通过，既有 `lxui`/Linc 回归不退化。

## 现象与根因

### 1. DSL 标签函数全部参数写成 `?` 可选导致生成 C 缺参

最初 `packages/lxui/dsl.lx::code_editor` 的参数全部写成 `?` 可选（没有 `~` 默认值参数）。`lx check` 通过，但 `lx run` 生成 C 报错：

```text
error: too few arguments to function call, expected 15, have 1
  lx_lxui__dsl__code_editor(props(...))
error: too few arguments to function call, expected 15, have 3
  lx_lxui__dsl__code_editor(props, w, h)
```

即模板展开调用只传了模板中显式给出的属性实参，未给其余 `?` 可选参数补 `None`/默认值。对照既有 `hud`、`segmented_slider` 等标签函数，它们都带有 `~` 默认值参数。

**修复**：把 `w`/`h`/`w_fill`/`h_fill`/`absolute` 改成 `~` 默认值参数（`w~: f32 = 0.0f32`、`h~: f32 = 0.0f32`、布尔默认 `false`），用 `0.0f32` 表示未指定尺寸；`left`/`top`/`right`/`offset_x`/`offset_y`/`style` 保留 `?`，与 `hud` 等标签一致。`lx run` 生成 15 个实参并通过。

### 2. `style_attrs` 布尔属性只匹配 `Some(true)`/`None`，传 `Some(false)` 运行期 panic

改 `w_fill~: bool = false` 后，调用 `style_attrs(..., w_fill = w_fill, ...)` 把 `false` 以 `Some(false)` 传入；`style_attrs` 内：

```text
let s = match w_fill { Some(true) => s.w_fill(), None => s }
```

没有 `Some(false)` 分支，运行直接 `panic: match 没有匹配的分支`（`packages/lxui/dsl.lx`）。此前大多数标签调用把 `w_fill` 保持为 `bool?`，未指定时是 `None`，所以问题未暴露。

**修复**：`style_attrs` 中所有布尔开关的匹配统一改为 `Some(true) => s.xxx(), _ => s`，使显式 `false` 等同于不启用。

### 3. `&mut self` 方法调用与表达式读取同一对象触发借用错误

示例回归里最初写成：

```text
// 编译报 LX0216：&mut 借用存续期间读取了同一位置
check(ed.move_left(false) && ed.selection.cursor_col == 9usize, "...")
ed.set_caret(10usize, ed.lines[10usize].len_chars(), false)
```

lx 的借用检查不认为 `&&` 右侧的字段读取在方法调用结束后才发生；`&mut self` 方法实参里读取 `self.lines` 也会与借用冲突。

**修复**：拆成两条语句并先把读取结果落到局部变量：

```text
let ok = ed.move_left(false)
check(ok && ed.selection.cursor_col == 9usize, "...")
let len10 = ed.lines[10usize].len_chars()
ed.set_caret(10usize, len10, false)
```

### 4. 示例目录缺少 `lx.toml`/`lx.lock` 时包导入不解析

新建 `examples/code_editor_interaction_demo/main.lx` 后直接 `lx check` 报 `use lxui::dsl::code_editor` / `use lxui::widget::Widget` 无法解析；同目录补上示例包配置（`[package] name/version`、`[[bin]]`、`[deps] lxui = { path = "../.." }`）和由 lx 依赖解析生成的 `lx.lock` 后恢复正常。示例目录需要独立的 `lx.toml` + `lx.lock`，不能只放 `main.lx`。

## 改动与验证

- 修改 `packages/lxui/dsl.lx`：`code_editor` 标签函数（`~` 默认值参数），`style_attrs` 布尔匹配兜底 `_ => s`。
- 新增 `packages/lxui/code_editor_interaction.lx`、`packages/lxui/examples/code_editor_interaction_demo/{lx.toml,lx.lock,main.lx}`。
- 新增 `crates/lx/tests/lxui.rs::code_editor_interaction_demo_covers_stateful_editing_and_dsl`。
- 验证命令：`lx run packages/lxui/examples/code_editor_interaction_demo/main.lx` → `code_editor_interaction_demo=ok|lines=12|scroll_max_x=2303.01|DSL=4`；`lx check packages/lxui --verify-output` 232 passed；`cargo test -p lx --test lxui code_editor` 3 passed。

## 后续可复用清单

1. 新增 `ui` DSL 标签函数时，除真正需要 `Option` 的配置对象/样式外，至少给尺寸/开关参数提供 `~` 默认值，避免模板展开调用与函数签名不匹配。
2. 需要区分「未传」与有效值 0 的数值参数，可用 `~` 默认哨兵（如 0/负数）并在函数内转换为 `Option`。
3. 在 `dsl.lx::style_attrs` 中传递布尔开关时，显式 `false` 必须安全落空分支。
4. 在 lx 中调用 `&mut self` 方法时，不要在 `&&`/`||` 表达式或实参列表中同时读取同一对象的字段；先求值到局部变量，再分句调用。
5. 新增 `packages/lxui/examples/<name>` 示例时同时创建 `lx.toml`、`lx.lock`（可复制相邻示例后改包名/bin 名）。
