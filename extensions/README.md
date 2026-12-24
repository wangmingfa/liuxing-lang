# Zed 扩展（本地开发）

本目录包含 Liuxing 的编辑器扩展：

- `tree-sitter-lx/`：Liuxing 的 Tree-sitter 语法源与生成结果（Zed 用）
- `zed-lx/`：Zed 扩展（语言配置、高亮/大纲/括号/缩进查询、LSP 启动代码）
- `vscode-lx/`：VSCode 扩展（TextMate 语法高亮 + 零依赖 `lx lsp` 客户端）
- `winc-lx/`：Winc（上游 `DEEIX-AI/Winc`）声明式插件（`.syntax` 高亮 + `lx lsp` + 运行/检查/测试/构建/格式化命令）
- `.grammar-repo/`：本地开发用的 grammar Git 镜像（已被主仓库忽略）

## 本地安装

1. 跑一次 `extensions/build-zed-dev.sh`（一键脚本：装 wasm32-wasip2 target → 编译 zed-lx 的 wasm → 同步 grammar 镜像并刷新 `extension.toml`）。等价于手动依次执行 `cd extensions/zed-lx && cargo build --release --target wasm32-wasip2`、`git init .grammar-repo`（首次）、`extensions/sync-dev-grammar.sh`。
2. 在 Zed 命令面板执行 `zed: install dev extension`，选择 `extensions/zed-lx`。
3. 打开任意 `.lx` 文件，确认语言为 `Liuxing`。
4. 想要文件图标就在 `zed: icon theme selector` 里选 `Liuxing Icons`（默认图标主题不带 `.lx`）。

> **⚠️ `extension.toml` 的改动不要提交。** `build-zed-dev.sh` / `sync-dev-grammar.sh` 会把
> `[grammars.lx]` 的 `repository`/`rev` 改写成你本机 `.grammar-repo` 的 `file://` 绝对路径 +
> 镜像 commit SHA——这是本地开发态，换台机器就失效，也不能当发布 rev。发布正式扩展前
> 把这两行换回公开仓库 URL 与该仓库的 commit SHA，然后再提交（AI agent 同理：看到
> `extension.toml` 带 `file://` 路径时，先 `git checkout -- extensions/zed-lx/extension.toml`
> 还原再提交，别把本机路径带上主干）。

`[grammars.lx]` 的 `repository`/`rev` 由 `sync-dev-grammar.sh` 在同步时写入：它会按你本机 `.grammar-repo` 的实际位置生成 `file://` 路径并刷新 `rev`，因此**不要手改这两个字段**，也别把它提交成某台机器的绝对路径（仓库里的占位指向公开仓库）。发布正式扩展前把 grammar 放进公开仓库、`repository` 改成公开 URL、`rev` 取该仓库的 commit SHA；其余配置不用动。

## VSCode 本地安装

`vscode-lx/` 不需要 npm install 或构建，软链到扩展目录后重启窗口即可：

```sh
mkdir -p ~/.vscode/extensions
ln -sfn "$PWD/extensions/vscode-lx" ~/.vscode/extensions/wmf.liuxing-lang-0.0.1
```

它复用同一个 `lx lsp`：先找设置 `lx.languageServer.path`，再找 PATH 里的 `lx`，最后回退到仓库根的 `lx.sh`。详见 `vscode-lx/README.md`。

## Winc 本地安装

`winc-lx/` 是上游 Winc 的声明式插件，插件目录为 `extensions/winc-lx/plugins/lx/`。先把 `lx` 装进 PATH（仓库根执行 `./lx.sh install`），然后在 Winc 的「设置 › 模块」开启「插件」，再到「设置 › 插件 › 添加插件」选择该目录（或加载开发插件）。确保插件已启用并允许启动 `lx`；打开 `.lx` 文件后语言应显示为 `Liuxing`，工具栏会出现运行/检查/测试/构建按钮。

校验与打包：

