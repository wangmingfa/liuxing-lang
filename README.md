# Liuxing（流星）· `lx`

<img src="assets/logo-badge.png" width="112" alt="Liuxing logo">

一门系统级编程语言。设计文档 [docs/design/DESIGN.md](docs/design/DESIGN.md)（v0.3），核心语言规范 [docs/design/SPEC-CORE.md](docs/design/SPEC-CORE.md)（v1.60，§17 为诊断码表）。

**新手从这里开始：[官方教程](docs/tutorial/00.index.md)**（01 认识语言 → 18 语法速查）；设计专题在 [docs/design/](docs/design/)。

## 设计借鉴

Liuxing 的设计借鉴了 Rust、MoonBit 等语言的优秀理念，也受益于开源社区的诸多实践，在此一并致以诚挚的感谢。

## 语言特色

- **零成本抽象到 C99**：编译器直接把 AST 降成 C99（不经 MIR），产物是原生可执行文件——没有虚拟机、没有解释执行。
- **所有权 + 借用检查**：Copy / Share / Move / Unique 四类复制语义，移动即所有权转移；借用冲突在编译期报错（LX0216/LX0217），支持字段级部分移动。
- **自动 GC + 确定性清理**：闭包捕获环境、字符串缓冲、`Vec`/`Map`/`Set` 数据缓冲由非移动标记-清除 GC 自动回收（按堆字节预算自适应触发）；需要确定性的场景用 `defer` / `errdefer` 逆序清理。
- **函数与闭包统一**：普通函数与闭包同一套类型与调用语法，捕获全自动，`fn` 可协变成 `fn mut`。
- **trait + 泛型单态化**：trait 声明/实现/默认方法/继承/关联类型齐全（支持跨模块同名 trait、trait 泛型参数 `trait Convert<T>`、方法自身泛型参数 `fn m<U>(...)` 与方法 `async`/`blocking` 修饰，实参贯通 impl/约束/父 trait/trait object，同一类型可实现同一泛型 trait 的多个实参实例并按实参/返回类型消歧），`dyn Trait` 借用胖指针与拥有式 trait object（`dyn Trait`/`Box<dyn Trait>`，`Box::new` 装箱与 vtable 析构），带 `async fn` 的 trait 也可作为 trait object 调用异步方法并 `.await`；支持 `&dyn A + B` 多 trait object 交集（含 `&mut`、拥有式、`Box`、`Vec` 与向上强转）；内建 `IntoIterator` 具备 `type Item; fn into_iter(&self): Iter<Self::Item>` 协议，用户类型 `impl` 后可 `for x in f`，也可作为 `&dyn IntoIterator<Item = T>` 迭代；泛型在调用点单态化成具体 C 类型，运行时零开销。
- **泛型 `async fn`**：泛型自由异步函数与泛型 `impl` 目标的异步方法按实参单态化生成状态机，支持 `.await`、真挂起、`spawn`/`with_timeout` 与 `raise E`；trait 声明中方法自身带泛型参数的异步方法与内建容器上的异步方法仍报 LX0301。
- **错误处理三通道**：`T raise E` 可恢复错误（自动上抛、`raise`/`or` 就地处理、`raise?` 多态）+ 可选值 `T?` + `?` 传播 + `catch` 运行时 panic 边界；旧的 `Result<T,E>`/`Result::Ok`/`Result::Err` 已退役并报 `LX0358`，静默丢弃可选值会告警。
- **语言级正则表达式**：表达式起始位置直接写 JS 风格字面量 `/pattern/flags`（`i`/`m`/`s`/`g`），编译期校验语法与标志并报 `LX1011`；核心 `core::regex` 用纯 lx 的 Thompson NFA + Pike VM 实现（线性时间、无回溯），支持捕获组、非捕获组、惰性量词、字符类、`\b`/`\B` 与 `$0`/`$1` 替换模板，`Regex` 类型无需 import，动态构造走 `Regex::compile`/`compile_flags`；`lx fmt` 保留字面量原文，Linc 搜索已迁移。
- **惰性迭代器链**：`v.iter().map(f).filter(g).take(3)` 一路链式接下去，句柄是小结构、可复制。
- **编译期变量**：源码写 `LX_<KEY>`，编译时自动注入为常量。内置 `LX_PKG_VERSION` / `LX_PKG_NAME` 取当前包 `lx.toml` 的 `version` / `name`，`LX_OS` / `LX_ARCH` / `LX_TARGET` 取目标平台（`--target` > `LX_TARGET` > 宿主）；任意 `LX_<KEY>` 可在 `lx.toml [consts]` 里声明字符串/整数/布尔字面量或 `env` / `git` / `date` / `pkg` 规则，用 `[consts.<os>]` 按目标操作系统覆盖/补充，并可被命令行 `-D KEY=VALUE` 或环境 `LX_DEFINE_<KEY>` 全局覆盖（优先级 `-D` > 环境 > `[consts.<os>]` > `[consts]`）；入口包版本还可用 `-D PKG_VERSION=v1.2.3` / `LX_DEFINE_PKG_VERSION` 覆盖 `LX_PKG_VERSION` 与 `{ pkg = "version" }`（依赖包各自版本不变，方便 release 传 git tag）。不引用不注入、规则引用时才求值，各依赖包取各自的值，缺值报 `LX0292`。
- **模块系统 v2**：目录即模块树、`@` 包根、全路径符号键、跨模块重名、`use ... as`、`lx.toml [deps]` 本地路径 / git 仓库依赖 + `lx.lock` 锁定。
- **工具链一体**：`check` / `build` / `run` / `pack` / `dev` / `fmt` / `doc` / `test` / `bench` / `du` / `lsp`（根目录 `./bench-compare.sh` 可并排对比 Lx 与 Rust / Go / MoonBit 同名基准）；教程与设计稿里的代码块是活的——真的编译、运行并逐行核对输出；`lx pack` 可把纯 Lx 库包打成 `.lxpkg` 预编译包（接口 stub + 目标对象），消费方在 `lx.toml` 用 `alias = { lxpkg = "path" }` 引入后只编译自己的代码（MVP 边界见 [lxpkg 设计稿](docs/design/流星语言lxpkg预编译包设计-v1.md)）。
- **标准库用 lx 自己写**：`core/` 的算法层（字符串、`Vec`、`Map`、`Set`、JSON、正则）用 lx 实现，与内建逐项对齐；`lx::hot` 提供热重载快照 TLV 编解码与资源句柄层，`#[derive(Hot)]` 为结构体/枚举自动生成快照编解码并实现 `lx::hot::HotState`，lxui 统一运行时的 `run_app` 可零代码导出 HotApp ABI；`#[export(symbol = "...")]` 可把顶层函数导出为共享库 C 符号（`lx build --dev-module` 产出热模块，`lx-dev-host` 负责加载与状态交接）。

## 当前进度与开发细节

编译器各模块状态、测试数量、CLI 用法、代码生成覆盖范围、已知限制、语法要点与路线图，见 **[PROGRESS.md](PROGRESS.md)**。

## 许可证

本项目采用 **MIT + NO CLAUDE License（MITNC-1.0）**，全文见 [LICENSE](LICENSE)，SPDX 标识 `LicenseRef-MITNC-1.0`。

- 对除“排除方”以外的所有人，条款与 MIT 一致：可自由使用、复制、修改、合并、发布、分发、再许可和出售，只需保留版权声明、许可声明与排除条款。
- “排除方”指 Anthropic, PBC 及其关联方、代表其行事的员工与承包商，以及由其拥有或控制的爬虫、训练/评测流水线、模型与产品（Claude、Claude Code、ClaudeBot 等）；对这些方不授予任何权利，并明确保留文本与数据挖掘权（含欧盟 2019/790 第 4(3) 条）。
- 该许可证属于 source-available，而非 OSI 认可的开源许可证（开源定义不允许针对特定组织设限）。许可证原文与说明见 [the-shop/mitnc](https://github.com/the-shop/mitnc)。
