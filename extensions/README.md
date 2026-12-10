# Zed 扩展（本地开发）

本目录包含 Liuxing 的 Zed 语言扩展：

- `tree-sitter-lx/`：Liuxing 的 Tree-sitter 语法源与生成结果
- `zed-lx/`：Zed 扩展（语言配置、高亮/大纲/括号/缩进查询、LSP 启动代码）
- `.grammar-repo/`：本地开发用的 grammar Git 镜像（已被主仓库忽略）

## 本地安装

1. 跑一次 `extensions/sync-dev-grammar.sh`：把 `tree-sitter-lx` 的语法同步到本地 grammar 镜像（`extensions/.grammar-repo`），并刷新 `zed-lx/extension.toml` 里的 `repository` 与 `rev`。
2. 在 Zed 命令面板执行 `zed: install dev extension`，选择 `extensions/zed-lx`。
3. 打开任意 `.lx` 文件，确认语言为 `Liuxing`。

`[grammars.lx]` 的 `repository` 是 `file://` 绝对路径，这是 Zed 官方支持的本地开发写法，只能在本机用。发布正式扩展前必须把 grammar 放进公开仓库并把 `repository` 改成公开 URL，`rev` 取该仓库的 commit SHA；其余配置不用动。

## 当前能力

- Tree-sitter 语法高亮
- 括号匹配、自动缩进、代码大纲
- LSP：同文件内的定义跳转、引用查找、悬停、分层文档符号

LSP 是仓库内的轻量 Python 服务：`zed-lx/lsp/lx-lsp.py`。`lib.rs` 先按扩展自身目录找 `lsp/lx-lsp.py`，再从工作区根逐级向上找 `extensions/zed-lx/lsp/`，所以工作区打开仓库根、仓库子目录或扩展目录本身都能启动；两处都找不到时直接报错，不再静默不启动。

## 修改后要不要重新构建

| 改了什么 | 要做什么 |
| --- | --- |
| `languages/lx/*.scm`、`config.toml` | 不用构建，Zed 运行时读查询文件，重开窗口或 `zed: reload extensions` 即可 |
| `lsp/lx-lsp.py` | 不用构建，重启语言服务器（改完保存后 Zed 一般会自动重启） |
| `zed-lx/src/lib.rs` | `cargo build --release --target wasm32-wasip2`，再复制 `extension.wasm` 到已安装目录 |
| `tree-sitter-lx/grammar.js` | 跑 `tree-sitter-lx/build-wasm.sh` 重新生成 `lx.wasm`，再跑 `extensions/sync-dev-grammar.sh` 同步 grammar 镜像与 `rev` |
| `tree-sitter-lx/test/corpus/*.txt` | `cd extensions/tree-sitter-lx && tree-sitter test`（改期望树用 `--update`） |

`lx.wasm` 已经提交在仓库里，所以只改高亮、缩进、LSP 的话本机不需要任何 wasm 工具链。

## 重新生成 grammar 的 wasm

```bash
extensions/tree-sitter-lx/build-wasm.sh
extensions/sync-dev-grammar.sh   # 同步 grammar 镜像并刷新 extension.toml 的 rev
```

脚本用数据盘上的工具链（不占系统盘）：

- `/Volumes/Data/Binaries/wasi-sdk`：wasi-sdk 34 的 clang，负责把 `parser.c` 编成 wasm
- `/Volumes/Data/Binaries/tree-sitter-cli/tree-sitter`：tree-sitter 0.27 的 CLI
- `~/.cache/tree-sitter/binaryen`：软链到 `/Volumes/Data/Binaries/binaryen`，tree-sitter 用它优化 wasm

换机器时，装好 tree-sitter CLI 和 wasi-sdk，用 `LX_BINARIES=<目录> TREE_SITTER_CLI=<路径> build-wasm.sh` 覆盖默认位置即可。注意 tree-sitter 认的环境变量是 `TREE_SITTER_WASI_SDK_PATH`，只设 `WASI_SDK_PATH` 它会自己去联网下载 clang。

## 测试 LSP

```bash
cd extensions/zed-lx/lsp
python3 -m unittest test_lx_lsp.py -v
```