```sh
winc plugin check extensions/winc-lx/plugins/lx
winc plugin pack extensions/winc-lx/plugins/lx -o /tmp/liuxing-lx.zip
```

详见 `winc-lx/README.md` 和插件自身的 `plugins/lx/README.md`。

要生成可分发的 VSIX：`cd extensions/vscode-lx && npm run package`，产物 `liuxing-lang-<版本>.vsix` 被 git 忽略。

## 当前能力

- Zed：Tree-sitter 语法高亮（含 `xml`...`` XML DSL 模板：标签名/属性名/属性值/注释/实体按 XML 语义着色，`${…}` 插值按普通 lx 表达式着色）、括号匹配、自动缩进、代码大纲
- VSCode：TextMate 语法高亮、括号/引号配对、注释与缩进规则、25 条 snippet（`fn`/`struct`/`match`/`iter`/`defer` 等）
- `lx.dsl.toml` 配置：Zed 语言 `lx DSL Config`（`path_suffixes=["lx.dsl.toml"]`，复用 tree-sitter-toml 语法与查询）/ VSCode 语言 `lx-dsl`（按文件名关联，专用 TOML 子集语法高亮）；两端都接入配置诊断与补全（节头 `dsl`/`dsl.node`、键名、`base`/`roots`、`render`/`text_render` 候选、`prefix` 占用），改配置联动刷新已打开 `.lx` 文档的 DSL 诊断。两端 `.lx` 也都注册了补全
- 注意：Zed 扩展自带 `[grammars.toml]`（与已装 TOML 扩展同仓库同 rev `342d9be…`）；卸载本扩展时 Zed 会按 grammar 键移除 `toml`，若装过官方 TOML 扩展，重载/重装一次该扩展即可恢复
- 文件图标：`.lx` 与 `lx.toml`、`lx.dsl.toml` 用项目 logo（`assets/logo.png` 派生的两份小图标）
  - Zed：扩展自带 `Liuxing Icons` 图标主题（`icon_themes/lx-icons.json`），在 `zed: icon theme selector` 里选它即可
  - VSCode：走 `contributes.languages[].icon`（`icons/lx-dark.png` / `icons/lx-light.png`），凡是"语言图标"生效的图标主题（含默认 Seti）都会用它
- 两者共用 `lx lsp`：实时诊断、悬停签名、分层文档符号、补全（`.lx` 与 `lx.dsl.toml`）；改子模块时父文件诊断会连带刷新，改 `lx.dsl.toml` 时打开着的 `.lx` 诊断也会刷新
- 跳转定义（`lx lsp`）覆盖六类：**局部变量**（`let`、形参、`if x is P(n, ..)` 等模式绑定、模板 `…${x}…` 插值里的变量，从使用处跳回声明处；hover 显示 `名字: 类型`）、限定路径 `@shape::poly::name()`、`use` 后裸名 `fib(10)`、`use` 行上的每一段（模块段跳文件、末段跳符号）、依赖别名 `use libpkg::hi;`（按 `lx.toml [deps]` + 依赖自己的 `[lib] path` 定位）、**标准库** `core::json::Json` 与内建方法调用 `'a'.is_ascii()`（跳进仓库 `core/<模块>.lx` 源码）。包根 = 最近的 `lx.toml` 所在目录，`@`/`self::`/`super::` 相对它解析；`core` 是编译器保留的命名空间（LX0295 禁止用户定义），固定解析到标准库源码目录。标准库目录按编译期 `CARGO_MANIFEST_DIR` 推导（`<仓库根>/core`），`LX_CORE_DIR` 环境变量可覆盖；源码树不可达的安装版二进制上 core 跳转降级为「不跳」，其余功能不受影响。方法调用命中标准库多文件同名实现时返回全部位置，编辑器列清单

LSP 服务器是编译器自带的 `lx lsp` 子命令（Rust，复用词法/语法/语义分析，不再依赖 Python）。`lib.rs` 启动时按 PATH 里的 `lx` → 仓库根 `lx.sh` 的顺序定位；两者都找不到时直接报错，不会静默不启动。

