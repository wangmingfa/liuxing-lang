# Winc 扩展（本地开发）

`extensions/winc-lx/` 是 Liuxing 的 Winc 声明式插件，位于 `extensions/winc-lx/plugins/lx/`，按 Winc Registry v1 布局组织，提供：

- `.lx` 语言定义与 Winc 运行时 `.syntax` 语法高亮（关键字、嵌套块注释、字符串/模板、属性、数字、运算符、类型/函数角色推断）
- `lx lsp` 语言服务器（诊断、补全、悬停、跳转定义等）
- 工具栏 / 菜单 / 命令面板命令：Run File（`ctrl+alt+n`）、Check File、Test File、Build File、Format File
- `lx fmt` 格式化器接入（通过 `{temp-file}`，可配合 format-on-save）
- `lx check` 问题匹配（Check File 在 macOS/Linux 经 `scripts/lx-check.sh` 输出单行 `file:line:col: error[LXxxxx]: message`）
- 复用 `extensions/vscode-lx/snippets/lx.json` 的代码片段

它与 Linc（`packages/linc`）无关：这里的 Winc 指上游 `DEEIX-AI/Winc`。

## 本地开发与校验

1. 在仓库根把 `lx` 装进 PATH（或在运行 Winc 前把构建产物目录加入 PATH）：

   ```sh
   ./lx.sh install
   ```

2. 用 Winc 自带校验器检查插件清单、语法和引用：

   ```sh
   winc plugin check extensions/winc-lx/plugins/lx
   ```

3. 在 Winc 里打开 **设置 → 模块** 启用「插件」，再到 **设置 → 插件 → 添加插件** 选择
   `extensions/winc-lx/plugins/lx` 文件夹（或「加载开发插件」）。启用插件并按提示允许启动 `lx`。

4. 打包成可安装 ZIP（可选）：

   ```sh
   winc plugin pack extensions/winc-lx/plugins/lx -o /tmp/liuxing-lx.zip
   ```

## 文件结构

```text
extensions/winc-lx/
└── plugins/
    └── lx/
        ├── plugin.json       # Winc 插件清单：语言、LSP、格式化、命令、按钮、菜单、快捷键
        ├── lx.syntax         # Winc 运行时语法定义
        ├── README.md         # 插件说明
        ├── LICENSE
        ├── CHANGELOG.md
        ├── locales/          # en-US / zh-CN 界面文案
        ├── snippets/lx.json  # lx 代码片段（与 VSCode 扩展共用）
        └── scripts/lx-check.sh  # 把 lx check 双行诊断转成 Winc problemPattern 单行格式
```