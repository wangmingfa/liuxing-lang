# Liuxing（流星）· `lx`

<img src="assets/logo-badge.png" width="112" alt="Liuxing logo">

一门静态类型、面向系统编程的自研语言：语法现代、编译到 C99、产物是原生可执行文件，并配套完整的工具链与桌面开发生态。

核心语言规范见 [SPEC-CORE.md](docs/design/SPEC-CORE.md)，语言设计见 [DESIGN.md](docs/design/DESIGN.md)；设计思路借鉴了 Rust、MoonBit 等语言与开源社区实践。

## 亮点

- **零成本抽象到 C99**：编译器直接把 AST 降成 C99（不经 MIR），生成原生可执行文件，无虚拟机、无解释执行。
- **所有权与确定性清理**：Copy / Share / Move / Unique 复制语义与借用检查；易变数据由自动 GC 回收，确定性场景用 `defer` / `errdefer`。
- **现代类型系统**：泛型单态化、trait / trait object、默认方法、关联类型与 `dyn A + B` 交集；普通函数与闭包统一语法。
- **完整的错误处理**：`T raise E` 可恢复错误、`raise` / `raise?` / `or` / `?`、可选值 `T?` 与 `catch` panic 边界。
- **异步与并发**：`async fn` / `.await`、`spawn`、`with_timeout`，支持泛型异步函数与泛型 async 方法。
- **语言级正则与迭代器**：JS 风格正则字面量，核心库用纯 lx 实现 Thompson NFA + Pike VM；惰性迭代器链开箱即用。
- **一体化工具链**：`check` / `build` / `run` / `dev` / `fmt` / `test` / `bench` / `doc` / `new` 等命令齐全，内置 LSP，教程与设计稿中的代码块可真实编译、运行并校验输出。
- **纯 lx 标准库与热重载**：`core/` 算法层以 lx 实现；`lx dev` 支持热模块与状态快照，桌面生态（[lxui](https://github.com/wangmingfa/lxui)、[linc](https://github.com/wangmingfa/linc)、[lxpf](https://github.com/wangmingfa/lxpf)）独立维护。

## 安装 `lx`

当前提供 macOS（arm64 / x86_64）预编译包，也支持从源码构建。

### 方式一：预编译包（macOS）

到 [GitHub Releases](https://github.com/wangmingfa/liuxing-lang/releases) 下载对应架构的 `lx-<版本>-macos-<架构>.tar.gz`，解压后把其中的 `lx` 放进 `PATH`：

```sh
tar -xzf lx-*-macos-*.tar.gz
mkdir -p ~/.local/bin
cp lx-*/lx ~/.local/bin/
export PATH="$HOME/.local/bin:$PATH"
lx --version
```

### 方式二：从源码构建

需要 Rust 工具链（stable）与系统 C 编译器（macOS 为 Xcode Command Line Tools）：

```sh
git clone --recursive https://github.com/wangmingfa/liuxing-lang.git
cd liuxing-lang

# 仅构建 release 版编译器：target/release/lx
cargo build --release -p lx

# 或者安装到 PATH（之后源码更新时自动重建，无需重装）
./lx.sh install
lx --version
```

## 快速开始

新建 `hello.lx`：

```lx
fn main() {
    println("Hello, Liuxing")
}
```

运行：

```sh
lx run hello.lx
```

也可以直接体验仓库里的示例：

```sh
lx run examples/basics/hello.lx
lx check docs/tutorial/00.index.md
```

## 文档

- [官方教程](docs/tutorial/00.index.md)（01 认识语言 → 24 构建与包管理）
- [完整参考手册](docs/tutorial/22.reference.md)（语法、内置 API、诊断码、CLI、环境变量）
- [语言设计](docs/design/DESIGN.md) 与 [核心规范](docs/design/SPEC-CORE.md)
- [开发进度与已知限制](PROGRESS.md)

## 未来规划

- 持续补齐语言边角：泛型 trait / async 组合、错误路径覆盖与诊断体验。
- 完善标准库、包管理与预编译包生态，提升工具链性能和跨平台一致性。
- 打磨 LSP、格式化、文档与测试工具，让编辑器集成体验更顺滑。
- 推进桌面开发生态：[lxui](https://github.com/wangmingfa/lxui) 界面框架、[lxpf](https://github.com/wangmingfa/lxpf) 平台层与 [linc](https://github.com/wangmingfa/linc) 编辑器持续迭代。

## 许可证

本项目采用 **MIT + NO CLAUDE License（MITNC-1.0）**，全文见 [LICENSE](LICENSE)，SPDX 标识 `LicenseRef-MITNC-1.0`。

- 对除“排除方”以外的所有人，条款与 MIT 一致：可自由使用、复制、修改、合并、发布、分发、再许可和出售，只需保留版权声明、许可声明与排除条款。
- “排除方”指 Anthropic, PBC 及其关联方、代表其行事的员工与承包商，以及由其拥有或控制的爬虫、训练/评测流水线、模型与产品；对这些方不授予任何权利。
- 该许可证属于 source-available，而非 OSI 认可的开源许可证；原文与说明见 [the-shop/mitnc](https://github.com/the-shop/mitnc)。