## 发布

### Zed

1. 把 `tree-sitter-lx/grammar.js` 与 `src/` 放进**公开**仓库（例如 `github.com/wangmingfa/tree-sitter-lx`），提交后取 commit SHA。
2. 改 `zed-lx/extension.toml`：`repository` 换成该公开 URL，`rev` 换成第 1 步的 SHA。
3. 本地先用 `zed: install dev extension` 验证；确认无误后把 `zed-lx/` 作为子模块提 PR 到 `zed-industries/extensions`。

`.grammar-repo` 是 `file://` 本地镜像，它的 commit 只能本机用，**不能**当发布 rev。

### VSCode

```sh
cd extensions/vscode-lx
npm run package                      # 先本地打包自测
npx --yes @vscode/vsce login wmf     # 用 Azure DevOps PAT 登录（只需一次）
npx --yes @vscode/vsce publish --no-dependencies
```

`package.json` 的 `publisher` 必须是 Azure DevOps 里真实存在的 publisher；版本号每次发布前递增。下架/回滚用 `npx --yes @vscode/vsce unpublish wmf.liuxing-lang`（市场有冷却期，慎用）。

### 发布前检查单

```sh
cd extensions/tree-sitter-lx && tree-sitter test          # 语料全绿
grep -c 'ERROR\|MISSING' test/corpus/*.txt                # 期望树里不该有 ERROR
cd .. && node vscode-lx/test/smoke.js                     # 扩展协议冒烟
cd .. && ./lx.sh fmt --check $(find examples -name "*.lx" | sort)  # 示例格式零差异
```

再确认 `extension.toml` 的 `rev` 与公开 grammar 仓库 HEAD 一致，两份 README 里的安装命令能直接复制运行。

## 已知语法限制

Tree-sitter 语法已补齐绝大多数构造（`tree-sitter parse $(find examples -name "*.lx")`：208 个示例里
201 个零 `ERROR`/`MISSING`；语料 33 条全绿）。已补：`@` 路径、属性（`#[test]`/`#[derive]`/
`#[ffi(…, borrow = […])]`）、`extern fn`/`async fn`/`.await`/`spawn` 前缀调用/
`task_group { … }` 块调用、`extern type`、`type` 别名、trait 关联类型、泛型 `impl<T>`、
`T?` Option 后缀（type 层统一收）、`..base` 函数式更新、`[.., t]` 数组头部省略、
`is` 模式表达式与 `&&` 守卫（`if x is Number(n, ..) && guard { … }`）/模式剩余项 `..`、
变参 `extern fn f(…, ...)`、`pub(all)`、字节字面量 `b'a'`、unit `()`、JSON 对象字面量
（任意表达式位置：嵌套对象、调用实参、数组元素；用 GLR 冲突
`[$._expression, $.struct_literal]` 与结构体字面量/条件块消歧，`json_literal.lx` 与 `json.lx`
已无 `ERROR`/`MISSING`）、`self` 方法调用等。

剩余 7 个文件的 `ERROR`/`MISSING`（Tree-sitter GLR 深层歧义，编译器与 LSP 均不受影响）：

- **JSON 对象模式**（`json_pattern.lx`、`is_pattern.lx`）：`{ "k": pat }` 对象模式尚未进语法
- **块形态 `catch`**（`{ … } catch { … }`，如 `catch.lx`）：catch 的表达式形态已支持，
  块后缀形态与语句层块歧义，grammar 注释与设计稿 §4 有记录
- **`self::` 模块路径**（`mod_calls.lx`）：`self` 作路径首段与 `self.closed` 字段访问歧义
- **嵌套块值 + 行尾无分号**（`statement_sep.lx`）：块 `}` 归属的 GLR 歧义（MISSING "}"）
- 另有 `const_top.lx`、`fn_value.lx` 各 2–3 处零星的语句/模式边界歧义

另一个独立缺口是**括号内跨行续写**：

