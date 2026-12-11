# 文档目录

- `tutorial/`：官方教程，按学习顺序拆分（01 认识语言 → 18 语法速查），入口 [tutorial/00.index.md](tutorial/00.index.md)。
- `design/`：专题设计规范，记录实现口径与决策（资源管理、异步与并发等），不按学习顺序组织。

两类文档里的 `lx` 代码块都是活的：`lx check docs/*/*.md --verify-output` 会把每块当成独立编译单元检查，并核对行尾 `// 输出` 注释；`lx run` 能跑含 `fn main` 的块。
