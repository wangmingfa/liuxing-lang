# Zed 扩展（本地开发）

本目录包含 Liuxing 的 Zed 语言扩展：

- `tree-sitter-lx/`：Liuxing 的 Tree-sitter 语法源与生成结果
- `zed-lx/`：Zed 扩展（语言配置、高亮/大纲/括号/缩进查询、LSP 启动代码）
- `.grammar-repo/`：本地开发用的 grammar Git 镜像（已被主仓库忽略）

## 本地安装

1. 确认 `zed-lx` 里的 `extension.toml` 指向正确的本地 grammar 镜像 rev。
2. 在 Zed 命令面板执行 `zed: install dev extension`，选择 `extensions/zed-lx`。
3. 打开任意 `.lx` 文件，确认语言为 `Liuxing`。

## 当前能力

- Tree-sitter 语法高亮
- 括号匹配、自动缩进、代码大纲
- LSP：同文件内的定义跳转、引用查找、悬停、分层文档符号

LSP 是仓库内的轻量 Python 服务：`zed-lx/lsp/lx-lsp.py`。扩展启动它时以当前工作区根目录拼接路径，因此请把 `liuxing-lang` 仓库根目录作为 Zed 工作区打开。

## 测试 LSP

```bash
cd extensions/zed-lx/lsp
python3 -m unittest test_lx_lsp.py -v
```