```lx
let total = (1
    + 2)
```

编译器接受（词法在 `(` 里不产生换行记号），但 Tree-sitter 把换行当显式记号，括号内放不下行首运算符。这种写法只影响高亮，不影响编译与 LSP。

## 修改后要不要重新构建

| 改了什么 | 要做什么 |
| --- | --- |
| `languages/lx/*.scm`、`languages/lx-dsl/*.scm`、`config.toml` | 不用构建，Zed 运行时读查询文件，重开窗口或 `zed: reload extensions` 即可 |
| `zed-lx/extension.toml` 新增/修改 `[grammars.*]` | 需要重跑 `extensions/build-zed-dev.sh`（编译 grammar wasm 并重装 dev extension） |
| `crates/lx/src/lsp.rs`（`lx lsp`） | `cargo build` 或直接用 `lx.sh`（自动按需重建），再重启语言服务器 |
| `zed-lx/src/lib.rs` | `cargo build --release --target wasm32-wasip2`，再复制 `extension.wasm` 到已安装目录 |
| `vscode-lx/syntaxes/*.json`、`vscode-lx/language-configuration.json`、`vscode-lx/dsl-configuration.json`、`vscode-lx/package.json` | 不用构建，重载 VSCode 窗口即可 |
| `vscode-lx/extension.js`、`vscode-lx/lsp-client.js` | 重启 VSCode 窗口，或执行 `Liuxing: 重启语言服务器` |
| `tree-sitter-lx/grammar.js` | 跑 `tree-sitter-lx/build-wasm.sh`（内部先 `tree-sitter generate` 再编 wasm），再跑 `extensions/sync-dev-grammar.sh` 同步 grammar 镜像与 `rev` |
| `tree-sitter-lx/test/corpus/*.txt` | `cd extensions/tree-sitter-lx && tree-sitter test`（改期望树用 `--update`） |

`lx.wasm` 已经提交在仓库里，所以只改高亮、缩进、LSP 的话本机不需要任何 wasm 工具链。

## 重新生成 grammar 的 wasm

```bash
extensions/tree-sitter-lx/build-wasm.sh
extensions/sync-dev-grammar.sh   # 同步 grammar 镜像并刷新 extension.toml 的 rev
```

脚本需要本机工具链：wasi-sdk（clang，负责把 `parser.c` 编成 wasm）与 tree-sitter CLI。路径按「显式环境变量 → `$LX_BINARIES` → PATH / 常见安装位置」自动探测，不写死任何机器路径：

- `TREE_SITTER_CLI=/path/to/tree-sitter`：直接指定 tree-sitter CLI
- `WASI_SDK_PATH=/path/to/wasi-sdk`：直接指定 wasi-sdk（其下须有 `bin/clang`）
- `LX_BINARIES=<目录>`：旧用法，目录下含 `tree-sitter-cli/` 与 `wasi-sdk/`

找不到时会报缺哪个并给出对应的环境变量，不会静默失败。注意 tree-sitter 认的环境变量是 `TREE_SITTER_WASI_SDK_PATH`，只设 `WASI_SDK_PATH` 它会自己去联网下载 clang。另：tree-sitter 优化 wasm 用的 binaryen 走它自己的缓存目录（如 `~/.cache/tree-sitter/binaryen`），与上面工具链位置无关。

tree-sitter CLI 的 wasm 通道需要本机有 emcc 或 docker/podman；三者都没有时脚本会自动改用 wasi-sdk 的 clang 直接编译 `src/parser.c`（产物与 CLI 同形态：导出 `tree_sitter_lx`、内存由宿主提供），不需要额外装工具。

## 测试 LSP

LSP 与编译器同仓库同测试：

```bash
cargo test lsp::
```

VSCode 扩展另有一个不依赖 VSCode 的协议冒烟测试，会真正启动 `lx.sh lsp`（含 `lx.dsl.toml` 诊断/补全与扩展入口 stub）：

```bash
node extensions/vscode-lx/test/smoke.js
```
