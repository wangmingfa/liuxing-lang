# Liuxing（`lx`）VSCode 扩展

零依赖：没有 `node_modules`、没有编译步骤，也没有 `package-lock.json`。语法高亮用 TextMate 规则，语言服务直接复用编译器自带的 `lx lsp`。

## 功能

- `.lx` 文件关联、括号/引号配对、注释与缩进规则
- `lx.dsl.toml` 配置关联（语言 id `lx-dsl`，按文件名 `lx.dsl.toml` 优先于通用 TOML）：`#` 注释、括号/引号配对与专用语法高亮
- 语法高亮：关键字（含 `dyn`/`move`/`ref`/`where`/`async`/`await`/`unsafe` 等保留字）、类型、字面量、函数/方法调用、字符串模板 `${}` 插值、`d` 模板前缀
- snippet：`fn`/`fnmain`/`struct`/`enum`/`impl`/`trait`/`match`/`matchguard`/`for`/`loop`/`iter`/`defer`/`modf` 等 25 条，`.lx` 里直接输入前缀即可
- 文件图标：`.lx` 用 `icons/lx-dark.png` / `icons/lx-light.png`（`contributes.languages[].icon`，随"语言图标"生效的图标主题显示）
- 诊断（`LX0xxx`）、悬停签名与局部量类型、跳转定义（含局部变量）、文档大纲（顶层 + 子符号）
- 补全（`.lx` 关键字/内建/文档符号；`lx.dsl.toml` 的节头、键名、`base`/`roots` 取值、`render`/`text_render` 候选、`prefix` 占用提示），改配置会联动刷新已打开 `.lx` 文档的诊断
- 命令面板 `Liuxing: 重启语言服务器`

语言服务器能力与限制和 `lx lsp` 完全一致。跳转定义还支持同文件的局部变量（`let`、形参、`if x is P(n, ..)` 等模式绑定，从使用处跳回声明处），hover 显示 `名字: 类型`；跨文件支持：限定路径（`@shape::poly::name()`）、`use` 后的裸名（`use @lib::fib;` 之后写 `fib(10)`）、`use` 行上的任意段、依赖别名（`use libpkg::hi;` 按 `lx.toml [deps]` 与依赖的 `[lib] path` 定位）、标准库（`core::json::Json` 与 `'a'.is_ascii()` 这类内建方法调用跳进 `core/<模块>.lx` 源码；`LX_CORE_DIR` 可覆盖标准库目录）。包根按最近的 `lx.toml` 算，`@`/`self::`/`super::` 相对包根解析；inline `mod` 仍在本文件内解析。

## 本地安装

在仓库根把目录软链到 VSCode 扩展目录，然后重启窗口：

```sh
mkdir -p ~/.vscode/extensions
ln -sfn "$PWD/extensions/vscode-lx" \
  ~/.vscode/extensions/wmf.liuxing-lang-0.0.1
```

也可以直接开一个开发宿主窗口（同样在仓库根执行）：

```sh
code --extensionDevelopmentPath="$PWD/extensions/vscode-lx"
```

打开任意 `.lx` 文件，右下角语言应显示 `Liuxing`，问题面板里能看到 `lx` 的诊断。

## 语言服务器定位

按以下顺序查找，找到即停：

1. VSCode 设置 `lx.languageServer.path`（填完整路径，适合 Windows 或已安装 `lx` 的场景）
2. `PATH` 中的 `lx`
3. 当前工作区根目录逐级向上找 `lx.sh`
4. 扩展所在仓库根目录的 `lx.sh`

`lx.sh` 会自动加载 Rust 工具链并按需构建，所以在本仓库里开发时无需先 `cargo build`。`lx.languageServer.enabled = false` 可只保留语法高亮、彻底不启动服务器。

> Windows 上 `lx.sh` 不能执行：请把 `lx.languageServer.path` 指向编译好的 `lx.exe`。

## 修改后要做什么

| 改了什么 | 要做什么 |
| --- | --- |
| `syntaxes/*.json` / `language-configuration.json` / `dsl-configuration.json` / `package.json` | 不用构建，重载窗口即可 |
| `extension.js` / `lsp-client.js` | 重启窗口，或执行命令面板里的重启命令 |
| `crates/lx/src/lsp.rs` | 用 `lx.sh` 时会自动重建；随后重启语言服务器 |

## 测试

```sh
node test/smoke.js
```

不依赖 VSCode：校验 JSON 和正则，再真正启动 `lx.sh lsp` 跑一遍初始化、诊断、悬停、跳转、大纲，以及 `lx.dsl.toml` 的诊断与补全（含 `.lx` 函数候选）；最后用 stub 验证扩展入口的 provider 注册与配置补全调用。

## VSIX 打包与本地安装

本地开发可以直接软链，不需要打包。要分发或验证安装流程时：

```sh
cd extensions/vscode-lx     # 从仓库根进入
npm run package
# 等价于：npx --yes @vscode/vsce package --no-dependencies
# → liuxing-lang-0.0.1.vsix（被 .gitignore 忽略）
```

`npx --yes` 会把 `vsce` 下载到 npm 缓存，不在扩展目录里生成 `node_modules`；`--no-dependencies` 明确告诉它这个扩展没有 npm 依赖。`.vscodeignore` 已排除 `test/`、`*.vsix` 等，产物只含运行时文件。

命令行安装：

```sh
code --install-extension liuxing-lang-0.0.1.vsix --force
code --uninstall-extension wmf.liuxing-lang   # 需要卸载时
```

也可以在 VSCode 扩展面板选 `…` → `Install from VSIX...`，选中生成的 `.vsix`。安装后重开窗口，语言服务器定位规则和前面一样；从 VSIX 安装的场景通常机器上已有 `lx`，否则请配置 `lx.languageServer.path`。

## 发布到市场（可选）

```sh
npx --yes @vscode/vsce publish
```

需要 Azure DevOps PAT，且 `package.json` 里的 `publisher` 必须是真实发布者 ID（当前是占位 `wmf`）。`extensionKind: workspace` 意味着扩展在用户本机运行；如果目标用户主要在远程开发机上写 lx，应评估是否改成 `["workspace"]` 之外的形态或让远端自行安装 `lx`。
