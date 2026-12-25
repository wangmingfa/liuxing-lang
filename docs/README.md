# 文档目录

## `tutorial/` —— 官方教程

按学习顺序拆分（01 认识语言 → 18 语法速查），入口 [tutorial/00.index.md](tutorial/00.index.md)。

教程与设计稿里的 `lx` 代码块是活的：`lx check docs/tutorial/*.md docs/design/*.md --verify-output` 会把每块当成独立编译单元检查，并核对行尾 `// 输出` 注释；`lx run` 能跑含 `fn main` 的块。CI 门禁跑的就是这条。**块跑不通就算失败**——编不过、运行时 panic、非零退出都红，不再降级成「跳过」；要演示 panic 的块在围栏写 `should-panic`，那种块反过来要求非零退出。设计稿里尚未实现的语法块用 `no-run` 显式标注（见根目录 README 的「设计稿的门禁口径」）。

## `design/` —— 设计文档

不按学习顺序组织，记的是实现口径与决策：

- [DESIGN.md](design/DESIGN.md)：总体设计（闭包、GC、运行时、并发等决议）
- [SPEC-CORE.md](design/SPEC-CORE.md)：核心语言规范，§17 是诊断码表
- [流星语言资源、异步与并发设计规范-v1.1.md](design/流星语言资源、异步与并发设计规范-v1.1.md)：资源管理、异步与并发专题

设计文档里的代码块是**规范示意**，片段之间依赖前文定义，不保证独立可编译，因此不纳入 `--verify-output`。

## `pitfalls/` —— 踩坑与优化记录

记录真实踩过的坑、性能优化手段、失败尝试和验证方法；与 `design/` 的设计决策、`tutorial/` 的教学内容分开。入口 [pitfalls/README.md](pitfalls/README.md)。

- [benchmark性能优化-v1.md](pitfalls/benchmark性能优化-v1.md)：24 项四语 benchmark 相对 Rust 压到 10% 以内的根因、优化与失败尝试。
- [benchmark性能优化-v2.md](pitfalls/benchmark性能优化-v2.md)：四语 24 项 benchmark 相对 Rust/Go/MoonBit 全部 ≤ +10% 的根因与验证（C11 循环展开、洞式下滤、提前摘根后缀分配门控）。

`pitfalls/` 是实践记录，代码片段仅用于说明，不纳入教程/设计稿的 `--verify-output` 门禁。
