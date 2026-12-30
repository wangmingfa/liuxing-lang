# 流星语言 `.lxpkg` 预编译包设计 v1（MVP）

> 状态：MVP 已实现（2026-12-29）。目标是把不常变的纯 Lx 库包预编译成
> 「接口声明 + 目标对象」的归档，消费方只编译自己的代码并直接链接预编译对象。
> 本文记录首版约定、格式、工作流与明确边界；后续扩展（远程下载、多文件包、
> 泛型薄壳、依赖链）在文末列出。

## 1. 动机与边界

`lx run packages/linc` 这类项目每次都要重新生成并编译大量稳定依赖的 C 单元。
把 `core`/`lxui` 等稳定库预编译后，消费方构建只需处理自己的源码。

MVP 有意只做最小闭环：

- 支持：**纯 Lx 库包、单文件 `lib.lx`、无 `[deps]`、无 `[[ffi]]`、无 bin、
  无泛型/`trait`/`dyn`/顶层全局变量/`derive`/`trait impl`、仅 host 目标平台、
  仅本地归档路径**。
- 消费方依赖别名必须等于预编译包名（直接复用现有包前缀与符号命名，不做符号重映射）。
- 公开接口允许普通 `pub fn`、结构体/枚举/类型别名/常量及公开类型上的 inherent `impl`
  方法；返回类型支持 `T raise E` / `T raise?`。
- `core` 因内嵌 prelude、泛型单态化与工具链耦合，不作为普通 `.lxpkg`；更适合
  与编译器绑定的 sysroot（后续事项）。

## 2. 归档格式（`lxpkg-v1`）

零额外依赖的简单二进制容器，带 magic 与整包 FNV-1a 校验：

```text
"LXPACK1\n"
u32 meta_len + meta(key=value 文本，含 format/name/version/target/abi/object)
u32 file_count + (u32 path_len + path + u64 data_len + data)*
u64 checksum
```

- 文件路径必须是安全相对路径（拒绝绝对路径、`..`、反斜杠）。
- 成员固定为 `lib.lx`（接口 stub）与 `lib/lxpkg_<name>.o`（唯一对象）。
- `meta.abi` 是 `compiler_fingerprint()`：版本 + 缓存规则版本 + 前端哈希 + core prelude；
  任何不匹配直接拒绝并提示用当前 `lx` 重新 `lx pack`。
- `meta.target` 为目标三元组，消费端构建目标不一致时报 `LX0401`。

## 3. 接口 stub 与 `#[lxpkg]`

`lx pack` 用编译器自己的 lexer/parser 解析库源码，生成只含公开声明的 `lib.lx`：

- `pub struct/enum/type/const` 保留（私有类型/常量也保留以支撑公开签名）。
- `pub fn` 与公开类型上的 `impl` 方法改为 `#[lxpkg] ...;` 无体声明，codegen 对无体函数
  只发射原型，不生成实现；调用方仍走正常类型检查与 C ABI。
- 生成时拒绝 MVP 不支持的语言特性（泛型、trait、模块、顶层全局、`extern`、
  `async`/`blocking`、可选/默认参数、字段默认值、公开函数属性、trait impl、元组结构体、
  `dyn` 类型等），报 `LX0403` 并指出具体项。
- 至少需要一个公开顶层项作为驱动锚点，否则同样报 `LX0403`。

## 4. 打包流程（`lx pack`）

```sh
lx pack packages/math -o math.lxpkg
# 默认输出：<包目录>/<name>-<version>-<target>.lxpkg
```

1. 校验 `lx.toml`（纯库、无 deps/ffi/bin）与单文件限制（包内不能有其它 `.lx`）。
2. 生成接口 stub 并确定锚点（第一个公开顶层项）。
3. 在临时目录构造驱动包 `[deps] <name> = { path = <包绝对路径> }`，开启
   `dce::DisableTrimGuard`，调用 `lx build --split --emit-c` 生成 C 单元。
4. 取包单元 `u_<unit_file_name(name)>.c`，用 `BuildSpec::default_for("-O1", host)`
   加 `-fPIC` 编译为 `lxpkg.o`。
5. 写入归档。临时驱动包在完成后删除。

`DisableTrimGuard` 防止打包编译时 DCE 删除公开函数或它们依赖的 core 辅助函数。

## 5. 消费方用法与构建接入

```toml
[deps]
math = { lxpkg = "../math.lxpkg" }
```

- `manifest` 解析 `lxpkg` 为 `DepSource::LxPkg`（与 `path`/`git` 互斥）。
- `lxpkg::extract` 校验归档校验和、ABI 指纹、目标平台，并校验元数据包名与依赖别名一致
  （不一致报 `LX0402`）；抽取到 `<cache_root>/lxpkg/v1/<name>-<hash>/`，生成普通
  `lx.toml` + `lib.lx` 接口 + 对象，`.done` 标记缓存命中；内容哈希变化自动换目录。
- 依赖图节点通过 `PkgNode.prebuilt` 记录归档路径、哈希、目标与对象路径；`lx.lock`
  记录相对归档路径 `lxpkg = "..."` 与内容 `hash = "..."`，`--locked` 可发现漂移。
- 构建时：
  - `collect_prebuilt_objects` 收集对象并校验 `--target` 与包目标一致（`LX0401`）。
  - 存在预编译对象时启用 `DisableTrimGuard`，保留可能被预编译对象引用的 core 单元。
  - split 与非 split 链接路径都把预编译对象加入对象列表，并以对象内容 FNV64 参与
    链接缓存键（`lxpkg-<hash>`），因此重打包后自动失效重链。
- `lx check` 通过抽取后的 stub 正常做类型检查；`lx run`/`lx build` 链接预编译对象。

## 6. 明确不做（MVP）

- 远程下载/仓库协议、签名与发布流程（本期仅本地路径）。
- 多文件包、模块级接口元数据、依赖链打包、跨平台交叉打包。
- 泛型/`trait`/`dyn` 公开接口（未来可做「预编译具体实现 + 泛型薄壳源码模板」）。
- 符号重映射、全局初始化合并、`core`/`lxui` 级大包的打包验收。

## 7. 验证

- 单元测试：归档 roundtrip 与校验和、公开项接口 stub 生成。
- 集成测试 `crates/lx/tests/lxpkg.rs`：
  - `lx pack` → 消费方 `lx check` / `lx run`（结构体、常量、方法、函数）；
  - 重打包后消费方自动链接新对象；
  - 归档损坏、依赖别名不一致给出诊断；
  - 公开接口 `T raise E` 可打包并被消费方 `or` 处理。
