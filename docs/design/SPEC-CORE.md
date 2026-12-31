# Liuxing 核心语言规范：语法与类型系统

v1.60（版本元数据可用命令行/环境覆盖：`-D PKG_VERSION=...` / `--define` 与 `LX_DEFINE_PKG_VERSION` 覆盖入口包的 `LX_PKG_VERSION` 及入口包 `{ pkg = "version" }` 规则，`PKG_NAME` 同理；覆盖值恒按 `str`、不要求语义化版本、可补缺失的 `[package] version`；只作用于入口包（`pkgs[0]`），依赖包仍取各自 `lx.toml`，不影响依赖版本校验/锁文件；优先级 `-D` > `LX_DEFINE_PKG_VERSION`；`OS`/`ARCH`/`TARGET` 仍不可覆盖；新增 `crates/lx/tests/pkg_version_override.rs`，教程 3.5.1/24.build/附录/README/USAGE 同步）

v1.59（编译期变量按目标系统区分：新增内置 `LX_OS` / `LX_ARCH` / `LX_TARGET`（目标取 `--target` > `LX_TARGET` > 宿主，`build`/`run`/`check` 支持 `--target`，别名 darwin/osx→macos、win/win32→windows），清单支持 `[consts.<os>]` 子表按目标 OS 覆盖/补充基础 `[consts]`；优先级 `-D` > `LX_DEFINE_*` > `[consts.<os>]` > `[consts]`，只在其它 OS 定义且无基础默认值引用报 `LX0292`；目标纳入 PackageGraph 调试/展开缓存键；新增 `crates/lx/tests/consts_target.rs`，教程 3.5.1、24.build、附录、README 同步）

v1.58（编译期变量通用化：除内置 `LX_PKG_VERSION` / `LX_PKG_NAME` 外，任意 `LX_<KEY>` 可由 `lx.toml [consts]` 声明（字符串/i64/bool 字面量或 `{ env = "VAR", default = "..." }` / `{ git = "short" | "rev", default = "..." }` / `{ date = "utc" | "unix" }` / `{ pkg = "name" | "version" }` 规则），并可由命令行 `-D KEY=VALUE`（`lx build`/`run`/`check`/`test`/`bench` 均支持）或环境变量 `LX_DEFINE_<KEY>` 全局覆盖；优先级 `-D` > `LX_DEFINE_*` > 包 `[consts]`；只注入被引用的变量，规则引用时才求值，缺值统一 `LX0292`，清单键名/规则写法非法报 `LX0278`；全局定义与注入值纳入检查/代码生成缓存键；新增 `crates/lx/tests/compile_consts.rs`，教程 3.5.1、24 构建文档、附录及 README 同步）

v1.57（新增编译期内置包版本常量 `LX_PKG_VERSION: str`：源码引用时在展开阶段把所属包 `lx.toml` 的 `[package] version` 注入该包根模块为 `const LX_PKG_VERSION`，子模块按裸名向上查找，各依赖包各自取自己的版本；不引用则零注入，引用了但清单未写 `version` 报 `LX0292`；修正 `check_consts` 按模块校验常量初值；linc/lxui 的 `version()` 改走 `LX_PKG_VERSION`；新增 `crates/lx/tests/pkg_version.rs`，教程 3.5.1、SPEC §11、`22.reference.md` 同步）

v1.56（正则表达式进入编译器与核心标准库：新增 JS 风格正则字面量 `/pattern/flags`（表达式起始位置按正则扫描，`//`/`/*` 仍为注释；`i`/`m`/`s`/`g` 标志不得重复或未知），编译期由 Rust 校验器检查模式语法/标志并把模式偏移映射到源码（`LX1011`），合法字面量降级为 `core::regex::regex_literal(pattern, flags)`；新增纯 lx 核心模块 `core/regex.lx`（递归下降模式解析器 + Thompson NFA + 有序线程 Pike VM，线性时间无回溯，UTF-8 字节偏移、捕获组/非捕获组/惰性量词/字符类/`\b`/`\B`/替换模板 `$0`/`$1`/`${12}`/`$$`），`Regex` 进入 sema prelude（无需 import），提供 `Regex::compile`/`compile_flags`/`pattern`/`flags`/`is_global`/`escape`/`test`/`exec`/`find_all`/`find_all_limit`/`replace`/`replace_all`/`split`/`splitn`；`g` 仅影响 `replace` 首处/全部，`exec`/`test` 无状态；模式语法限制：括号嵌套 64、捕获组 64、量词上界 1024、NFA 指令 32768，不支持环视/反向引用/`(?i)`/`\p{...}`；`lx fmt` 将字面量作为 opaque literal 保留原文；Linc `search.lx` 迁移到 `core::regex`，`syntax.lx` 识别正则字面量；新增 `crates/lx/tests/regex_literal.rs`，SPEC §2.4/§6.25/§17、教程 5.16、README 同步）

v1.55（错误路径 `T raise E` 剩余位置收口：trait 方法可声明具体 `raise E`，`&dyn Trait`/拥有式 `dyn` 方法调用按效应自动上抛或由 `or`/`catch` 消费，trait 默认方法与泛型 trait 约束分派同样生效；`subst_ty` 保留枚举具名字段/泛型实例函数类型中的 `raise E`，不再静默降级为纯函数；`raise?` 在类型别名形参回调、结构体字段与局部变量注解中按构造点/初值具体化，结构体字段预扫覆盖直接函数路径与简单局部函数值绑定，支持简写字段 `S { cb }` 及枚举具名变体简写输出参数适配，同字段多处构造冲突只报一次 `LX0352`；类型别名隐藏的返回位置内嵌 `raise?` 统一报 `LX0354`，`extern` 的 `raise?` 只保留一条范围提示；回归见 `tests/core/raise_remaining.lx` 与 `raise_polymorphism.rs`）

v1.54（泛型 `async fn` 与泛型 `impl` 的 `async` 方法落地：泛型自由函数按实参单态化为独立状态机/poll，泛型 `impl` 目标的固有/关联/自身泛型 async 方法及 async trait impl/默认 async 方法按实例登记并延迟生成 poll；泛型 async 调用返回替换后的 `Future<T>`，支持 `.await`、真挂起、`spawn`/`with_timeout`、`raise E`；trait 声明中方法自身带类型参数的 async 方法、内建类型（含 `Vec`/`Map`/`Set`）上的 async 方法仍报 `LX0301`。新增 `tests/core/generic_async.lx` 与 `crates/lx/tests/generic_async.rs`（5 例含 `--split` 与负向诊断），教程 19、trait 异步方法设计稿同步）

v1.53（同一类型支持实现同一泛型 trait 的多个实参实例：`impl Convert<i64> for X` 与 `impl Convert<str> for X` 可共存，方法身份按 `(目标类型, trait 实例键, 方法名)` 区分；具体调用按实参类型 probe 选择，无参方法按期望返回类型消歧，多候选均匹配报 `LX0262`，同一实例重复实现报 `LX0231`；默认方法体绑定当前实例并支持父 trait 方法回落，泛型约束多实例、`&dyn Trait<...>` vtable、泛型 impl 模板与泛型 trait 的泛型方法按完整实参键分派；泛型 trait 实例符号追加 `__tr_<实例键>`，fcache 格式扩 Lowered::MethodTrait 并升至 `LXFEC012`/`LXFEZ012`；新增 `tests/core/trait_multi_instance.lx` 与 `crates/lx/tests/trait_multi_instance.rs`，教程 12、trait 泛型设计稿、SPEC 与 `22.reference.md` 同步）

v1.52（泛型 `struct`/`enum` 具体实例与元组结构体可作 `Map`/`Set` 键：`#[derive(Eq, Hash)]` 支持带泛型参数的类型与元组结构体，自动并入 `T: Eq` / `T: Hash` 界限；trait 满足判定按具体实例键与泛型 impl 参数界限核对，`hash`/`eq` 单态化按实例生成；元组结构体支持位置构造 `Pair(a, b)` 与合法 C 字段名 `f0`/`f1` 映射，泛型枚举具名字段变体构造支持从期望类型/字段初值推断；Copy 声明校验允许泛型参数字段（具体实例按实参可复制性校验键资格）；新增/更新 `map_hash`、`derive` 回归测试与教程 8/12/21、`22.reference.md` 同步）

v1.51（新增 `pub use` 模块重导出：支持 `pub use path;` / `pub use path as Name;` 单项重导出函数/struct/enum/trait/常量/类型别名；目标必须 `pub`（否则 `LX0277`），同模块重名冲突报 `LX0231`，未解析或循环重导出报 `LX0272`；`as` 别名不泄漏原名，原定义路径仍可用且类型/符号身份一致，`pub use` 自身也在本模块绑定短名，modnames 按重导出表解析到规范键后改写；前端缓存识别并 bump MAGIC、`lx doc` 输出公开重导出条目；新增 `tests/core/pub_use*.lx`、`crates/lx/tests/pub_use.rs` 与前端缓存回归，教程 02、SPEC 与 `22.reference.md` 同步）+ 运行时 Windows 命令行参数 UTF-8 解码：`lx_args_capture` 在 Windows 用 `GetCommandLineW` + `CommandLineToArgvW` 取宽字符 argv，经 `WideCharToMultiByte(CP_UTF8, ...)` 转为 UTF-8 保存；POSIX 保持原 `argc/argv` 视图；Windows 链接补 `-lshell32`；新增 `args_cli.rs` 中文/空格/emoji 参数回归与 codegen 单测，教程 18.14 与系统接口分层 v2 同步）+ v1.49（新增 `core::net::SocketOptions`（`copy struct`，`new()` 默认 `reuse_addr=true`、`reuse_port=false`）与 `bind_with_options`：`TcpListener`/`AsyncTcpListener`/`UdpSocket`/`AsyncUdpSocket`/`TlsListener`/`AsyncTlsListener` 在 bind 前设置 `SO_REUSEADDR`/`SO_REUSEPORT`，绑定后不可修改；POSIX 缺 `SO_REUSEPORT` 或 Windows 上 `reuse_port=true` 返回 `reuse_port: 当前平台不支持`；旧 `bind` 行为不变；新增内建 `net_listen_options_fd`/`net_udp_bind_options_fd`/`net_async_udp_bind_options` 与双平台运行时/异步 UDP 状态机选项支持；新增集成测试 `crates/lx/tests/net_socket_options.rs`、TLS 用例，教程 17/19、设计稿与 22.reference 同步）+ v1.48（`core::time` 新增 `DateTime` 线性时间轴运算：`t.add(d)`/`t.sub(d)` 按 UTC 固定时长加减（纳秒进位/借位、跨 epoch 0 与负秒、支持 `Duration` 全范围且 `i64::MIN` 无乘法溢出），字段非法/超出 0000-9999 年域确定性 panic；`a.diff(b)` 返回有符号 `Duration` 差值，超出 Duration 范围 panic `DateTime::diff: 溢出`；不做日历月/本地时区/夏令时；新增 `time_core.lx` 与 `crates/lx/tests/time.rs` 边界/溢出用例，教程 18.13.1、时间设计稿与 22.reference 同步）+ v1.47（`RawBuf<T>::split_at_mut(mid)` 补齐：按给定中点拆成两段不重叠 `&mut [T]`，`mid` 为负或越界运行期 panic `rawbuf split_at_mut out of bounds`；两半引用绑定共同承载原 `RawBuf` 的借用区间，借用存续期间原缓冲禁止扩容/移动/读取（`LX0217`/`LX0216`），两半结束使用后按 NLL 恢复；新增 `tests/core/rawbuf.lx` 与 `crates/lx/tests/rawbuf.rs` 用例，教程 17.17、RawBuf 设计稿与 22.reference 同步）+ v1.46（泛型具名结构体模式：`match`/`let`/`if x is 模式` 支持对泛型结构体实例字段解构，按被匹配类型实参顺序替换泛型形参（含嵌套泛型字段，如 `Outer<i32>` 的 `inner: Boxed<T>` 得 `Boxed<i32>`），字段模式按替换后的类型做字面量/类型/借用检查；支持 `..`、嵌套模式与跨模块限定路径结构体解析；`let` 结构体/元组模式遇到 `&T`/`&mut T` 先解引用再读取字段，与 `match` 对齐；新增 `tests/core/generic_struct_pattern.lx` 与 `crates/lx/tests/generic_struct_pattern.rs`，教程 10 与 22.reference 同步）+ 补齐时间与数学延后标量方法：浮点新增 `tan`/`asin`/`acos`/`atan`/`atan2`/`log2`/`log10`/`is_finite`/`is_infinite`，整数新增 `trailing_zeros`/`rotate_left`/`rotate_right`；全部沿用内联 lowering，`f32` 走 `*f` 变体并复用 `-lm`，`is_finite`/`is_infinite` 走 `isfinite`/`isinf`，`trailing_zeros` 零输入返回位宽，`rotate_*` 旋转量按位宽掩码取模、有符号按补码位模式；同步教程 04、`tests/core/math_methods.lx` 与 22.reference 核对）+ 范围模式补全半开/开上界：新增整数与 `char` 的 `lo..hi`、`lo..`、`..hi`，与既有闭区间 `lo..=hi`/`..=hi` 共用边界校验、嵌套/`|`/守卫/`as` 与 codegen lowering；半开区间下界大于等于上界报错，开上界下界仍需在目标类型范围内，无符号负边界/后缀不匹配/越界/浮点边界诊断沿用；`Pat::Range` 增加可选上界与 `inclusive`，astcodec、`pat_text`、lower、modnames、codegen、liveness/覆盖路径同步；浮点范围继续暂不支持；教程 10.11/10.12 与 `crates/lx/tests/match_range.rs` 同步）+ v1.43（新增循环标签 `'outer:` / `break 'outer` / `continue 'outer`：`loop`/`while`/`for` 与作表达式的 `loop` 可写标签，`break`/`continue` 默认仍作用最内层，带标签解析到对应具名循环；`match` 臂内同样生效；未定义标签、同一嵌套循环链重复活跃标签报 `LX0240`；带值 `break 'label 值` 仅允许目标为 `loop` 表达式，结果类型可由嵌套循环内的带标签 `break` 推断；跨层跳转逐层执行中间块 `defer`、局部量 `drop`、GC 根/临时与 unwind 清理恰一次；字符字面量 `'x'` 与标签按是否紧跟闭引号消歧；新增 `tests/core/loop_labels.lx` 与 `crates/lx/tests/loop_labels.rs`，教程 7.5、SPEC §7.4/§17 与 22.reference 同步）+ v1.42（落地具体 `Box<T>` 字段访问与 `*b` 解引用：`*b` 支持 Copy 读与非 Copy 移出、`*b =` 赋值；`b.field` 自动解引用读/写与部分字段移动；`b.method()` 自动解引用（`&self`/`&mut self`/按值 `self`，按值消费从 Box 移出）；`&*b`/`&mut *b` 与 `&Box<T>`/`&mut Box<T>` 形参可用；递归类型 `Node { next: Box<Node>? }` 的 C 侧盒指针采用 `struct Tag *` 加前向声明，支持构造/按值/按引用遍历；部分移动与整体移出时 Box/内层析构跳过已移出值、用户 `drop` 恰一次；不可变 `b.field =` 报 `LX0204`，移动后复用报 `LX0201`；`Box<dyn Trait>` 仍只走 trait object 方法分派，普通解引用/字段访问报 `LX0228`；新增 `tests/core/box_owned.lx`、`crates/lx/tests/box_owned.rs`，教程 12/17、SPEC §4.1/§4.3 第 10 条/§5.2 与 22.reference 同步）

v1.41（标准库新增 `core::sync` 同步并发原语：`Mutex<T>`（`new/lock/try_lock/is_locked`）、`RwLock<T>`（`new/read/write/try_read/try_write`）、`Condvar`（`new/wait/wait_until/wait_until_timeout/notify_one/notify_all`）、`Once`、`OnceLock<T>`（`with_or_init` 互斥门保证严格单次初始化，init panic 回滚可重试、access panic 不回滚）、`AtomicBool`/`AtomicI8..I64`/`AtomicU8..U64` 与 `MemOrder`；锁方法返回编译器识别的「作用域 Guard」并在离开 let/match 绑定作用域或 panic/return 展开时自动解锁，`try_*` 经 `match Some(g)`/`or` 解包同样清理；Guard 不能复制/移动/存储/返回/跨线程或被闭包捕获，报 `E0510`，只读 Guard 修改按 `LX0204`；§6.24、教程 13.5.2/19.10 与 22.reference 同步）+ v1.40（`match` 新增整数/字符闭区间范围模式 `lo..=hi` 与 `..=hi`：仅支持整数和 `char`，边界为编译期字面量，支持负数、`|` 组合、守卫、嵌套模式；不绑定变量，需引用值时沿用 `as`；仅允许出现在 `match` 分支中，下界大于上界/越界/无符号负边界报错；半开区间、开上界与浮点范围暂不支持；§9、教程 10.11 与 22.reference 同步）+ v1.39（`#[derive(Hot)]` 补充 `char`（u64 码点、缺失默认 `'\0'`）与 `Vec<u8>` 原生字节编码（走 `TAG_BYTES`/`as_bytes`，不再逐元素编码为 `seq<u64>`）；`Decoder::as_bytes` 校验 `TAG_BYTES` 并对类型不符/截断 `raise HotError`；§6.23 与 22.reference 同步）+ v1.38（`lx::hot` 新增 `HotState` trait：`hot_to_snapshot(&self): Vec<u8>` / `hot_restore(&mut self, &[u8]): bool`，`#[derive(Hot)]` 同时生成该 trait 实现供 lxui 等框架运行时泛型调用；并修复依赖包内 `use lx::hot::…` 与 `lx::hot::Type::assoc()` 的语义/改名路径解析）+ v1.37（新增 `#[export(symbol = "...")]` 顶层函数 C 符号导出属性：为共享库热模块等场景生成精确 C ABI 包装，只允许非 extern、非泛型、无 `raise` 的顶层函数，签名限标量/`bool`/`char`/`Ptr<T>` 与指向它们的引用，`symbol` 须为合法 C 标识符且不得与 `lx_<函数名>` 生成符号同名（`LX0320`））+ v1.36（新增 `#[derive(Hot)]` 自动快照编解码：为非泛型具名 struct/enum 生成 `lx_hot_encode`/`lx_hot_decode`/`lx_hot_to_bytes`/`lx_hot_from_bytes`，覆盖标量、`Option`、`Vec`、`Set`、`Map`、`ResourceId`、嵌套具名类型与枚举（unit/tuple/struct 变体）；解码按字段名读取、未知字段跳过、新增字段补零值/空容器/`None`，字段类型变化与未知变体报 `HotError`；§6.23 同步；并沿 v1.35 的 `lx::hot` 模块）

v1.35（标准库新增 `lx::hot` 热重载快照编码模块：`core/hot.lx` 以 `lx::hot` 命名空间注入（不暴露 `core::hot`），保留名新增 `lx`；提供小端 TLV 编码 `Encoder` / 解码 `Decoder`、快照头 `encode_snapshot`/`decode_snapshot`、`HotError`、`ResourceId`/`ResourceRegistry` 与浮点位模式运行库 helper `lx_hot_f{32,64}_{bits,from_bits}`；兼容策略为按字段名读取、未知字段跳过、缺失字段由调用方补默认；§6.23 与 22.reference 同步）

v1.34（整数 `/` 与 `%` 运行期守卫补齐 SPEC §12 第 3 条「除零 panic」并扩展 `MIN / -1` 口径：全部整数宽度在 `gen_binary_apply` 内联语句表达式守卫——两侧先按源码顺序绑临时量各只求值一次，除数为零 panic `整数除法: 除数为零`，有符号 `MIN / -1` 与 `MIN % -1` panic `整数除法: 溢出`（走 `lx_panic_raise`、可 `catch`、未捕获退出码 101），不再裸落 C `/`/`%` 触发 SIGFPE/UB；浮点 `/` 与 `%` 不检查；教程 04 §4.6 同步）

v1.33（标准库时间扩展 P2：新增纯 lx 模块 `core/time.lx`（`core::time`，登记 `CORE_FILES` 与 `CORE_BASE`），提供 `#[derive(Eq)] pub copy struct DateTime`（含 `Display`）与 `Duration`（含 `from_*`/`as_*`/`add`/`sub`/`neg`/`abs`/`is_zero`/`is_negative`），以及 `utc_from_sec`/`utc_from_millis`/`now_utc`/`to_unix_sec`/`to_unix_millis`/`format_rfc3339`/`parse_rfc3339`/`is_valid_datetime` 8 个函数；时间域与 `utc_iso` 一致，RFC 3339 严格子集、解析失败 `raise str`（`rfc3339:` 前缀）、域越界与 `Duration` 溢出确定性 panic；教程 18.13.1 与 22.reference 同步）

v1.32（标准库数值扩展 P1：浮点新增 `round`/`trunc`/`is_nan`/`sin`/`cos`/`log`/`exp` 7 个方法；整数新增 `checked_add/sub/mul/div/rem/neg/shl/shr` 8 个 `checked_*`、`wrapping_add/sub/mul/neg/shl/shr` 6 个 `wrapping_*`、`div_ceil` 与 `count_ones`/`leading_zeros`（返回 `u32`）；`core/str.lx` 新增 `str` 方法 `to_i64_radix(radix: u32): i64?` 与 `to_u64_radix(radix: u32): u64?`；全部内建数值方法内联生成，不新增运行库 helper；SPEC §6.16/§6.17、教程 04/05 与 22.reference 同步）

v1.31（落地 Unix socket 异步 `SCM_RIGHTS`：`AsyncUnixStream`/`AsyncUnixDatagram` 新增 async `send_with_fd`/`recv_with_fd`（datagram 另加 `send_to_with_fd`/`recv_from_with_fd`），复用 fd waiter poller 以非阻塞 `sendmsg`/`recvmsg` 传递单个 fd 与 `SCM_RIGHTS` 控制消息，接收端得到新 `core::file::File`；取消只注销 waiter，未发起写系统调用前不消费数据/fd；异步状态/TLS 守卫返回 `AsyncUnixStream: 已关闭`/`AsyncUnixStream: TLS 流不支持 send_with_fd`/`AsyncUnixStream: TLS 流不支持 recv_with_fd`/`AsyncUnixDatagram: 已关闭`/`AsyncUnixDatagram: 未 connect`，Windows 返回 `UnixSocket: 当前平台不支持`；新增内建 `net_async_unix_send_with_fd`/`net_async_unix_recv_with_fd`/`net_async_unix_dgram_send_with_fd`/`net_async_unix_dgram_send_to_with_fd`/`net_async_unix_dgram_recv_with_fd` 与固定布局结果结构；修复异步凭据与 `SCM_RIGHTS` `poll` 中 cmsg 控制缓冲区作用域 UB；异步 `SCM_RIGHTS` 从剩余边界移除，仅剩 Windows AF_UNIX；新增 `examples/async/async_unix_scm_rights.lx` 与集成测试 `net_udp_unix.rs::unix_scm_rights_async_roundtrip_and_errors`，教程 17.16.14/19.9、设计稿阶段 9、系统接口分层 v2 §6.3 与 22.reference 同步）

v1.30（落地最小文件句柄 `core::file::File` 与 Unix socket 同步 `SCM_RIGHTS`：`File { open/create/read/write/close/is_closed/drop }` 无裸 fd 公开 API、`close` 幂等、关闭后读写返回 `File: 已关闭`；同步 `UnixStream`/`UnixDatagram` 新增 `send_with_fd`/`recv_with_fd`（datagram 另加 `send_to_with_fd`/`recv_from_with_fd`），POSIX `sendmsg`/`recvmsg` + `SCM_RIGHTS` 传递单个 fd，空数据/已关闭 fd/无 fd/截断/多 fd 返回固定错误并关闭多余 fd，TLS 流明确拒绝，Windows 返回 `UnixSocket: 当前平台不支持`；异步 `SCM_RIGHTS` 与 Windows AF_UNIX 为剩余边界；新增 `core/file.lx`、`tests/core/file_fd.lx`、`examples/std/unix_scm_rights.lx`、集成测试 `net_udp_unix.rs::unix_scm_rights_sync_roundtrip_and_errors`，教程 17.13.1/17.16.14、设计稿阶段 9、系统接口分层 v2 §6.3 与 22.reference 同步）

v1.29（落地异步 Unix socket 消息凭据：`AsyncUnixStream`/`AsyncUnixDatagram` 新增 `set_passcred(enabled)` 与 async `recv_with_credentials(max)`（datagram 另加 `recv_from_with_credentials(max)`）；Linux 在 fd waiter poller 下以非阻塞 `recvmsg(MSG_DONTWAIT)` 解析 `SCM_CREDENTIALS`，取消只注销 waiter、不消费数据、不关闭 fd，未 connect/关闭/max=0/截断/未收到凭据沿用同步错误文案，非 Linux POSIX 返回 `UnixSocket: 当前平台不支持 SCM_CREDENTIALS`，Windows 返回 `UnixSocket: 当前平台不支持`；TLS 流同步/异步调用 `recv_with_credentials` 明确拒绝（`UnixStream: TLS 流不支持 recv_with_credentials` / `AsyncUnixStream: TLS 流不支持 recv_with_credentials`）；新增内建 `net_async_unix_recv_cred`/`net_async_unix_dgram_recv_cred` 与固定布局结果结构；异步 `SCM_CREDENTIALS` 从剩余边界移除，仅剩 `SCM_RIGHTS`（需公开 `OwnedFd`）与 Windows AF_UNIX；新增示例 `examples/async/async_unix_credentials.lx`、扩展离线回归与 Linux/非 Linux 集成测试，教程 17.16.13/19.9、设计稿阶段 8、系统接口分层 v2 §6.3 与 22.reference 同步）

v1.28（落地 Unix socket 凭据：新增 `core::net::PeerCredentials { pid, uid, gid }` 与 `peer_credentials()`；Linux `SO_PEERCRED` 返回真实 pid/uid/gid，macOS 等 BSD `getpeereid` 返回 uid/gid 且 pid=0，未连接/关闭/Windows 分别返回系统错误或平台不支持；同步 `UnixStream`/`UnixDatagram` 新增 `set_passcred(enabled)` 与 `recv_with_credentials(max)`（datagram 另加 `recv_from_with_credentials(max)`），Linux 通过 `SO_PASSCRED` + `recvmsg` 解析 `SCM_CREDENTIALS`，未启用/无凭据返回 `UnixSocket: 未收到凭据`，非 Linux POSIX 返回 `UnixSocket: 当前平台不支持 SCM_CREDENTIALS`，Windows 返回 `UnixSocket: 当前平台不支持`；`max` 校验先于平台检查，datagram 超过 max/未 connect/控制消息截断沿用明确错误；异步消息凭据与 `SCM_RIGHTS` 留后续；新增离线回归 `tests/core/net_unix_credentials.lx`、Linux/非 Linux 集成测试、示例 `examples/std/unix_credentials.lx`，教程 17.16.13、设计稿阶段 8、系统接口分层 v2 §6.3 与 22.reference 同步）

v1.27（落地 Unix socket 抽象命名空间：Linux 路径以 `@name` 开头（或首字节 `\0`）映射为 `sockaddr_un` 抽象地址，无文件系统项；`@` 空名返回 `UnixSocket: 抽象名称不能为空`，名称长度上限 `sizeof(sun_path)-1` 超限返回 `UnixSocket: 路径过长`；非 Linux POSIX 有效抽象路径返回 `UnixSocket: 当前平台不支持抽象命名空间`，Windows 保持 `UnixSocket: 当前平台不支持`；`lx_net_unix_path` 统一产出精确 `addrlen`，同步/异步 UnixStream/UnixListener/UnixDatagram 与 TLS/HTTP/HTTP2 over Unix 共用；`recv_from`/`AsyncUnixDatagram::recv_from` 抽象 peer 统一返回 `@name`；新增离线回归 `tests/core/net_unix_abstract.lx`、Linux 回环与非 Linux 不支持集成测试、示例 `examples/std/unix_abstract.lx`，教程 17.16.12、设计稿阶段 7、系统接口分层 v2 §6.3 与 22.reference 同步）

v1.26（落地 HTTP/2 over Unix socket：`core::http2` 新增 `request_unix`/`get_unix`/`post_bytes_unix`/`post_unix`，复用现有 HTTP/2 多路复用与连接池，支持 `http://`（h2c prior knowledge）与 `https://`（TLS ALPN h2）over Unix socket；内建 `net_async_h2_request_unix` 与 C 运行时 `lx_h2_conn` 连接池按 Unix socket 路径 + host + port + tls 隔离，空路径返回 `HTTP/2: Unix socket 路径不能为空`，重定向沿用同一 socket；示例 `examples/async/async_http2_unix.lx`、离线回归 `tests/core/http2_unix.lx`、集成测试 `crates/lx/tests/http2.rs`、教程 17.16.11/19.9 与 22.reference 同步）

v1.25（落地 HTTP over Unix socket：`core::http::HttpRequest` 新增 `set_unix_socket`/`clear_unix_socket` 与 `get_unix`/`post_unix`/`post_bytes_unix`，`core::http_async` 新增 `request_unix`/`get_unix`/`post_unix`/`post_bytes_unix`；支持 `http://` 与 `https://` over Unix socket（host 用于 Host 头与 TLS SNI/校验），连接池按 socket 路径与 host 隔离，重定向沿用同一 socket；本阶段覆盖 HTTP/1.1 同步/异步客户端，HTTP/2 over Unix 留后续）。

v1.24（落地 TLS over Unix socket：`UnixStream`/`AsyncUnixStream` 新增 `connect_tls`/`connect_tls_with`/`start_tls`/`start_tls_with`/`tls_peer_subject`/`tls_alpn_selected`，新增 `UnixTlsListener`/`AsyncUnixTlsListener`（`bind(config, path)`/`accept`/同步 `set_timeout`/`close`/`is_closed`/`drop`，复用现有 TLS 内建与系统 OpenSSL）；mTLS/ALPN 复用 `TlsServerConfig`，错误前缀 `UnixStream:`/`AsyncUnixStream:`/`UnixTlsListener:`/`AsyncUnixTlsListener:`；示例 `examples/std/unix_tls.lx`/`examples/async/async_unix_tls.lx`、离线回归 `tests/core/tls_unix.lx`、集成测试 `crates/lx/tests/tls_server.rs`、教程 17.16.9/19.9 与 22.reference 同步；剩余边界：HTTP over Unix socket、Windows AF_UNIX）

v1.23（落地 Unix domain datagram：`core::net::UnixDatagram` / `AsyncUnixDatagram`，支持 `bind`/`connect`/`unbound`/`send`/`send_to`/`recv`/`recv_from`、同步 `set_timeout`、幂等 `close`/`drop`/`is_closed`；`recv_from` 返回 `(Vec<u8>, str)`，未命名为空串；`bind` 不自动 unlink、close/drop 不删文件；未 connect/已关闭/截断/`max==0`/路径校验错误文案固定；异步取消只注销 waiter 不关闭 fd 不消费数据报；Windows 返回 `UnixSocket: 当前平台不支持`；新增内建 `net_unix_dgram_*` 与 `net_async_unix_dgram_*`；示例 `examples/std/net_unix_dgram.lx`/`examples/async/async_unix_dgram.lx`、离线回归 `tests/core/net_unix_dgram.lx`、集成测试 `crates/lx/tests/net_udp_unix.rs`、教程 17.16.8/19.9 与 22.reference 同步；剩余边界：抽象命名空间、SCM_RIGHTS/SCM_CREDENTIALS、Windows AF_UNIX、TLS/HTTP over Unix socket）

v1.22（落地 UDP 广播与组播选项：`UdpSocket`/`AsyncUdpSocket` 新增 `set_broadcast`、`join_multicast_v4`/`leave_multicast_v4`、`join_multicast_v6`/`leave_multicast_v6`、`set_multicast_loop_v4`/`set_multicast_ttl_v4`、`set_multicast_loop_v6`/`set_multicast_ttl_v6`；新增内建 `net_udp_option_fd` 与双平台运行时 `lx_net_udp_option`；TTL 0..255 校验、组播/接口地址必须为 IPv4/IPv6 字面量、IPv6 接口索引非负；示例 `examples/std/net_udp_options.lx`/`examples/async/async_udp_options.lx`、离线回归 `tests/core/net_udp_options.lx`、集成测试 `crates/lx/tests/net_udp_unix.rs`、教程 17.16.4/19.9 与 22.reference 同步；边界：不含 SO_REUSEADDR/SO_REUSEPORT、发送出口接口与组播源过滤）

v1.21（落地 HTTPS 服务端设计 v1 的 `core::http_server`：`HttpListener`/`HttpsListener`/`HttpServerConn`/`HttpServerRequest`/`HttpServerResponse`，拉取式异步 HTTP/1.1 明文与 HTTPS 服务端，支持 keep-alive、Content-Length/chunked 请求体、ALPN 仅 `http/1.1`、mTLS 对端证书查询；`HttpsListener::bind` 配置期拒绝非 `http/1.1` ALPN；连接收尾因 LX0215 采用 `quiesce().await` + 同步 `close()` 两段式；同步示例 `examples/async/http_server.lx`/`https_server.lx`、离线回归 `tests/core/http_server.lx`、集成测试 `crates/lx/tests/http_server.rs`、教程 17.16.7/19.9 与 22.reference；边界：仅拉取式异步 API、仅 HTTP/1.1、不支持流水线）

v1.20（v1.20 落地 TLS 服务端阶段 2a：`TlsServerConfig::set_alpn(protocols: Vec<str>)` 按配置顺序经 `SSL_CTX_set_alpn_select_cb` 选择 ALPN，空列表/空协议/超 255 字节返回固定 `Err`；`TcpStream`/`AsyncTcpStream` 新增 `tls_peer_subject() -> Result<str, str>` 与 `tls_alpn_selected() -> str`；新增内建 `net_tls_ctx_add_alpn`/`net_tls_peer_subject`/`net_tls_alpn_selected` 并动态解析 `SSL_get1_peer_certificate`（回退 `SSL_get_peer_certificate`）、`X509_get_subject_name`/`X509_NAME_oneline`/`X509_free`/`CRYPTO_free`；示例/离线回归/集成测试、教程 17.16.6/19.9、设计 v2 §6.3、TLS 设计 v1 与 22.reference 同步；阶段 2b HTTPS 服务端另立设计稿）+ v1.19（v1.19 落地 TLS 服务端与 mTLS 阶段 1：`core::net` 新增 `TlsClientAuth`、`TlsServerConfig`、`TlsClientConfig`、`TlsListener` 与 `AsyncTlsListener`，`TcpStream`/`AsyncTcpStream` 新增 `connect_tls_with`/`start_tls_with`；`TlsListener::bind(&config, host, port)` 加载服务端证书/私钥并按 `TlsClientAuth`（None/Optional/Required）配置客户端证书校验，`accept` 内完成握手且 `set_timeout` 同时约束 accept 等待与握手超时，异步 `accept` 在同一 future 内完成 TCP accept 与非阻塞握手、取消/超时只清理本次连接不关闭监听器；错误文案覆盖空路径、证书/私钥/CA 加载失败、私钥与证书不匹配、`TLS 客户端未提供证书`、`TLS 客户端证书校验失败: ...` 与 `TLS 握手失败: ...`；新增内建 `net_tls_ctx_new`/`net_tls_ctx_close`/`net_tls_accept_fd`/`net_tls_start_fd_with` 与异步 `net_async_tls_connect_with`/`net_async_tls_accept_fd`，并修复 `TcpStream::connect_tls`/`connect_tls_with` 构造流时旧局部变量析构关闭同一 tls/fd 的 use-after-free；新增 `examples/std/tls_server.lx`、`examples/async/async_tls_server.lx`、`tests/core/net_tls_server.lx`、`crates/lx/tests/tls_server.rs`，教程 17.16.6/19.9、设计 v2 §6.3、设计《流星语言 TLS 服务端与 mTLS 设计 v1》与 22.reference 同步；阶段 2 剩余服务端 ALPN、对端证书/ALPN 查询、HTTPS 服务端）+ v1.18（v1.18 落地同步/异步 Unix domain socket：`core::net::UnixStream`/`UnixListener`/`AsyncUnixStream`/`AsyncUnixListener`；同步方法集 `connect`/`send`/`recv`/`shutdown`/`set_timeout`/`close`/`is_closed`/`drop` 与 `bind`/`accept`/`set_timeout`/`close`/`is_closed`/`drop`，异步 `connect`/`send`/`recv`/`quiesce`/`close`（未 quiesce 时 `close` 返回 `Err("AsyncUnixStream: 未完成 quiesce")`）与 `bind`/`accept`/`close`；路径校验空路径 `Err("UnixSocket: 路径不能为空")`、超 `sun_path` 上限 `Err("UnixSocket: 路径过长")`，`bind` 不自动 unlink、路径已存在返回 `Err`，`close`/`drop` 不删除 socket 文件；POSIX 用 `AF_UNIX`/`SOCK_STREAM`、`accept` 复用 `poll` 预等待超时语义，异步 `connect` 处理 `EINPROGRESS` 等写事件并读 `SO_ERROR`，`accept` 取消只摘 waiter；Windows 全部方法返回 `Err("UnixSocket: 当前平台不支持")`。新增内建 `net_unix_connect_fd`/`net_unix_listen_fd`/`net_unix_accept_fd` 与 `net_async_unix_connect`/`net_async_unix_accept`；新增 `examples/std/unix_socket.lx`、`examples/async/async_unix_socket.lx`、`tests/core/net_udp_unix.lx`（Unix 离线参数校验）与 `crates/lx/tests/net_udp_unix.rs` 同步/异步 Unix 用例（Windows 平台分支断言），教程 17.16.5/19.9、设计 v2 §6.3 与 `22.reference.md` 同步）。v1.17（v1.17 落地同步/异步 UDP：`core::net::UdpSocket` 与 `AsyncUdpSocket`，方法集 `bind`/`connect`/`local_port`/`send`/`send_to`/`recv`/`recv_from`/`close`/`is_closed`/`drop`（同步另有 `set_timeout`，异步挂起操作均为 async 且不提供 `quiesce`）；`bind` 支持 `port=0` 临时端口与空 host 通配 `0.0.0.0`，`connect` 设默认对端，未 connect 调 `send`/`recv` 返回 `Err("UdpSocket: 未 connect")`，`recv_from` 返回 `(Vec<u8>, str, i32)`，超过 `max` 统一返回 `Err("UdpSocket: 数据报超过 max 字节")` 并丢弃，`max==0` 返回 `Err("UdpSocket: max 必须大于 0")`，发送数据报上限 65507 字节，超时 `Err("timeout")` 后 socket 可继续使用；异步域名解析复用 resolver 线程池、收发复用 fd waiter poller，取消返回 `Err("cancelled")` 且不关闭 socket、不消费数据报。新增内建 `net_udp_bind_fd`/`net_udp_connect_fd`/`net_udp_send_fd`/`net_udp_send_to_fd`/`net_udp_recv_fd`/`net_udp_recv_from_fd` 与 `net_async_udp_bind`/`net_async_udp_connect`/`net_async_udp_send`/`net_async_udp_send_to`/`net_async_udp_recv`/`net_async_udp_recv_from`；新增 `examples/std/net_udp.lx`、`examples/async/async_udp.lx`、`tests/core/net_udp_unix.lx`、`crates/lx/tests/net_udp_unix.rs`，教程 17.16.4/19.9、设计 v2 §6.3 与 `22.reference.md` 同步）。v1.16（v1.16 落地 socket 选项：`TcpStream::set_nodelay`/`set_keepalive`/`peer_port`（`TCP_NODELAY`/`SO_KEEPALIVE`/`getpeername`），`TcpListener::set_timeout`（`accept` 超时返回 `Err("timeout")` 且可继续 `accept`，POSIX 用 `poll` 预等待、Windows 用 `select`），`AsyncTcpStream::set_nodelay`/`peer_port`，内建 `net_set_nodelay_fd`/`net_set_keepalive_fd`/`net_peer_port_fd`；v1.15 落地 HTTP/1.1 keep-alive 与运行时连接池：同步 `core::http` 与异步 `core::http_async` 默认发送 `Connection: keep-alive`，运行时新增内嵌连接池 `net_http_pool_*`（键 `(kind, tls, host, port)`，同步/异步按 kind 分开，空闲 60s 回收、`LX_HTTP_IDLE_MS` 覆盖、0 = 不复用，单键 4 条 / 全池 32 条），可复用条件（定界明确、无多余字节、`response_keeps_alive`）、明文 `MSG_PEEK` 活性探测、复用连接读到响应头前失败且幂等时换新连接重放一次，`core::http::close_all()` / `core::http_async::close_all()` 关闭空闲连接并返回条数；异步读取 poll 新增 chunked 定界 mode 4（`lx_anet_chunked_end`，`net_async_recv_body` 的 `content_length == -2` 哨兵）与 `AsyncTcpStream::recv_chunked`，`core::net` 新增 `TcpStream`/`AsyncTcpStream` 的 `none`/`from_pooled`/`into_pooled`（模块内），`core::http` 新增 `pub` `chunked_end`/`is_idempotent_method`/`response_keeps_alive`/`close_all`；新增 `tests/core/http.lx` 离线断言、`crates/lx/tests/http_keepalive.rs`，教程 17.16/19.9、设计 v2 §6.3 与 `22.reference.md` 同步）。v1.14（v1.14 落地稳定帧零分配观测：`LX_ALLOC_STATS=1` 开启运行期分配计数，内建 `alloc_count(): i64` 读取累计分配次数（未开启返回 `-1`）；覆盖 `lx_gc_alloc`/`lx_rawbuf_alloc`/运行库 `malloc/calloc/realloc` 旁路且 `lx_gc_alloc`/`lx_rawbuf_alloc` 底层取内存不重复计数；默认关闭仅惰性开关判断、不做原子累加；计数为原子量可跨线程观察；新增 `examples/memory/alloc_stats.lx`、`tests/core/alloc_stats.lx`、`crates/lx/tests/zero_alloc.rs`，教程 §18.7.2 与 `22.reference.md` 同步）。v1.13（v1.13 落地 `RawBuf<T>` 阶段 C FFI 互通与线程口径：`#[ffi(borrow)]` 的 `RawBuf<T>` 形参展开为 C `(T *data, int64_t len)`（与 `Vec<T>` borrow 同形、不移动、不调 `lx_gc_keep`，因 malloc 堆地址稳定且非 GC 对象）；`&[T]`/`&mut [T]` 切片借用对 `RawBuf` 切片同样可用；`LX0393` 覆盖缺 `borrow`/`owned`/返回 `RawBuf<T>`/含 `RawBuf` 的 struct、回调、C 返回函数指针与变参实参等所有越界用法；`borrow` 实参在代码生成 move 分析中按只读处理（不漏释放）；`LX_RAW_STATS` 计数线程安全（`pthread_once` + `__atomic_*`）；`RawBuf` 不进 `spawn`/`spawn_thread`/`unsafe share`（`LX0391` + `E0502`/`E0503`）；新增 `examples/ffi/ffi_rawbuf_borrow.lx`、`crates/lx/tests/rawbuf_ffi.rs`，教程 23.2 与附录 `LX0393` 同步）。v1.12（落地 `&dyn A + B` 多 trait object：语法 `&dyn A + B` / `&mut dyn A + B` / 拥有式 `dyn A + B` / `Box<dyn A + B>`，详见版本表）。v1.11（v1.11 落地 `RawBuf<T>` 无托管数据块核心（设计稿阶段 B）：内建泛型、64 字节对齐 malloc/free 无 GC 布局、构造/方法/索引/切片、唯一所有权与确定性析构、`LX0390`–`LX0392`）。v1.10（v1.10 落地 `f32` 真单精度类型：4 字节 C `float` 独立算术/比较/方法/常量折叠/显示/类型名，`f32` 与 `f64` 混合运算/比较/赋值/传参/返回报 `LX0211` 要求显式 `as`，整数与单一浮点混合抬到该浮点，字面量后缀 `2.5f32`/`1f32`/`1e3f32` 生效且期望 `f32` 处无后缀字面量取 `f32`（期望类型不贯穿二元表达式），`f32` 方法 `abs/min/max/clamp/sqrt/floor/ceil/pow/powf` 同型进出（`sqrtf/floorf/ceilf/powf`），`f32` 与 FFI 全链路放开（extern 形参/返回、回调/`fn mut`/函数指针、纯标量 struct、`[f32; N]`、`Vec<f32>`、`&[f32]`/`&mut [f32]`、C 返回 `Vec<f32>`、变参 `f32` 提升为 double、`sizeof(float)==4`；`Ptr<f32>` 仍不透明）。详见《流星语言 f32 与无托管数据块设计 v1》阶段 A）。v1.09（v1.09 落地内建 `IntoIterator` trait object：`IntoIterator` 补齐内建协议 `type Item; fn into_iter(&self): Iter<Self::Item>`，impl 走通用完整性/签名校验（`LX0253`/`LX0256`/`LX0257`）；`&dyn IntoIterator<Item = T>` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>` 支持用户类型与内建容器（`Vec`/数组/切片/`Iter`）vtable shim，`for x in dyn` 与 `it.into_iter()` 经 vtable 取 `Iter<T>` 句柄；`IntoIterator::Item` 对内建容器解析为元素类型，支持子 trait 继承、泛型 impl、用户类型 `for x in f`/`for x in &f` 经 `into_iter()` 迭代；迭代器句柄 `lx_iter_T` typedef 前移到 dyn vtable typedef 之前；新增 `tests/core/intoiterator_dyn.lx`、`crates/lx/tests/intoiterator_dyn.rs`（6 例）、`examples/types/intoiterator_dyn.lx`，设计稿《流星语言 IntoIterator trait object 设计 v1》、教程 12.4/12.5、`22.reference.md` 同步）。v1.08（v1.08 落地 HTTP/2 重定向跟随：`core::http2::request` 新增 `max_redirects`（0..10，0 不跟随），303 与 301/302 的非 GET/HEAD 改 GET 并清 body、307/308 保留方法与 body，`Location` 由 `core::http::resolve_location` 解析；`get`/`post`/`post_bytes` 保持不跟随）。v1.07（v1.07 落地 HTTP/2 多路复用客户端 `core::http2`：TLS ALPN h2 与 h2c prior knowledge、连接池复用、并发 stream 多路复用、HPACK/Huffman、流控与 RST_STREAM 取消；边界：仅客户端、不自动重定向、TLS 服务端/mTLS 不支持）。v1.06（v1.06 落地 trait 异步方法支持 trait object：带 `async fn` 的 trait 可作为 `&dyn` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>` 调用异步方法并 `.await`，不再因 async 方法报对象安全 `LX0264`；dyn vtable 异步槽返回擦除后的 `lx_future *`，为具体实现生成构造 Future 的 shim；dyn 调用返回 `Future<T>`，`.await` 沿用既有状态机边界（`yield_now()` 真挂起、嵌套 `E0408`、非 async `E0404`）；支持多实现类型、同步/异步/blocking 混用、默认 async 方法、trait 泛型参数、关联类型绑定、父 trait 向上强转；泛型方法对象安全 `LX0264`、泛型 async 方法/泛型 impl 目标 `LX0301` 边界保持；新增 `tests/core/trait_async_dyn.lx`、`crates/lx/tests/trait_async_dyn.rs`、`examples/types/trait_async_dyn.lx`，设计稿《流星语言 trait 异步对象设计 v1》、教程 12.4/12.5 同步）。v1.05（v1.05 落地 TLS 客户端（系统 OpenSSL 动态加载）：`core::http` 与 `core::http_async` 支持 `https://`（TLS 1.2/1.3、SNI、证书链与主机名/IP 校验），`TcpStream`/`AsyncTcpStream` 新增 `connect_tls`/`start_tls`；运行时经 `dlopen`/`LoadLibrary` 动态加载 `libssl`/`libcrypto`（兼容 OpenSSL 1.1/3.x、支持 `LX_TLS_LIB_PATH` 与 `LX_TLS_CA_FILE`），缺失依赖时 panic 并提示各平台安装方式；新错误文案“HTTP: 仅支持 http:// 或 https:// URL”；`core::http::parse_url_tls` 公开；新增 `tests/core/http_tls.lx`、`crates/lx/tests/tls.rs`、`examples/std/http_tls.lx`，教程 17.16.3/19.9、设计 v2 §6.3 同步）。v1.04（v1.04 落地 trait 方法 `async` / `blocking` 支持：trait 声明/impl/默认体支持 `async fn` 与 `blocking fn`，impl 修饰必须匹配（`LX0257`），`async blocking` 互斥（`LX0302`）；async trait 默认体支持 trait 泛型参数与 `Self::Out` 替换、泛型约束分派；带 async 方法的 trait 不满足对象安全（`LX0264`），泛型 async trait 方法/泛型 impl 目标 async 沿用 `LX0301`；blocking trait 方法在 async 上下文调用报 `E0520`，支持默认体/泛型约束/trait object；新增 `tests/core/trait_async_methods.lx`、`tests/core/trait_blocking_methods.lx`、`crates/lx/tests/trait_async_methods.rs`（6 例）、`examples/types/trait_async_methods.lx`、`examples/types/trait_blocking_methods.lx`，教程 12.4/12.5、设计稿《流星语言 trait 异步方法设计 v1》同步）。v1.03（v1.03 落地 trait 方法自身泛型参数：`fn m<U: Bound>(&self, x: U): U` 声明/impl/默认体回落，方法泛型与 trait 泛型组合（`fn pair<U>(&self, x: U): Pair<T, U>`），泛型约束分派调用泛型方法，impl 按位置映射方法类型参数并校验个数/约束（`LX0257`），方法泛型 bounds 未知 trait/约束不满足（`LX0249`），类型参数重名（`LX0231`）；带泛型方法的 trait 不满足对象安全（`LX0264`）；新增 `tests/core/trait_method_generics.lx`、`crates/lx/tests/trait_method_generics.rs`（6 例）、`examples/types/trait_method_generics.lx`，教程 12.4/12.5、设计稿《流星语言 trait 方法泛型参数设计 v1》同步）。v1.02（v1.02 落地 trait 泛型参数：`trait Trait<T>` 声明、`impl Trait<i64> for X` 与 `impl<U> Trait<U> for W<U>`、泛型约束 `T: Trait<i64>`、父 trait 与关联类型按实参替换、`&dyn Trait<i64>` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn Trait<i64>>` / `Vec<dyn Trait<i64>>`、`&dyn Show<T>` 形参从具体 impl 或已有 dyn 值反推 `T`；sema 实例键 `Trait<Args>`，codegen 合法标识符 `Trait__mangle`，默认方法与泛型 impl 回落贯通；新增 `tests/core/trait_generics.lx`、`crates/lx/tests/trait_generics.rs`、`examples/types/trait_generics.lx`，教程 12.4/12.5、设计稿《流星语言 trait 泛型参数设计 v1》同步）。v1.01（v1.01 落地运行时 IO 多路复用收口：全局 fd waiter poller 改为事件驱动——POSIX 唤醒 pipe、Windows 回环 UDP socket 对作为唤醒通道，单线程阻塞 `poll`/`WSAPoll(-1)` 等待全部异步 fd，注册/取消/消费时唤醒重建等待集，去掉 10ms 轮询延迟与空转；唤醒初始化失败时回退 10ms 超时；无语言 API 变化；net 集成用例外加，教程 19.9、设计 v2 §6.3 同步）。v1.00（v1.00 落地 L2 异步 HTTP 客户端 `core::http_async`：共享 `core/http.lx` 解析/构造辅助并提升为 `pub`，基于 `AsyncTcpStream` 提供 `get`/`post`/`post_bytes`/`request` 返回 `core::http::HttpResponse`，仅 `http://`、`https://` 报 TLS 未支持、`Connection: close`、支持重定向 0..10；`AsyncTcpStream` 新增 `recv_until`/`recv_body`，运行时新增 `net_async_recv_until`/`exact`/`all`/`body` 内建 future；示例 `examples/async/async_http.lx`、回归 `tests/core/async_http.lx`、net 集成用例、教程 19.9、设计 v2 §6.3 同步）。v0.99（v0.99 落地 L2 `core::net::AsyncTcpListener`：`bind`/`accept` async 方法 + 同步 `local_port`/`close`/`is_closed`/`drop`，无 quiesce；新增内建 future `net_async_accept` 与运行时非阻塞 accept（接受连接设非阻塞），accept 取消/超时只摘 fd waiter 不关监听 fd 可继续 accept；新增示例 `examples/async/async_tcp_listener.lx`、回归 `tests/core/async_tcp_listener.lx` 与 net 集成用例，教程 19.9、设计 v2 §6.3 同步）。v0.98（v0.98 落地拥有式 trait object 与 `Box<T>`：裸 `dyn Trait` 与 `Box<dyn Trait>` 等价为拥有式 trait object，`Box::new(x)` 构造 `Box<T>`，支持 `T`/`Box<T>` → `dyn Trait` 装箱与 `dyn Child` → `dyn Parent` 向上强转、`&owning_dyn`/`&mut owning_dyn` 借出、`&Box<T>`/`&mut Box<T>` 借出为 `&dyn`，方法调用与内建 trait object（Display/Eq/Ord/Hash）沿用胖指针分派；vtable 新增 `drop` 槽，离开作用域按 vtable 析构堆上具体值（`Box<T>` 析构 `T`），GC 根扫描覆盖拥有式胖指针与盒指针；`Box::new` 拒绝 `dyn`/嵌套 `Box`/引用/切片/数组（LX0211），参数个数 LX0210，拥有式 trait object 仍禁止作全局（LX0372）；`println`/比较运算按值读不移动实参；教程 12.5、SPEC §4.3 第 10 条、`tests/core/dyn_owned.lx`、`examples/types/dyn_owned.lx` 同步）；v0.97（v0.97 落地跨模块同名 trait 消歧：trait 按声明模块全路径键登记（根级 trait 与内建 trait 保持裸名），`impl`、泛型约束、父 trait、`dyn Trait` 与关联类型投影统一按路径/`use` 绑定解析，不同模块可同名并存；同模块重复声明 trait 报 LX0231，跨模块访问私有 trait 报 LX0277；`use` 绑定在签名阶段即可解析；modnames 将 trait 声明、`impl` trait 路径、父 trait、泛型约束、`dyn` trait 路径与关联类型绑定改写为模块唯一名，vtable/shim 符号按唯一名分家）；v0.96（v0.96 落地 L2 异步 DNS：`AsyncTcpStream::connect` 主机名解析改走运行时固定 resolver 线程池（默认 4 线程，`LX_DNS_THREADS` 调 1..32），IP 字面量 `AI_NUMERICHOST` 快路径；候选地址逐个非阻塞 connect 并自动回退，取消丢弃进行中解析结果不强杀 `getaddrinfo`，无 waker/池不可用回退同步解析；新增 net 集成用例与设计 v2 §6.3、教程 19.9 同步）。v0.95（v0.95 修 `async fn main` 入口驱动：不再以 `_w=NULL` 空转 poll 状态机，改为为 main 构造轻量 `lx_task_handle` 主 waker（`main_waker=1`，不提交 worker，入口线程在 condvar 等 `wake_pending`，等待期间登记安全阻塞），状态机 poll 传入真实 waker；`sleep`/`with_timeout`/`race`/句柄 await 在 async main 中经计时器/子任务/句柄唤醒正常真挂起，不再退化为无 waker 同步阻塞（旧行为导致 with_timeout 把内层 sleep 阻塞等完误判 Ok、race 先阻塞等慢分支）；主 waker 复用 `timer_refs`/`released` 释放协议，退出恢复 `lx_task_cur`/`lx_task_group_cur`；新增 `tests/core/async_main_timeout.lx` 与 `async_methods` 集成用例，教程 19.5.4/19.7.2 与设计 v2 同步）。v0.94（v0.94 收口 L2 async socket 两项缺口：状态机 future（async fn/方法）新增 `lx_{key}_cancel` 取消钩子，`with_timeout`/`race` 取消时递归向下取消当前 `_pK` 槽里的内层 future（sleep 计时器 / net fd waiter / 嵌套状态机），`TaskHandle` 槽只摘当前任务 waiter 登记、不取消子任务；`AsyncTcpStream::quiesce` 显式状态短路——已 closed 返回 Err 不改状态、已 quiesced 返回 Ok 不再 syscall、shutdown 失败不置位；示例 `examples/async/future_cancel.lx` 与 `examples/async/async_tcp_stream.lx`、`tests/core/async_tcp_stream.lx` 与 net 集成测试同步）。v0.93（v0.93 落地 L2 async socket：`core::net::AsyncTcpStream`（`connect`/`send`/`recv`/`quiesce` async + 同步幂等 `close`、`local_port`/`is_closed`/`drop`）；运行时新增 fd waiter poller 与 `net_async_connect`/`net_async_send_all`/`net_async_recv` 三个内建 future（POSIX/Windows 双实现，取消钩子注销等待项）；`quiesce` 未完成时 `close` 返回 `Err`，`drop` 兜底释放 fd；DNS 解析仍同步，不支持多路复用/TLS）。v0.92（v0.92 补异步方法与任务句柄类型标注：非泛型用户类型固有 `impl` 内 `async fn` 开放（`&self`/`&mut self`/`self`/静态关联方法，状态机捕获接收者；trait impl、泛型 impl/泛型 async fn、内建类型上的 async 方法仍报 `LX0301`）；`TaskHandle<T>`/`JoinHandle<T>` 可作类型标注（含容器元素类型，类型实参个数非 1 报 `LX0238`）；`AsyncTcpStream` 的前置编译器能力）。v0.91（v0.91 补 `core::http::HttpRequest` 请求定制：自定义方法/请求头（校验 token 与 CR/LF，拒绝托管头 Host/Connection/Content-Length/Transfer-Encoding）/请求体/超时（`set_timeout_ms`）/重定向（`set_follow_redirects(0..10)`，支持绝对、协议相对、根绝对、查询与相对当前目录 Location；303 与 301/302 非 GET/HEAD 改写为 GET 并丢弃体，307/308 保留方法与体；超限或缺 Location 返回 Err）；`get`/`post`/`post_bytes` 默认行为不变；v0.90 补 §6.19：`core::net::TcpListener` 同步 TCP 服务端（`bind`/`accept`/`local_port`/`close`/`is_closed`/`drop`，端口允许 `0` 由系统分配临时端口），`TcpStream` 新增 `local_port()`；v0.89 补 §6.8 第 9 条 / §14：`?` 的成功值类型不再要求与外层 `Ok` 类型一致（仅错误类型须兼容）；`main(): Result<(), str>` 返回 `Err` 时向 stderr 打印 `error: <msg>` 并以退出码 1 结束（普通与 `async fn main` 一致）；新增 `core::net::TcpStream` 同步 TCP 客户端与 `core::http` 同步 HTTP/1.1 客户端（GET/POST，仅 `http://`）；v0.88 补 §4.3 第 10 条 `dyn Trait` 第三批：`&dyn Eq` 支持 `==`/`!=`（跨具体类型 `false`），`&dyn Ord` 新增 `cmp(other: &dyn Ord): Ordering` 与 `<`/`<=`/`>`/`>=`（同一具体类型比较，跨具体类型运行时 panic；`Ord` 不蕴含 `Eq`，`==`/`!=` 仍须走 `&dyn Eq`）；用户 trait 继承 `Eq`/`Ord` 时操作符与方法先向上强转到对应内建 vtable；v0.87 补 §4.3 第 10 条：`dyn Trait` 第二批——支持内建 trait object `&dyn Display`/`&dyn Eq`/`&dyn Hash`/`&dyn Ord`（`Display` 的 `to_string`、`Hash` 的 `hash`、`Eq` 的 `eq(&dyn Eq)` 分派与跨具体类型返回 false；`Ord` 空 vtable；`IntoIterator` 仍报 LX0263）；支持关联类型绑定语法 `&dyn Trait<Assoc = Ty, ...>` / `&mut dyn Trait<...>`（缺必需绑定 LX0253、未知/内建绑定 LX0254、重复绑定 LX0264、不满足关联界限 LX0255；允许方法签名出现已知 `Self::Assoc`；强转校验具体 impl 绑定一致，祖先向上强转投影绑定；codegen 以 `trait__Assoc_Type` key 参数化胖指针/vtable/shim/upcast/helper）；v0.86 补 §4.3 第 10 条：`dyn Trait` 借用胖指针第一批——只支持 `&dyn Trait` / `&mut dyn Trait`（裸 `dyn Trait` 报 LX0225），第一批仅用户自定义 trait（未知/内建报 LX0263）；对象安全校验（接收者 `&self`/`&mut self`、签名不含 `Self`、无关联类型、父 trait 也对象安全，不满足报 LX0264）；`&T`/`&mut T` 可强转 `&dyn`/`&mut dyn`（共享胖指针不能转可变胖指针），`&dyn Child` 可向上强转 `&dyn Parent`；codegen 生成 `lx_vtable_<Trait>` / `lx_dyn_<Trait>`、薄 shim 与静态 vtable 实例，支持继承、默认方法与泛型 impl 单态化；v0.85 补 §4.3 第 7 条：关联类型界限全量强制——`type Item: Copy/Display/Eq/Ord/Hash/IntoIterator/用户 trait` 在 impl 绑定时全部按具体类型校验，显式绑定与回落默认绑定都检查，不满足报 `LX0255`；泛型 impl 绑到类型参数按该参数的约束判定；未知界限名报 `LX0249`；校验在签名登记完成后统一进行，impl 顺序无关；v0.84 补 §4.3 第 9 条：泛型约束上的方法解析与关联类型投影——`fn f<T: A>(x: &T)` 体内可写 `x.m()`，方法从 `T` 的约束（含父 trait 继承）查找，默认方法可用，无约束/约束无该方法报 `LX0246`，多约束同名方法报 `LX0262`；`T::Item` 关联类型投影与 `Self::Item` 在约束上下文等价，未知关联类型报 `LX0254`，多约束同名关联类型报 `LX0262`；投影在调用点按具体类型的 impl 绑定解析，支持泛型 impl 与嵌套投影（`type Out = T::Item`），泛型体内 `T::Item` 只与同一投影兼容；代码生成单态化按 `(类型参数, 关联类型)` 落 C 类型；v0.83 补 §4.3 第 8 条：trait 继承——`trait B: A` / `trait D: A + B + C` 多继承，父 trait 必须已声明（否则 `LX0249`）、继承关系成环报 `LX0259`；`impl B for T` 必须同时实现全部父 trait（缺失报 `LX0261`），父 trait 的实现可写在子 trait 之后；子 trait 继承父 trait 的关联类型绑定与约束（`T: B` 同时满足 `A`），父 trait 默认方法/关联类型在子 trait 默认方法中可解析；`dyn Trait` 仍不支持；v0.82 补 §4.3 第 5 条：用户声明 trait 的 impl 完整性与签名校验——缺必需方法报 LX0256、接收者/参数个数/参数类型/命名标记/返回类型/额外自身泛型或 async/blocking 不一致报 LX0257、impl 多出 trait 未声明方法报 LX0258，`Self::Item` 按本 impl 绑定回落比较，带默认体方法可省略；内建 trait 沿用专门检查；v0.81 补 §10 第 6 条 / §3.1：顶层 `let` / `let mut` 作为可寻址全局变量落地——真实静态存储、运行期初始化（任意初值表达式、前向引用按依赖拓扑排序、循环依赖报 LX0373）、`&G` / `&mut G` 稳定地址、非 Copy 全局值不能按值移出（报 LX0374）、不可变全局写入/可变借用报 LX0204、初始化前访问运行时 panic、可变全局线程归属检查、GC 全局根槽扫描、`--split` 下定义只落 `*entry` 单元；借用/切片/Future/空类型作全局类型仍报 LX0372；v0.80 补 §4.1：定长数组长度 `[T; N]` 与重复次数 `[x; n]` 统一按编译期整数求值——字面量、顶层 `const`、二元算术/位运算、一元 `-`、整数 `as`；求不出常量在语义阶段报 `LX0239` / `LX0229`，零长度/零重复同码拒绝，不再拖到 C 编译器；v0.79 补 §6.7 第 10 条：函数值支持结构体字段 / 容器下标 / 调用结果等间接位置调用（先求值到临时 `lx_closure` 再按签名调用，被调用表达式只求值一次），泛型函数作值支持按上下文 `fn(...)` 类型实例化并从 `let f = ident` 的后续调用实参反推类型实参（推断不出报 `LX0252`）；v0.78 补 §4.3：泛型 / 带类型实参 impl 目标上，trait 未提供的默认体同样回落注册、走单态化发射，修复调用点 `LX0250`；v0.77 补 §4.3 第 7 条：关联类型默认绑定回落与 `: Copy` 界限——impl 省略带默认的关联类型回落默认类型；`: Copy` 界限在 impl 绑定时校验具体类型满足 Copy，不满足报 `LX0255`；其余界限暂只记录不强制；v0.76 全链路统一 Unicode 字符串口径（新增 §6.22，另见《流星语言 Unicode 字符串设计 v1》）：`char` 从 8 位字节扩到 32 位码点（C 侧 `uint32_t`），`char as u32` 即码点、`u8 as char` 无损升、`char as u8` 报 `LX0235`；新增 `b'x'` 字节字面量（`u8`）；`s[i]` 改返回 `u8`；`chars()` 改返回 `Vec<char>`；`to_bytes()` 改返回 `Vec<u8>`；新增 `str::from_chars`；`trim` 系列与 `split_whitespace` 的空白集从 4 个 ASCII 字节扩到 Unicode `White_Space` 25 个码点（core 与 codegen 同一份判定）；`to_upper`/`to_lower` 改走压缩区间表做 Unicode 简单大小写映射；`char` 新增 `to_uppercase`/`to_lowercase`/`is_uppercase`/`is_lowercase`/`is_whitespace`；`trim_matches` 族谓词回到 `fn(char): bool` 并按码点跳；`split("")`/`splitn(n, "")` 改按码点边界切、首尾各补空段（对齐 Rust）；v0.75 关联类型收尾：默认方法体内部 `Self::Item`（含 `Vec<Self::Item>` 局部标注）按本 impl 绑定回落，泛型 impl 绑 `Item = T` 单态化；v0.74 补 §4.3 第 7 条：trait 关联类型 `type Item;` / impl `type Item = T;`，方法签名与体内标注的 `Self::Item` 按本 impl 绑定回落；漏绑报 `LX0253`、未知关联类型报 `LX0254`；v1 不支持关联类型界限、默认绑定回落、trait 继承、`dyn Trait`；v0.73 补 §4.3：trait 方法可带默认体，`impl` 缺省该方法时回落到默认体、主动覆盖同名方法则用实现体；默认体内部 `self.other()` 沿回落链解析；v0.72 新增 §12 第 10 条：统一数值提升——二元运算两侧按一张表取共同类型（同型不动 / 浮点参与取 `f64` / 同符号整型取宽的，同宽时 `isize`·`usize` 优先），符号混合仍报 `LX0211` 要求显式 `as`；无后缀整数字面量跟随对面类型落地（`u8 + 1` 的 `1` 是 `u8`，`1 + 2.5` 的 `1` 是 `f64`）；`§4.4` 的「无任何隐式数值转换」同步改写）；v0.71（v0.71 补 §4.1：`usize` 落成真正的 `uint64_t`（此前与 `i64` 共用 `int64_t` 只能按有符号解释）——打印 `%llu`、字面量 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、同型算术按 2^64 回绕、mangle 独立（`lx_vec_usize`，避免 `typedef uint64_t i64` 重定义冲突）；`isize` 仍落 `int64_t`；v0.70 收口 §8.4 键资格与契约口径：泛型 `struct`/`enum` 键 v1 不支持（`LX0313`），元组结构体手写 `impl Eq`+`impl Hash` 可作键、`#[derive]` 报 `LX0311`；「相等 ⟹ 哈希相同」是契约、编译器不验证、v1 不做运行期一致性检测；v0.66 补 §4.1：`()` 的使用边界——源码写的 `()`（空元组）与推断出的 `Ty::Unit` 视为同一类型（修掉「期望 ()，实际 ()」的自相矛盾诊断）；unit 值**能绑不能传**：可作 `let` 绑定 / 返回值 / 类型标注，不能作函数实参或结构体字段（C 表达不了 void 参数/字段，报 `LX0211`）；v0.68 补 §4.1/§6.18：`isize`/`usize` 在 `CTy` 里加独立逻辑变体（C 侧仍落 `int64_t`，与 `i64` 同型；mangle/格式化/混算/coerce 全部跟 `i64` 同族），`impl isize`/`impl usize` 放开，impl 表键各归各的、同名方法互不串台；v0.67 新增 §6.14 第 6 条：`Map<K, V>` 可以直接作 `for` 的迭代对象——元素类型是 `pairs()` 的 `(K, V)`，`for k, v in m` 的第一个模式绑**键**、第二个绑值（与 `for i, v in xs` 的「索引 + 元素」同一形状，Map 的索引概念就是键），`for (k, v) in m` 与 `for pair in m` 按 `(K, V)` 元组走；三种形状都落到 `m.pairs()` 这条既有路径，遍历顺序与显式 `pairs()` 逐字节一致，遍历期间按贯穿循环体的共享借用处理（体内 `insert`/`remove`/`clear` 报 `LX0217`），遍历结束后表照常可用；`Set<T>` 仍用 `s.iter()`；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地））；v0.66 补 §3.1：`#[derive(...)]` 新增 `Hash`——声明期展开成 `fn hash(&self, seed: u64): u64`，字段按声明顺序链式混合（枚举额外把变体序号混进 seed），字段类型要有 Hash 能力否则报 `LX0315`；§8.4 补一句「`#[derive(Hash)]` 可代替手写 `impl Hash`」；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地）；v0.69（v0.66 补 §4.1：`()` 的使用边界——源码写的 `()`（空元组）与推断出的 `Ty::Unit` 视为同一类型（修掉「期望 ()，实际 ()」的自相矛盾诊断）；unit 值**能绑不能传**：可作 `let` 绑定 / 返回值 / 类型标注，不能作函数实参或结构体字段（C 表达不了 void 参数/字段，报 `LX0211`）；v0.68 补 §4.1/§6.18：`isize`/`usize` 在 `CTy` 里加独立逻辑变体（C 侧仍落 `int64_t`，与 `i64` 同型；mangle/格式化/混算/coerce 全部跟 `i64` 同族），`impl isize`/`impl usize` 放开，impl 表键各归各的、同名方法互不串台；v0.67 新增 §6.14 第 6 条：`Map<K, V>` 可以直接作 `for` 的迭代对象——元素类型是 `pairs()` 的 `(K, V)`，`for k, v in m` 的第一个模式绑**键**、第二个绑值（与 `for i, v in xs` 的「索引 + 元素」同一形状，Map 的索引概念就是键），`for (k, v) in m` 与 `for pair in m` 按 `(K, V)` 元组走；三种形状都落到 `m.pairs()` 这条既有路径，遍历顺序与显式 `pairs()` 逐字节一致，遍历期间按贯穿循环体的共享借用处理（体内 `insert`/`remove`/`clear` 报 `LX0217`），遍历结束后表照常可用；`Set<T>` 仍用 `s.iter()`；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地））；v0.66 补 §3.1：`#[derive(...)]` 新增 `Hash`——声明期展开成 `fn hash(&self, seed: u64): u64`，字段按声明顺序链式混合（枚举额外把变体序号混进 seed），字段类型要有 Hash 能力否则报 `LX0315`；§8.4 补一句「`#[derive(Hash)]` 可代替手写 `impl Hash`」；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地）；v0.70（v0.70 收口 §8.4 键资格与契约口径：泛型 `struct`/`enum` 键 v1 不支持（`LX0313`），元组结构体手写 `impl Eq`+`impl Hash` 可作键、`#[derive]` 报 `LX0311`；「相等 ⟹ 哈希相同」是契约、编译器不验证、v1 不做运行期一致性检测；v0.66 补 §4.1：`()` 的使用边界——源码写的 `()`（空元组）与推断出的 `Ty::Unit` 视为同一类型（修掉「期望 ()，实际 ()」的自相矛盾诊断）；unit 值**能绑不能传**：可作 `let` 绑定 / 返回值 / 类型标注，不能作函数实参或结构体字段（C 表达不了 void 参数/字段，报 `LX0211`）；v0.68 补 §4.1/§6.18：`isize`/`usize` 在 `CTy` 里加独立逻辑变体（C 侧仍落 `int64_t`，与 `i64` 同型；mangle/格式化/混算/coerce 全部跟 `i64` 同族），`impl isize`/`impl usize` 放开，impl 表键各归各的、同名方法互不串台；v0.67 新增 §6.14 第 6 条：`Map<K, V>` 可以直接作 `for` 的迭代对象——元素类型是 `pairs()` 的 `(K, V)`，`for k, v in m` 的第一个模式绑**键**、第二个绑值（与 `for i, v in xs` 的「索引 + 元素」同一形状，Map 的索引概念就是键），`for (k, v) in m` 与 `for pair in m` 按 `(K, V)` 元组走；三种形状都落到 `m.pairs()` 这条既有路径，遍历顺序与显式 `pairs()` 逐字节一致，遍历期间按贯穿循环体的共享借用处理（体内 `insert`/`remove`/`clear` 报 `LX0217`），遍历结束后表照常可用；`Set<T>` 仍用 `s.iter()`；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地））；v0.66 补 §3.1：`#[derive(...)]` 新增 `Hash`——声明期展开成 `fn hash(&self, seed: u64): u64`，字段按声明顺序链式混合（枚举额外把变体序号混进 seed），字段类型要有 Hash 能力否则报 `LX0315`；§8.4 补一句「`#[derive(Hash)]` 可代替手写 `impl Hash`」；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地）v0.95 修 `async fn main` 入口驱动：不再以 `_w=NULL` 空转 poll 状态机，改为为 main 构造轻量 `lx_task_handle` 主 waker（`main_waker=1`，不提交 worker，入口线程在 condvar 等 `wake_pending`，等待期间登记安全阻塞），状态机 poll 传入真实 waker；`sleep`/`with_timeout`/`race`/句柄 await 在 async main 中经计时器/子任务/句柄唤醒正常真挂起，不再退化为无 waker 同步阻塞（旧行为导致 with_timeout 把内层 sleep 阻塞等完误判 Ok、race 先阻塞等慢分支）；主 waker 复用 `timer_refs`/`released` 释放协议，退出恢复 `lx_task_cur`/`lx_task_group_cur`；新增 `tests/core/async_main_timeout.lx` 与 `async_methods` 集成用例，教程 19.5.4/19.7.2 与设计 v2 同步）。v0.94（v0.94 收口 L2 async socket 两项缺口：状态机 future（async fn/方法）新增 `lx_{key}_cancel` 取消钩子，`with_timeout`/`race` 取消时递归向下取消当前 `_pK` 槽里的内层 future（sleep 计时器 / net fd waiter / 嵌套状态机），`TaskHandle` 槽只摘当前任务 waiter 登记、不取消子任务；`AsyncTcpStream::quiesce` 显式状态短路——已 closed 返回 Err 不改状态、已 quiesced 返回 Ok 不再 syscall、shutdown 失败不置位；示例 `examples/async/future_cancel.lx` 与 `examples/async/async_tcp_stream.lx`、`tests/core/async_tcp_stream.lx` 与 net 集成测试同步）。v0.93（v0.93 落地 L2 async socket：`core::net::AsyncTcpStream`（`connect`/`send`/`recv`/`quiesce` async + 同步幂等 `close`、`local_port`/`is_closed`/`drop`）；运行时新增 fd waiter poller 与 `net_async_connect`/`net_async_send_all`/`net_async_recv` 三个内建 future（POSIX/Windows 双实现，取消钩子注销等待项）；`quiesce` 未完成时 `close` 返回 `Err`，`drop` 兜底释放 fd；DNS 解析仍同步，不支持多路复用/TLS）。v0.92（v0.92 补异步方法与任务句柄类型标注：非泛型用户类型固有 `impl` 内 `async fn` 开放（`&self`/`&mut self`/`self`/静态关联方法，状态机捕获接收者；trait impl、泛型 impl/泛型 async fn、内建类型上的 async 方法仍报 `LX0301`）；`TaskHandle<T>`/`JoinHandle<T>` 可作类型标注（含容器元素类型，类型实参个数非 1 报 `LX0238`）；`AsyncTcpStream` 的前置编译器能力）。v0.91（v0.91 补 `core::http::HttpRequest` 请求定制：自定义方法/请求头（校验 token 与 CR/LF，拒绝托管头 Host/Connection/Content-Length/Transfer-Encoding）/请求体/超时（`set_timeout_ms`）/重定向（`set_follow_redirects(0..10)`，支持绝对、协议相对、根绝对、查询与相对当前目录 Location；303 与 301/302 非 GET/HEAD 改写为 GET 并丢弃体，307/308 保留方法与体；超限或缺 Location 返回 Err）；`get`/`post`/`post_bytes` 默认行为不变；v0.90 补 §6.19：`core::net::TcpListener` 同步 TCP 服务端（`bind`/`accept`/`local_port`/`close`/`is_closed`/`drop`，端口允许 `0` 由系统分配临时端口），`TcpStream` 新增 `local_port()`；v0.89 补 §6.8 第 9 条 / §14：`?` 的成功值类型不再要求与外层 `Ok` 类型一致（仅错误类型须兼容）；`main(): Result<(), str>` 返回 `Err` 时向 stderr 打印 `error: <msg>` 并以退出码 1 结束（普通与 `async fn main` 一致）；新增 `core::net::TcpStream` 同步 TCP 客户端与 `core::http` 同步 HTTP/1.1 客户端（GET/POST，仅 `http://`）；v0.88 补 §4.3 第 10 条 `dyn Trait` 第三批：`&dyn Eq` 支持 `==`/`!=`（跨具体类型 `false`），`&dyn Ord` 新增 `cmp(other: &dyn Ord): Ordering` 与 `<`/`<=`/`>`/`>=`（同一具体类型比较，跨具体类型运行时 panic；`Ord` 不蕴含 `Eq`，`==`/`!=` 仍须走 `&dyn Eq`）；用户 trait 继承 `Eq`/`Ord` 时操作符与方法先向上强转到对应内建 vtable；v0.87 补 §4.3 第 10 条：`dyn Trait` 第二批——支持内建 trait object `&dyn Display`/`&dyn Eq`/`&dyn Hash`/`&dyn Ord`（`Display` 的 `to_string`、`Hash` 的 `hash`、`Eq` 的 `eq(&dyn Eq)` 分派与跨具体类型返回 false；`Ord` 空 vtable；`IntoIterator` 仍报 LX0263）；支持关联类型绑定语法 `&dyn Trait<Assoc = Ty, ...>` / `&mut dyn Trait<...>`（缺必需绑定 LX0253、未知/内建绑定 LX0254、重复绑定 LX0264、不满足关联界限 LX0255；允许方法签名出现已知 `Self::Assoc`；强转校验具体 impl 绑定一致，祖先向上强转投影绑定；codegen 以 `trait__Assoc_Type` key 参数化胖指针/vtable/shim/upcast/helper）；v0.86 补 §4.3 第 10 条：`dyn Trait` 借用胖指针第一批——只支持 `&dyn Trait` / `&mut dyn Trait`（裸 `dyn Trait` 报 LX0225），第一批仅用户自定义 trait（未知/内建报 LX0263）；对象安全校验（接收者 `&self`/`&mut self`、签名不含 `Self`、无关联类型、父 trait 也对象安全，不满足报 LX0264）；`&T`/`&mut T` 可强转 `&dyn`/`&mut dyn`（共享胖指针不能转可变胖指针），`&dyn Child` 可向上强转 `&dyn Parent`；codegen 生成 `lx_vtable_<Trait>` / `lx_dyn_<Trait>`、薄 shim 与静态 vtable 实例，支持继承、默认方法与泛型 impl 单态化；v0.85 补 §4.3 第 7 条：关联类型界限全量强制——`type Item: Copy/Display/Eq/Ord/Hash/IntoIterator/用户 trait` 在 impl 绑定时全部按具体类型校验，显式绑定与回落默认绑定都检查，不满足报 `LX0255`；泛型 impl 绑到类型参数按该参数的约束判定；未知界限名报 `LX0249`；校验在签名登记完成后统一进行，impl 顺序无关；v0.84 补 §4.3 第 9 条：泛型约束上的方法解析与关联类型投影——`fn f<T: A>(x: &T)` 体内可写 `x.m()`，方法从 `T` 的约束（含父 trait 继承）查找，默认方法可用，无约束/约束无该方法报 `LX0246`，多约束同名方法报 `LX0262`；`T::Item` 关联类型投影与 `Self::Item` 在约束上下文等价，未知关联类型报 `LX0254`，多约束同名关联类型报 `LX0262`；投影在调用点按具体类型的 impl 绑定解析，支持泛型 impl 与嵌套投影（`type Out = T::Item`），泛型体内 `T::Item` 只与同一投影兼容；代码生成单态化按 `(类型参数, 关联类型)` 落 C 类型；v0.83 补 §4.3 第 8 条：trait 继承——`trait B: A` / `trait D: A + B + C` 多继承，父 trait 必须已声明（否则 `LX0249`）、继承关系成环报 `LX0259`；`impl B for T` 必须同时实现全部父 trait（缺失报 `LX0261`），父 trait 的实现可写在子 trait 之后；子 trait 继承父 trait 的关联类型绑定与约束（`T: B` 同时满足 `A`），父 trait 默认方法/关联类型在子 trait 默认方法中可解析；`dyn Trait` 仍不支持；v0.82 补 §4.3 第 5 条：用户声明 trait 的 impl 完整性与签名校验——缺必需方法报 LX0256、接收者/参数个数/参数类型/命名标记/返回类型/额外自身泛型或 async/blocking 不一致报 LX0257、impl 多出 trait 未声明方法报 LX0258，`Self::Item` 按本 impl 绑定回落比较，带默认体方法可省略；内建 trait 沿用专门检查；v0.81 补 §10 第 6 条 / §3.1：顶层 `let` / `let mut` 作为可寻址全局变量落地——真实静态存储、运行期初始化（任意初值表达式、前向引用按依赖拓扑排序、循环依赖报 LX0373）、`&G` / `&mut G` 稳定地址、非 Copy 全局值不能按值移出（报 LX0374）、不可变全局写入/可变借用报 LX0204、初始化前访问运行时 panic、可变全局线程归属检查、GC 全局根槽扫描、`--split` 下定义只落 `*entry` 单元；借用/切片/Future/空类型作全局类型仍报 LX0372；v0.80 补 §4.1：定长数组长度 `[T; N]` 与重复次数 `[x; n]` 统一按编译期整数求值——字面量、顶层 `const`、二元算术/位运算、一元 `-`、整数 `as`；求不出常量在语义阶段报 `LX0239` / `LX0229`，零长度/零重复同码拒绝，不再拖到 C 编译器；v0.79 补 §6.7 第 10 条：函数值支持结构体字段 / 容器下标 / 调用结果等间接位置调用（先求值到临时 `lx_closure` 再按签名调用，被调用表达式只求值一次），泛型函数作值支持按上下文 `fn(...)` 类型实例化并从 `let f = ident` 的后续调用实参反推类型实参（推断不出报 `LX0252`）；v0.78 补 §4.3：泛型 / 带类型实参 impl 目标上，trait 未提供的默认体同样回落注册、走单态化发射，修复调用点 `LX0250`；v0.77 补 §4.3 第 7 条：关联类型默认绑定回落与 `: Copy` 界限——impl 省略带默认的关联类型回落默认类型；`: Copy` 界限在 impl 绑定时校验具体类型满足 Copy，不满足报 `LX0255`；其余界限暂只记录不强制；v0.76 全链路统一 Unicode 字符串口径（新增 §6.22，另见《流星语言 Unicode 字符串设计 v1》）：`char` 从 8 位字节扩到 32 位码点（C 侧 `uint32_t`），`char as u32` 即码点、`u8 as char` 无损升、`char as u8` 报 `LX0235`；新增 `b'x'` 字节字面量（`u8`）；`s[i]` 改返回 `u8`；`chars()` 改返回 `Vec<char>`；`to_bytes()` 改返回 `Vec<u8>`；新增 `str::from_chars`；`trim` 系列与 `split_whitespace` 的空白集从 4 个 ASCII 字节扩到 Unicode `White_Space` 25 个码点（core 与 codegen 同一份判定）；`to_upper`/`to_lower` 改走压缩区间表做 Unicode 简单大小写映射；`char` 新增 `to_uppercase`/`to_lowercase`/`is_uppercase`/`is_lowercase`/`is_whitespace`；`trim_matches` 族谓词回到 `fn(char): bool` 并按码点跳；`split("")`/`splitn(n, "")` 改按码点边界切、首尾各补空段（对齐 Rust）；v0.75 关联类型收尾：默认方法体内部 `Self::Item`（含 `Vec<Self::Item>` 局部标注）按本 impl 绑定回落，泛型 impl 绑 `Item = T` 单态化；v0.74 补 §4.3 第 7 条：trait 关联类型 `type Item;` / impl `type Item = T;`，方法签名与体内标注的 `Self::Item` 按本 impl 绑定回落；漏绑报 `LX0253`、未知关联类型报 `LX0254`；v1 不支持关联类型界限、默认绑定回落、trait 继承、`dyn Trait`；v0.73 补 §4.3：trait 方法可带默认体，`impl` 缺省该方法时回落到默认体、主动覆盖同名方法则用实现体；默认体内部 `self.other()` 沿回落链解析；v0.72 新增 §12 第 10 条：统一数值提升——二元运算两侧按一张表取共同类型（同型不动 / 浮点参与取 `f64` / 同符号整型取宽的，同宽时 `isize`·`usize` 优先），符号混合仍报 `LX0211` 要求显式 `as`；无后缀整数字面量跟随对面类型落地（`u8 + 1` 的 `1` 是 `u8`，`1 + 2.5` 的 `1` 是 `f64`）；`§4.4` 的「无任何隐式数值转换」同步改写）；v0.71（v0.71 补 §4.1：`usize` 落成真正的 `uint64_t`（此前与 `i64` 共用 `int64_t` 只能按有符号解释）——打印 `%llu`、字面量 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、同型算术按 2^64 回绕、mangle 独立（`lx_vec_usize`，避免 `typedef uint64_t i64` 重定义冲突）；`isize` 仍落 `int64_t`；v0.70 收口 §8.4 键资格与契约口径：泛型 `struct`/`enum` 键 v1 不支持（`LX0313`），元组结构体手写 `impl Eq`+`impl Hash` 可作键、`#[derive]` 报 `LX0311`；「相等 ⟹ 哈希相同」是契约、编译器不验证、v1 不做运行期一致性检测；v0.66 补 §4.1：`()` 的使用边界——源码写的 `()`（空元组）与推断出的 `Ty::Unit` 视为同一类型（修掉「期望 ()，实际 ()」的自相矛盾诊断）；unit 值**能绑不能传**：可作 `let` 绑定 / 返回值 / 类型标注，不能作函数实参或结构体字段（C 表达不了 void 参数/字段，报 `LX0211`）；v0.68 补 §4.1/§6.18：`isize`/`usize` 在 `CTy` 里加独立逻辑变体（C 侧仍落 `int64_t`，与 `i64` 同型；mangle/格式化/混算/coerce 全部跟 `i64` 同族），`impl isize`/`impl usize` 放开，impl 表键各归各的、同名方法互不串台；v0.67 新增 §6.14 第 6 条：`Map<K, V>` 可以直接作 `for` 的迭代对象——元素类型是 `pairs()` 的 `(K, V)`，`for k, v in m` 的第一个模式绑**键**、第二个绑值（与 `for i, v in xs` 的「索引 + 元素」同一形状，Map 的索引概念就是键），`for (k, v) in m` 与 `for pair in m` 按 `(K, V)` 元组走；三种形状都落到 `m.pairs()` 这条既有路径，遍历顺序与显式 `pairs()` 逐字节一致，遍历期间按贯穿循环体的共享借用处理（体内 `insert`/`remove`/`clear` 报 `LX0217`），遍历结束后表照常可用；`Set<T>` 仍用 `s.iter()`；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地））；v0.66 补 §3.1：`#[derive(...)]` 新增 `Hash`——声明期展开成 `fn hash(&self, seed: u64): u64`，字段按声明顺序链式混合（枚举额外把变体序号混进 seed），字段类型要有 Hash 能力否则报 `LX0315`；§8.4 补一句「`#[derive(Hash)]` 可代替手写 `impl Hash`」；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地）；v0.69（v0.66 补 §4.1：`()` 的使用边界——源码写的 `()`（空元组）与推断出的 `Ty::Unit` 视为同一类型（修掉「期望 ()，实际 ()」的自相矛盾诊断）；unit 值**能绑不能传**：可作 `let` 绑定 / 返回值 / 类型标注，不能作函数实参或结构体字段（C 表达不了 void 参数/字段，报 `LX0211`）；v0.68 补 §4.1/§6.18：`isize`/`usize` 在 `CTy` 里加独立逻辑变体（C 侧仍落 `int64_t`，与 `i64` 同型；mangle/格式化/混算/coerce 全部跟 `i64` 同族），`impl isize`/`impl usize` 放开，impl 表键各归各的、同名方法互不串台；v0.67 新增 §6.14 第 6 条：`Map<K, V>` 可以直接作 `for` 的迭代对象——元素类型是 `pairs()` 的 `(K, V)`，`for k, v in m` 的第一个模式绑**键**、第二个绑值（与 `for i, v in xs` 的「索引 + 元素」同一形状，Map 的索引概念就是键），`for (k, v) in m` 与 `for pair in m` 按 `(K, V)` 元组走；三种形状都落到 `m.pairs()` 这条既有路径，遍历顺序与显式 `pairs()` 逐字节一致，遍历期间按贯穿循环体的共享借用处理（体内 `insert`/`remove`/`clear` 报 `LX0217`），遍历结束后表照常可用；`Set<T>` 仍用 `s.iter()`；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地））；v0.66 补 §3.1：`#[derive(...)]` 新增 `Hash`——声明期展开成 `fn hash(&self, seed: u64): u64`，字段按声明顺序链式混合（枚举额外把变体序号混进 seed），字段类型要有 Hash 能力否则报 `LX0315`；§8.4 补一句「`#[derive(Hash)]` 可代替手写 `impl Hash`」；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地）；v0.70（v0.70 收口 §8.4 键资格与契约口径：泛型 `struct`/`enum` 键 v1 不支持（`LX0313`），元组结构体手写 `impl Eq`+`impl Hash` 可作键、`#[derive]` 报 `LX0311`；「相等 ⟹ 哈希相同」是契约、编译器不验证、v1 不做运行期一致性检测；v0.66 补 §4.1：`()` 的使用边界——源码写的 `()`（空元组）与推断出的 `Ty::Unit` 视为同一类型（修掉「期望 ()，实际 ()」的自相矛盾诊断）；unit 值**能绑不能传**：可作 `let` 绑定 / 返回值 / 类型标注，不能作函数实参或结构体字段（C 表达不了 void 参数/字段，报 `LX0211`）；v0.68 补 §4.1/§6.18：`isize`/`usize` 在 `CTy` 里加独立逻辑变体（C 侧仍落 `int64_t`，与 `i64` 同型；mangle/格式化/混算/coerce 全部跟 `i64` 同族），`impl isize`/`impl usize` 放开，impl 表键各归各的、同名方法互不串台；v0.67 新增 §6.14 第 6 条：`Map<K, V>` 可以直接作 `for` 的迭代对象——元素类型是 `pairs()` 的 `(K, V)`，`for k, v in m` 的第一个模式绑**键**、第二个绑值（与 `for i, v in xs` 的「索引 + 元素」同一形状，Map 的索引概念就是键），`for (k, v) in m` 与 `for pair in m` 按 `(K, V)` 元组走；三种形状都落到 `m.pairs()` 这条既有路径，遍历顺序与显式 `pairs()` 逐字节一致，遍历期间按贯穿循环体的共享借用处理（体内 `insert`/`remove`/`clear` 报 `LX0217`），遍历结束后表照常可用；`Set<T>` 仍用 `s.iter()`；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地））；v0.66 补 §3.1：`#[derive(...)]` 新增 `Hash`——声明期展开成 `fn hash(&self, seed: u64): u64`，字段按声明顺序链式混合（枚举额外把变体序号混进 seed），字段类型要有 Hash 能力否则报 `LX0315`；§8.4 补一句「`#[derive(Hash)]` 可代替手写 `impl Hash`」；v0.65 新增 §3.3 结构体函数式更新 `T { f: v, ..base }`：`..base` 写在字段列表末尾，把基值里没被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（基值是 Move 类型则整体被部分移动、之后不能再用；Copy/Share 类型等价于复制），基值类型必须是目标结构体（`LX0222`），枚举变体不支持（`LX0226`），有 `..` 时不再要求写全字段；v0.64 补 §12 第 3 条：浮点 `%` 走 libm `fmod`，不再把 C 不接受的 `double % double` 搬进生成代码；v0.64 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64) -> u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键，键的哈希转调 `T_hash`、相等转调 `T_eq`；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64) -> u64`），浮点键改按位混合（不再截断成整数部分）；`hash` 方法签名不对报 `LX0314`；v0.63 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》；v0.62 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`，不再与 `errdefer` 用在块外共用 `LX0307`；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表；v0.61 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（打印按无符号、字面量按 `UINT64_C`、`to_string` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕），`impl u64` 放开（`isize`/`usize` 仍拦 `LX0251`）；`char` 与 `u8` 可 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变）；v0.60 新增 §6.21 `expr catch (e) { … }`：panic 边界，后缀关键字绑住前置整个表达式、绑住块可省；左侧正常产出取它的值，左侧 panic 则由帧链降落垫接住、`lx_panicking` 复位后求值 catch 块，块值成为整体值；左侧跨 `.await` 报 LX0305；v0.59 补 §9 变体短写：`match` 臂里省略枚举名直接写变体名（`Row` / `Text(s)` / `Rect { w, h }`），枚举由被匹配值类型给出——纯类型驱动、不做全局名字猜测；首字母大写才按变体解析，小写仍是绑定；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置（`let k = Row`）仍要求全名；v0.58 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型；泛型参数须显式声明，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（要求 `T: Copy`）与 `Vec::from_fn(n, f)`（`fn mut(usize): T`，元素不必 Copy），不做新语法；v0.57 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），原因非法报 `W0123`，`no-channel` 缺同文件上报调用报 `W0126`，单文件豁免超过 3 处报 `W0125`；v0.56 补 §6.10/§7.2 `errdefer`：错误退出专用清理——`?` 早退与 `panic` 展开执行，正常块尾 / `return` / `break` / `continue` 不执行；同层先 normal 再 error、各段逆序；`?` 早退先构造错误值并挂 GC 根再清理；顶层报 `LX0307`，无错误退出路径告警 `W0122`；`errdefer` 成为关键字；v0.55 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是**键**（类型 K），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径），键不存在时 panic（走 panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`；v0.54 补 §7.1 `let _ = expr` 显式丢弃与 `W0121` 裸丢弃告警：`_` 只求值不绑定、不进借用表，语句位置裸丢弃 `Result`/`Option` 只告警不阻断；v0.53 新增 §6.20 `expr or { … }`：值通道就地兜底，是 `match` 的糖——`Result<T,E>` 取 `Ok`、`Err` 进兜底块并隐式绑定 `e: E`，`T?` 取 `Some`、`None` 进兜底块（不绑 `e`），兜底块类型必须等于成功载荷；`or` 升为关键字；v0.52 补 §6.14 第 5 条：`for i, v in xs` 双绑定循环头——第一个模式是下标（`usize`），第二个是元素；范围只产生一个值，不接受双绑定，报 LX0241；v0.51 补 §6.19.6：`--split` 多单元下 core 的方法体只定义一次，切分器按整块处理跨行函数头与跨行注释；v0.50 补 §6.19.8 `char` 的 ASCII 层，`to_upper`/`to_lower` 随之改写为 lx；v0.49 补 §6.19.7 泛型目标 impl：`impl Vec<T>` 按接收者实例化、方法体的类型参数可用；v0.48 增 §6.19 预置标准库 `core`：`core/*.lx` 由 `include_str!` 内嵌、无条件注入在用户程序之前，`core` 为保留名（`LX0295`），优先级为用户 impl > core > 内建）；v0.47 增 §6.18 内建类型的 `impl`：`str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64` 可写方法并同名覆盖内建方法，`self` 按值传，符号前缀 `lx_impl_{类型名}`；v0.46 增 §6.17 字符串解析与切分：`to_i32`/`to_i64`/`to_f64`、`chars`/`lines`/`split`；v0.45 增 §6.16 标量数值方法；v0.44 补运行时参数口径：GC 触发比较已提交字节、回收后按存活堆比例抬阈值（DESIGN §19.2），分配失败先回收重试一次再 panic，语言层不提供手动回收入口（§19.3，`gc.collect()` 一类名字是 `LX0206`），阈值初值与统计输出走 `LX_GC_THRESHOLD`/`LX_GC_STATS`；v0.43（v0.43 只改运行时口径，语法与类型系统不变：托管对象从"闭包环境"扩到字符串/`Vec`/`Map` 的数据缓冲，指向对象内部的视图指针由运行时自维护的对象起点二分索引解析回所属对象（不是 C 栈保守扫描），回收触发条件为堆字节预算；v0.42（v0.42 修正借用判定的两处口径：语句末尾拉伸限定在同一词法作用域、`for x in Vec` 按贯穿循环体的共享借用处理；v0.41 把 §6.15 的入口从 `Vec<T>` 扩到切片与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`），急切组合子改由 `{data,len}` 句柄共用，`zip` 参数接受 `Vec` 或切片；v0.40 新增 §6.15 惰性迭代器链 `Iter<T>`：`Vec<T>::iter()` + 适配器 + 消费端，语法与类型系统口径见该节；v0.39 把 `u32` 从 `int32_t` 改为 `uint32_t`，是无符号语义的修正；v0.38 补齐四处代码生成覆盖：`for x in 数组`、`char ↔ u32` 互转、块值类型推断、闭包参数按形参推断，均无语义变化；v0.37 仅统一预置容器类型名大小写：`Vec<T>`、`Vec::new()`，无语义变化；v0.36 口径为 v0 已冻结，M3 借用/span/trait 约束/代码生成（含捕获闭包、泛型函数/struct/enum/方法单态化、方法自带泛型、块状 match 分支、if 作为值、关联函数、Vec<T>、切片、`Option`/`Result` 与 `?`、`Option`/`Result` 双向转换、`Result` 安全方法、`defer`、print/println；M4.1 闭包捕获变量堆提升，M4.2 `for`/`match` 绑定捕获提升，M4.3 闭包返回闭包类型推断，M4.4 字符串运行时，M4.5 模板插值/字符串切片，M4.6 `d` 模板编译期 dedent；v0.35 不再支持自由函数 `len(x)`，统一 `.len()`，数组也支持）已落地）


**项目：** Liuxing Programming Language（流星）  
**命令名：** `lx`  
**源文件扩展名：** `.lx`  
**依赖文档：** `DESIGN.md` v0.3（闭包系统与 GC，Patch-01 已生效）

**修订记录：**

| 版本 | 内容 |
|---|---|
| v1.52 | 泛型 `struct`/`enum` 具体实例与元组结构体可作 `Map`/`Set` 键；`#[derive(Eq, Hash)]` 支持泛型与元组结构体并带上参数界限；元组结构体位置构造 `Pair(a, b)`；泛型枚举具名字段变体构造 |
| v1.46 | 泛型具名结构体模式：按匹配实例类型实参替换字段类型（含嵌套泛型），支持 `match`/`let`/`if x is 模式`、`..`、嵌套模式与跨模块结构体路径；引用上的 `let` 元组/结构体解构先解引用字段 |
| v1.45 | 补齐时间与数学延后标量方法：浮点 `tan`/`asin`/`acos`/`atan`/`atan2`/`log2`/`log10`/`is_finite`/`is_infinite`；整数 `trailing_zeros`/`rotate_left`/`rotate_right`（内联 lowering、`f32` 走 `*f`、`rotate` 按位宽掩码、`trailing_zeros` 零输入返回位宽） |
| v1.44 | `match` 范围模式补全半开/开上界：新增整数与 `char` 的 `lo..hi`、`lo..`、`..hi`（与 `lo..=hi`/`..=hi` 共用边界校验与 lowering，半开下界须严格小于上界；浮点范围仍暂不支持） |
| v1.40 | `match` 新增整数/字符闭区间范围模式 `lo..=hi`、`..=hi`（仅 `match` 分支，边界限字面量，不绑定变量，越界/空范围报错；暂不支持半开/开上界/浮点） |
| v1.39 | `#[derive(Hot)]` 支持 `char` 与 `Vec<u8>` 原生 `TAG_BYTES` 字节编码；`Decoder::as_bytes` 改为 `raise HotError` 并校验 `TAG_BYTES` |
| v1.38 | `lx::hot` 新增 `HotState` trait（`hot_to_snapshot`/`hot_restore`），`#[derive(Hot)]` 生成 trait 实现；依赖包内可直接 `use lx::hot::…`（模块路径按全局根回落） |
| v1.37 | 新增 `#[export(symbol = "...")]` 顶层函数 C 符号导出属性（共享库/热模块入口）：生成默认可见性的精确 C 符号包装，签名限标量/`bool`/`char`/`Ptr<T>` 与指向它们的引用，非 extern/非泛型/无 `raise`，`symbol` 不得与 `lx_<函数名>` 生成符号同名（`LX0320`） |
| v1.36 | 新增 `#[derive(Hot)]` 自动快照编解码（`lx_hot_encode`/`lx_hot_decode`/`lx_hot_to_bytes`/`lx_hot_from_bytes`），支持标量/Option/Vec/Set/Map/ResourceId/嵌套具名类型与枚举三形态；按字段名兼容、缺失字段零值/空容器/None 补全、类型变化与未知变体报 HotError |
| v1.35 | 新增热重载快照编码模块 `lx::hot`（源文件 `core/hot.lx`，保留命名空间 `lx`，不注册 `core::hot`）：TLV 值帧/object/seq/set/map/enum/option/ref、`Encoder`/`Decoder`、字段名兼容读取、`encode_snapshot`/`decode_snapshot`、`HotError`、`ResourceId`/`ResourceRegistry` |
| v1.34 | 整数 `/` 与 `%` 运行期检查：全部整数宽度零除数 panic `整数除法: 除数为零`、有符号 `MIN / -1` 与 `MIN % -1` panic `整数除法: 溢出`（`lx_panic_raise`，可 `catch`、未捕获退出码 101，不再是 C UB/SIGFPE）；浮点 `/` 与 `%` 不检查 |
| v1.33 | 新增纯 lx 模块 `core::time`（`core/time.lx`）：`DateTime`/`Duration` 两个 copy 结构体、RFC 3339 解析/格式化（严格子集、UTC `Z` 输出 3/6/9 位小数）、`now_utc`、与 `utc_iso` 同域的 epoch 秒/毫秒互转；解析 `raise str`，域越界与 `Duration` 溢出 panic |
| v1.32 | 标准库数值扩展 P1：浮点 `round`/`trunc`/`is_nan`/`sin`/`cos`/`log`/`exp`；整数 `checked_*`（8 个，失败返回 `None`）、`wrapping_*`（6 个，补码回绕、移位掩码）、`div_ceil`（零除数/结果溢出 panic）、`count_ones`/`leading_zeros`（`u32`）；`str.to_i64_radix`/`to_u64_radix`（`core/str.lx`，radix 2..=36、整串消费、越界 `None`） |
| v1.31 | 落地 Unix socket 异步 `SCM_RIGHTS`：新增 `AsyncUnixStream`/`AsyncUnixDatagram` 的 async `send_with_fd`/`recv_with_fd`（datagram 另加 `send_to_with_fd`/`recv_from_with_fd`），复用 fd waiter poller，接收端返回新 `File`；新增 `net_async_unix_send_with_fd`/`net_async_unix_recv_with_fd`/`net_async_unix_dgram_send_with_fd`/`net_async_unix_dgram_send_to_with_fd`/`net_async_unix_dgram_recv_with_fd` 内建与固定布局结果结构；修复异步凭据与 `SCM_RIGHTS` `poll` 中 cmsg 控制缓冲区作用域 UB；新增 `examples/async/async_unix_scm_rights.lx` 与 `unix_scm_rights_async_roundtrip_and_errors`，教程 17.16.14/19.9、设计稿阶段 9、系统接口分层 v2 §6.3 与 22.reference 同步；剩余边界仅 Windows AF_UNIX |
| v1.30 | 落地最小文件句柄 `core::file::File` 与 Unix socket 同步 `SCM_RIGHTS`：同步 `UnixStream`/`UnixDatagram` 新增 `send_with_fd`/`recv_with_fd`（datagram 另加 `send_to_with_fd`/`recv_from_with_fd`），接收端返回新 `File`；Windows 返回 `UnixSocket: 当前平台不支持`；新增 `core/file.lx`、`tests/core/file_fd.lx`、`examples/std/unix_scm_rights.lx`、教程 17.13.1/17.16.14 与 22.reference 同步；异步 `SCM_RIGHTS` 留后续 |
| v1.22 | 落地 UDP 广播与组播选项：`core::net::UdpSocket`/`AsyncUdpSocket` 新增 `set_broadcast`、`join_multicast_v4`/`leave_multicast_v4`、`join_multicast_v6`/`leave_multicast_v6`、`set_multicast_loop_v4`/`set_multicast_ttl_v4`、`set_multicast_loop_v6`/`set_multicast_ttl_v6`（同步选项方法，关闭后返回已关闭）；新增内建 `net_udp_option_fd`（opt 1..9）与运行时 `lx_net_udp_option`（POSIX `inet_pton` / Windows `InetPtonA`）；TTL 0..255、地址字面量、接口索引校验；教程 17.16.4/19.9、示例与测试同步 |
| v1.21 | 落地 HTTPS 服务端设计 v1 的 `core::http_server`：新增模块注册 `core/http_server.lx`；`HttpListener`/`HttpsListener` 异步 `bind`/`accept`，`HttpServerConn` 提供 `recv_request`/`send_response`/`quiesce`/同步 `close`（MustClose）及 TLS 查询；`HttpServerRequest`/`HttpServerResponse` 请求响应模型与托管响应头；`TlsServerConfig::alpn_protocols` 与 `core::http::bytes_to_str` 公开；教程 17.16.7/19.9、示例 `examples/async/http_server.lx`/`https_server.lx`、离线回归与集成测试同步 |
| v1.20 | 落地 TLS 服务端阶段 2a：`TlsServerConfig::set_alpn` 服务端 ALPN 选择（`SSL_CTX_set_alpn_select_cb`、配置期空列表/空协议/超 255 字节校验）；`TcpStream`/`AsyncTcpStream` 新增 `tls_peer_subject()`/`tls_alpn_selected()`；新增内建 `net_tls_ctx_add_alpn`/`net_tls_peer_subject`/`net_tls_alpn_selected`；示例、离线回归 `tests/core/net_tls_server.lx`、集成测试 `crates/lx/tests/tls_server.rs`、教程 17.16.6/19.9、设计 v2 §6.3、TLS 设计 v1 与 22.reference 同步；边界：HTTPS 服务端另立设计稿 |
| v1.19 | 落地 TLS 服务端与 mTLS 阶段 1：`core::net::{TlsClientAuth, TlsServerConfig, TlsClientConfig, TlsListener, AsyncTlsListener}` 与 `TcpStream`/`AsyncTcpStream` `connect_tls_with`/`start_tls_with`；`accept` 内握手、同步 `set_timeout` 联合约束 accept/握手、异步取消只清理本次连接；新增 `net_tls_ctx_new`/`net_tls_ctx_close`/`net_tls_accept_fd`/`net_tls_start_fd_with`/`net_async_tls_connect_with`/`net_async_tls_accept_fd`；修复 `TcpStream::connect_tls` 构造流 UAF；新增 `examples/std/tls_server.lx`、`examples/async/async_tls_server.lx`、`tests/core/net_tls_server.lx`、`crates/lx/tests/tls_server.rs`，教程 17.16.6/19.9、设计 v2 §6.3 同步；边界：服务端 ALPN/对端证书与 ALPN 查询/HTTPS 服务端留阶段 2 |
| v0.3 | 初版草案：词法、EBNF、类型系统、所有权与借用 |
| v0.4 | 冻结：§16 六项待确认事项按推荐值确认（D-01 至 D-06），补充 `Vec<T>` 接口（§11.1），分配失败统一为 panic |
| v0.5 | 追加 §17 附录 B 诊断码表（M2 语义检查实际使用的码）；正文未改 |
| v0.6 | §5.2 补 v0 实现口径（顺序点区间、字段路径重叠、闭包环境借用）；LX0216/LX0217 释义按实际实现更新 |
| v0.7 | AST 的 `Expr` 拆为 `Expr { kind, span }`，诊断定位到子表达式；语言语义不变 |
| v0.8 | §4.3 补 trait 约束的 v0 实现口径；§17 增 LX0247/LX0249，标注 LX0248 保留；§12.7 补浮点 |
| v0.9 | §17 增 LX0250/LX0251（M3.4 代码生成器的覆盖边界） |
| v0.10 | §11 补内建 `print`/`len` 的只读实参口径（不移动、不消耗） |
| v0.11 | §17 补 LX0250 覆盖说明：enum 标签联合、`match` 与无捕获闭包已纳入代码生成 |
| v0.12 | §6.6 补 v0 代码生成的闭包表示（`lx_closure` + 堆环境）与已知偏差 |
| v0.13 | 新增 §6.7 泛型单态化的 v0 口径（调用点推断、名字修饰、递归复用、未覆盖项） |
| v0.14 | §6.7 增补泛型 struct 单态化（字段/期望类型推断、`Pair__i32` 命名、嵌套实例）；§17 增 LX0252 |
| v0.15 | §6.7 增补泛型 enum 单态化（载荷推断/期望类型、`Maybe__i32` 命名、`match` 分支字段替换）；LX0252 覆盖 enum |
| v0.16 | §6.7 增补泛型方法单态化（`impl Pair<T>`、按接收者实参生成 `Pair__i32_method`、右值接收者取址） |
| v0.17 | §11 `print` 不再自动换行，新增 `println`（末尾换行）；两者都要求 `Display`、只读实参 |
| v0.18 | §6.7 方法自带泛型 `fn map<U>`（从实参/闭包体推断 `U`、`Pair__i32__f64_map`）；§8.2 `match` 分支可写块，块尾表达式作为臂值 |
| v0.19 | §8.2 `if` 作为值纳入代码生成（语句表达式承接、`else if` 链）；§6.7 关联函数 `Type::func(args)`（含泛型 impl 目标推断）；§8.3 补关联函数不能当方法调用 |
| v0.20 | 新增 §6.8 `Vec<T>` 的 v0 代码生成（void* 缓冲 + len/cap、单态化运行时、`new/push/len/is_empty/clear/下标/for`）；§11.1 标注 `pop` 与切片暂未落地 |
| v0.21 | 新增 §6.9 切片 `&v[lo..hi]` / `&[T]` 的 v0 代码生成（胖指针 `lx_slice_T`、范围/越界检查、下标、`len`/`is_empty`、`for`）；§5.2 切片借用纳入 push 冲突；§8.4 口径修正 |
| v0.22 | 补全可变切片 `&mut [T]`：`&mut v[..]` 生成同一胖指针、`s[i]` 可写入、可作函数形参与返回；借用检查把可变切片借用挂到容器，切片存活期间直接改容器报 LX0217；索引读纳入 NLL 最后使用点 |
| v0.23 | 新增切片方法 `fill`/`swap`（`&mut [T]`，`fill` 要求元素可复制）；补全 `Vec::pop` 与内建 `T?` 代码生成（`Option__T` 标签联合、`Some/None` 变体、`match` 可解构） |
| v0.24 | 新增 `Option` 方法 `unwrap_or`/`unwrap_or_else`/`expect`/`is_some`/`is_none`；`?` 在返回 `Option` 的函数中落地（None 提前返回）；不提供裸 `unwrap`（LX0250） |
| v0.25 | 内建 `Result<T, E>` 代码生成（`Ok`/`Err`、`match`、`Result__T__E` 单态化）；`?` 在返回 `Result` 的函数中落地（Err 提前返回并校验错误类型） |
| v0.26 | `defer` 代码生成：按词法作用域逆序清理，覆盖正常退出、`return`、`break`、`continue`；返回值先求值到临时变量再执行清理 |
| v0.27 | 新增 `Result` 安全方法 `is_ok`/`is_err`/`unwrap_or`/`unwrap_or_else`/`expect`（不提供裸 `unwrap`/`unwrap_err`，LX0250） |
| v0.28 | 新增 `Result` 转换方法 `ok()`/`err()`：把 `Result<T, E>` 转成 `T?`/`E?`，`Ok`/`Err` 对应 `Some`，另一分支为 `None` |
| v0.29 | 新增 `Option` 转换方法 `ok_or(E)`/`ok_or_else(fn(): E)`：把 `T?` 转成 `Result<T, E>`，`Some` 对应 `Ok`，`None` 对应 `Err` |
| v0.30 | M4.1：闭包捕获的参数/简单 `let` 变量提升为堆单元，外层与闭包共享状态；环境结构体保存指向捕获存储的指针 |
| v0.31 | M4.2：`for` 绑定、`match` 分支绑定也提升为堆单元；范围循环每次迭代新建单元 |
| v0.32 | M4.3：闭包返回闭包时，尾表达式闭包参与返回类型推断；支持工厂返回带捕获环境的闭包 |
| v0.33 | M4.4：`str` 运行时 `lx_str`（data+len）、字面量带长度、`len`/`.len()`/`.is_empty()`、`str + str` 拼接、按字节的相等与字典序比较 |
| v0.34 | M4.5：反引号模板 `${expr}` 插值、`s[lo..hi]` 字符串范围切片、内建 `to_string` |
| v0.35 | 不再支持自由函数 `len(x)`，统一为 `.len()`；数组也支持 `.len()`/`.is_empty()`；误用 `len(x)` 报 LX0260 并提示 `.len()` |
| v0.36 | M4.6：`d` 前缀模板在 parser 阶段做编译期 dedent（去首尾换行/公共缩进，插值表达式不参与）；三引号不再是推荐写法 |
| v0.37 | 语言层预置容器类型名统一为 `PascalCase`：`vec<T>` → `Vec<T>`、`vec::new()` → `Vec::new()`、`vec::pop` → `Vec::pop`；C 侧生成符号与运行时仍为 `lx_vec_*`，不随语言层改名 |
| v0.38 | 新增 §6.14：`for x in 数组`、`char ↔ u32` 的 `as`、块值类型由尾表达式推断、闭包参数按形参 `fn(T): U` 推断，四项纳入代码生成 |
| v0.39 | `u32` 由 `int32_t` 改为真正的 `uint32_t`（无符号打印 `%u`、无符号回绕），无后缀整数字面量跟随期望宽度 |
| v0.42 | 借用判定两处口径修正：语句末尾的拉伸不再跨词法作用域（修块/循环内两次 `&mut` 方法调用的误报）；`for x in v` 登记贯穿循环体的共享借用，体内改写源向量报 LX0217（修 `Vec` 遍历期间的悬垂读） |
| v0.41 | B9.2c：§6.15 的入口扩到切片（`&[T]`/`&mut [T]`）与 `Map`/`Set`（`keys()`/`values()`/`pairs()`、`Set::iter()`）；急切组合子由 `Vec` 一处实现改为按 `{data,len}` 句柄共用；`zip` 参数接受 `Vec` 或切片 |
| v0.40 | 新增 §6.15：`Vec<T>::iter()` 返回惰性 `Iter<T>`；`map`/`filter`/`take`/`skip`/`enumerate`/`zip` 只登记状态，`next`/`collect`/`fold`/`count`/`for_each`/`any`/`all` 与 `for` 才是消费端 |
| v0.45 | 标准库 S1：新增 §6.16 标量数值方法 `abs`/`min`/`max`/`clamp`/`pow`；同类型进出、无隐式提升，接收者只求值一次 |
| v0.47 | 内建类型可写 `impl`：目标限 `str`/`char`/`bool`/`i32`/`u32`/`i64`/`f64`，方法可同名覆盖内建方法，`self` 按值传，C 符号前缀 `lx_impl_{类型名}`（§6.18） |
| v0.46 | 标准库 S2：新增 §6.17 字符串 `to_i32`/`to_i64`/`to_f64`（严格整串解析，越界得 `None`）、`chars`（`Vec<u32>` 码点）、`lines`、`split`；临时 `Vec` 也能直接取 `.len()` |
| v0.88 | 补 §4.3 第 10 条：`dyn Trait` 第三批——`&dyn Eq` 的 `==`/`!=`；`&dyn Ord` 的 `cmp(other: &dyn Ord): Ordering` 与 `<`/`<=`/`>`/`>=`；`Eq` 跨具体类型为 `false`，`Ord` 跨具体类型运行时 panic；继承 `Eq`/`Ord` 的用户 trait object 通过 upcast 使用操作符与方法 |
| v1.16 | 落地 socket 选项：`TcpStream::set_nodelay`/`set_keepalive`/`peer_port`、`TcpListener::set_timeout`（`accept` 超时返回 `Err("timeout")` 且监听器可继续 `accept`，POSIX `poll` 预等待 / Windows `select`，`0` 恢复阻塞）、`AsyncTcpStream::set_nodelay`/`peer_port`；内建 `net_set_nodelay_fd`/`net_set_keepalive_fd`/`net_peer_port_fd`；`tests/core/net.lx` 离线路径 + `crates/lx/tests/net_options.rs` 集成用例 |
| v1.15 | 落地 HTTP/1.1 keep-alive 与运行时连接池：`core::http` / `core::http_async` 默认 `Connection: keep-alive`；内嵌池 `net_http_pool_take/put/fd/tls/untrack/close_all`（键 `(kind, tls, host, port)`，空闲 `LX_HTTP_IDLE_MS` 默认 60000、0=不复用，单键 4 / 全池 32）；复用条件（定界明确、无多余字节、`response_keeps_alive`），明文 `MSG_PEEK` 探测，复用连接读头前失败且幂等换新连接重放一次；`close_all()` 同步/异步分别关闭空闲连接；异步 chunked 定界 `lx_anet_chunked_end` + `mode=4` + `recv_chunked`；`core::http` 新增 `chunked_end`/`is_idempotent_method`/`response_keeps_alive`/`close_all`；`tests/core/http.lx`、`crates/lx/tests/http_keepalive.rs`、教程 17.16/19.9、设计 v2、`22.reference.md` 同步 |
| v1.14 | 落地稳定帧零分配观测（f32/RawBuf 设计阶段 D 语言/运行库侧，P8=B）：`LX_ALLOC_STATS=1` 开启分配计数；内建 `alloc_count(): i64`（未开启返回 `-1`）；`lx_gc_alloc`/`lx_rawbuf_alloc` 入口计数 + 运行库 `malloc`/`calloc`/`realloc` 宏旁路（入口函数底层取内存不重复计数）；默认关闭不做原子累加；计数原子可跨线程观察；稳定帧 `RawBuf` 复用容量差为 0（`tests/zero_alloc.rs`） |
| v1.13 | 落地 `RawBuf<T>` 无托管数据块阶段 C：FFI `borrow` 展开为 `T *data, int64_t len`（不移动、不 `lx_gc_keep`）、`RawBuf` 切片 `&[T]`/`&mut [T]` 借用、`LX0393` 全部 FFI 越界诊断、`borrow` 实参 move 分析按只读处理（修复漏释放）、`LX_RAW_STATS` 多线程原子计数；线程/共享口径 `is_share = false`（进 `spawn`/`spawn_thread` 报 `LX0391`+`E0502`/`E0503`，`unsafe share` 报 `LX0391`）；`examples/ffi/ffi_rawbuf_borrow.lx`、`crates/lx/tests/rawbuf_ffi.rs`、教程 23.2、附录 `LX0393` 同步 |
| v1.12 | 落地 `&dyn A + B` 多 trait object：语法 `&dyn A + B` / `&mut dyn A + B` / 拥有式 `dyn A + B` / `Box<dyn A + B>`，成员顺序无关、去重、蕴含成员自动省略；每个成员对象安全（`LX0264`）、跨成员关联类型重名 `LX0264`；`&T` 强转、交集到成员/祖先、子 trait object 到交集、交集之间按蕴含转换；方法沿成员解析，同名歧义 `LX0262`；内建 trait 可作成员；泛型 trait 成员与实参推断；交集 vtable 复用 `{data, vt}` 胖指针布局，动态源到交集目标的强转在 GC 堆构造交集 vtable；教程 12.5、设计稿《流星语言多 trait object 设计 v1》同步 |
| v1.11 | 落地 `RawBuf<T>` 无托管数据块核心（设计稿阶段 B）：内建泛型、64 字节对齐 malloc/free 无 GC 布局、构造/长度/容量/`push`/`pop`/`resize`/`reserve`/`fill`/`copy_from_slice`/`copy_within`/`clear`/`free`/`to_vec`/索引/切片/可变切片、唯一所有权与 move 语义、确定性析构（含 panic 展开与 match 绑定）、`LX0390`–`LX0392`、`LX_RAW_STATS` 观测；教程 §17.17、附录错误码、`examples/memory/rawbuf.lx`、`tests/core/rawbuf.lx`、`crates/lx/tests/rawbuf.rs` 同步 |
| v1.10 | 落地 `f32` 真单精度类型：C `float`（4 字节）独立语义与代码生成；`f32`/`f64` 混合报 `LX0211`，整数混算跟随浮点一侧；`2.5f32`/`1f32`/`1e3f32` 后缀生效、期望 `f32` 处字面量取 `f32`；方法 `sqrtf/floorf/ceilf/powf` 同型进出；常量折叠按 `CTy::F32` 带 `f` 后缀；FFI 全链路放开（形参/返回、struct、回调、变参提升、`Vec<f32>`、切片、C 返回 `Vec<f32>`）；教程 04 同步 |
| v1.09 | 落地内建 `IntoIterator` trait object：内建协议 `type Item; fn into_iter(&self): Iter<Self::Item>` 与 impl 通用校验；`&dyn IntoIterator<Item = T>` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>` 支持用户类型、`Vec`、数组、切片、`Iter` 句柄；`for x in dyn` 与显式 `into_iter()` 经 vtable 取 `Iter<T>` 句柄；用户类型 `impl IntoIterator` 支持 `for x in f`/`for x in &f`；`Item` 投影解析、子 trait 向上强转、泛型 impl、缺失 `Item` 绑定 `LX0253`、强转不匹配 `LX0211`；`lx_iter_T` typedef 前移；新增 `tests/core/intoiterator_dyn.lx`、`crates/lx/tests/intoiterator_dyn.rs`、`examples/types/intoiterator_dyn.lx`，教程 12.4/12.5、设计稿《流星语言 IntoIterator trait object 设计 v1》同步 |
| v1.08 | 落地 HTTP/2 重定向跟随：`core::http2::request` 新增 `max_redirects` 参数（0..10，越界 `Err("HTTP/2: 重定向次数必须在 0..10")`，0 直接返回首个响应）；>0 时自动跟随 3xx，303 及 301/302 的非 GET/HEAD 改 GET 并清 body、307/308 保留方法与 body，相对 `Location` 由 `core::http::resolve_location` 解析，缺 `Location` 报错、超过上限报 `HTTP/2: 重定向次数超过上限`；`get`/`post`/`post_bytes` 保持不跟随；`has_body=false` 时不再发送 DATA（重定向改写为 GET 后不残留请求体）；跳链按 hop1..hop11 展开（`.await` 不能进循环/分支）；新增集成用例 `http2_redirect_following`（302/303 改 GET、307 保留 POST body、绝对 Location、循环超限、0 不跟随、越界参数），教程 19.9、设计 v2 §6.3 同步 |
| v1.07 | 落地 HTTP/2 多路复用客户端 `core::http2`：`get`/`post`/`post_bytes`/`request`（不跟随 3xx 重定向），`https://` 走 TLS ALPN h2、`http://` 走 h2c prior knowledge（默认 80），连接按 `(tls, host, port)` 进程内复用、并发请求以奇数 stream id 多路复用；运行时内嵌 HTTP/2 帧状态机（SETTINGS/PING/WINDOW_UPDATE/RST_STREAM/GOAWAY/HEADERS+CONTINUATION/DATA 流控、HPACK 静态/动态表与 Huffman 解码）；新增内建 `net_async_h2_request`，`core::http2` 复用 `core::http` URL/响应头解析；取消发 RST_STREAM；新增 `crates/lx/tests/http2.rs`、`tests/core/http2.lx`、`examples/async/http2.lx`，教程 19.9、设计 v2 §6.3 同步；边界：仅客户端、不自动重定向、TLS 服务端/mTLS 不支持 |
| v1.06 | 落地 trait 异步方法支持 trait object：带 `async fn` 的 trait 支持 `&dyn` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>` 调用异步方法并 `.await`，对象安全不再因 async 报 `LX0264`；vtable 异步槽返回擦除后的 `lx_future *`，具体实现生成构造 Future 的 shim；dyn 调用返回 `Future<T>`，`.await` 走既有状态机边界；支持多实现类型、同步/异步/blocking 混用、默认 async 方法、trait 泛型、关联类型绑定与父 trait 强转；泛型方法 `LX0264`、泛型 async 方法/泛型 impl `LX0301` 边界保持；新增 `tests/core/trait_async_dyn.lx`、`crates/lx/tests/trait_async_dyn.rs`、`examples/types/trait_async_dyn.lx`，教程 12.4/12.5、设计稿《流星语言 trait 异步对象设计 v1》同步 |
| v1.05 | 落地 TLS 客户端（系统 OpenSSL 动态加载）：`core::http`/`core::http_async` 支持 `https://`（TLS 1.2/1.3、SNI、证书链与主机名/IP 校验）；`TcpStream`/`AsyncTcpStream` 新增 `connect_tls`/`start_tls`/`start_tls_if` 与 `net_tls_*` / `net_async_tls_connect` 内建；运行时 `dlopen`/`LoadLibrary` 加载 `libssl`/`libcrypto`（OpenSSL 1.1/3.x，`LX_TLS_LIB_PATH` 指定目录、`LX_TLS_CA_FILE` 指定 CA），缺失依赖 panic 并列出 macOS/Linux/Windows 安装命令；`parse_url_tls` 公开，非 http(s) 文案改为 `HTTP: 仅支持 http:// 或 https:// URL`；Linux 链接补 `-ldl`；新增 TLS 测试与示例，教程 17.16.3/19.9、设计 v2 §6.3 同步 |
| v1.04 | 落地 trait 方法 `async` / `blocking` 支持：trait 声明/impl/默认体 `async fn`/`blocking fn`，修饰匹配 `LX0257`、互斥 `LX0302`；async 默认体支持 trait 泛型参数与关联类型替换、泛型约束分派；async 方法对象安全 `LX0264`，泛型 async 方法/泛型 impl `LX0301`；blocking 方法 async 上下文调用 `E0520`，支持默认体/约束分派/trait object；新增 `tests/core/trait_async_methods.lx`、`tests/core/trait_blocking_methods.lx`、`crates/lx/tests/trait_async_methods.rs`（6 例）与两个示例，教程/设计稿同步 |
| v1.03 | 落地 trait 方法自身泛型参数：trait 声明/impl/默认体 `fn m<U: Bound>(&self, x: U): U`；impl 方法类型参数按位置映射并校验个数与约束（`LX0257`）；方法泛型与 trait 泛型组合；泛型约束分派调用泛型方法；bounds 未知 trait/约束不满足 `LX0249`，类型参数重名 `LX0231`；带泛型方法的 trait 不满足对象安全 `LX0264`；新增 `tests/core/trait_method_generics.lx`、`crates/lx/tests/trait_method_generics.rs`（6 例）、`examples/types/trait_method_generics.lx`，教程 12.4/12.5、设计稿同步 |
| v1.02 | 落地 trait 泛型参数：`trait Trait<T>` 声明与 `impl Trait<i64> for X` / `impl<U> Trait<U> for W<U>`；泛型约束 `T: Trait<i64>`、trait 参数约束 `T: Display`、默认方法体与关联类型/默认绑定按实参替换；父 trait 泛型实参替换与向上强转（含 `Parent<Vec<T>>`）；`&dyn Trait<i64>` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn Trait<i64>>` / `Vec<dyn Trait<i64>>`；`&dyn Show<T>` 形参从具体实参类型或已有 dyn 值反推 `T`；`LX0238` 覆盖 trait 实参个数，`LX0255` 覆盖 trait 参数约束，`LX0249` 覆盖约束不满足/未知 trait；新增 `tests/core/trait_generics.lx`、`crates/lx/tests/trait_generics.rs`、`examples/types/trait_generics.lx`，教程 12.4/12.5、设计稿同步 |
| v1.01 | 运行时 IO 多路复用收口：fd waiter poller 改事件驱动（POSIX 唤醒 pipe / Windows 回环 UDP socket 对，阻塞 `poll`/`WSAPoll(-1)`，注册/取消/消费写唤醒字节立即重建等待集，无等待项不空转，初始化失败退回 10ms）；无语言 API 变化；新增 `async_tcp_poller_multiplexes_concurrent_sockets` 集成用例与 `fdw_poller_is_event_driven` 单测，教程 19.9、设计 v2 §6.3 同步 |
| v1.00 | 落地 L2 异步 HTTP 客户端 `core::http_async`：共享 `core/http.lx` 纯解析/构造逻辑（`build_request_head`/`parse_response_head`/`response_framing`/`parse_url`/`decode_chunked`/`resolve_location` 等提升为 `pub`）；基于 `AsyncTcpStream` 提供 `get`/`post`/`post_bytes`/`request`（返回 `core::http::HttpResponse`，仅 `http://`、`Connection: close`、chunked/`Content-Length`/EOF 定界、重定向 0..10）；`AsyncTcpStream` 新增 `recv_until`/`recv_body`，运行时新增 `net_async_recv_until`/`net_async_recv_exact`/`net_async_recv_all`/`net_async_recv_body` 内建 future；示例 `examples/async/async_http.lx`、回归 `tests/core/async_http.lx`、net 集成用例、教程 19.9、设计 v2 §6.3 同步 |
| v0.99 | 落地 L2 `core::net::AsyncTcpListener`：`bind`/`accept` async + 同步 `local_port`/`close`/`is_closed`/`drop`（无 quiesce）；新增内建 `net_async_accept` 与非阻塞 accept（接受连接显式非阻塞），取消/超时只摘 fd waiter 不关闭监听 fd 可继续 accept；示例 `examples/async/async_tcp_listener.lx`、回归 `tests/core/async_tcp_listener.lx`、net 集成用例、教程 19.9、设计 v2 §6.3 同步 |
| v0.98 | 落地拥有式 trait object 与 `Box<T>`：裸 `dyn Trait` 与 `Box<dyn Trait>` 同型（`Box::new` 构造 `Box<T>`，`T`/`Box<T>` 装箱、`dyn Child`→`dyn Parent` 向上强转、`&owning_dyn` 借出、`&Box<T>` 借出为 `&dyn`）；vtable 新增 `drop` 槽与 `lx_dyn_drop` helper 析构堆上具体值，`Box<T>` 析构 `T`；内建 trait object 拥有式分派与 `println` 不移动；`Box::new` 非法参数 LX0211/LX0210，全局拥有式 dyn LX0372；教程 12.5、SPEC §4.3 第 10 条、`tests/core/dyn_owned.lx`、`examples/types/dyn_owned.lx` 同步 |
| v0.97 | 落地跨模块同名 trait 消歧：trait 按声明模块全路径键登记（根级与内建 trait 保持裸名），`impl`/泛型约束/父 trait/`dyn Trait`/关联类型投影按路径与模块作用域 `use` 绑定解析（`use` 绑定预签名收集）；同模块重复声明 LX0231、跨模块私有 trait LX0277；modnames 将 trait 声明与引用改写为模块唯一名，vtable/shim 按唯一名分家 |
| v0.96 | 落地 L2 异步 DNS：`AsyncTcpStream::connect` 主机名解析走固定 resolver 线程池（默认 4 线程，`LX_DNS_THREADS` 可调 1..32），IP 字面量快路径；候选地址逐个非阻塞 connect 并自动回退，取消丢弃进行中解析结果不强杀 `getaddrinfo`；同步路径回退；net 集成用例、教程 19.9、设计 v2 §6.3 同步 |
| v0.95 | 修 `async fn main` 入口驱动：轻量 main waker（condvar 等唤醒 + 安全阻塞登记 + timer_refs/released 释放）替换 `_w=NULL` 空转 poll，`sleep`/`with_timeout`/`race`/句柄 await 在 async main 中走真挂起与 waker 唤醒；新增 `tests/core/async_main_timeout.lx` 及集成用例；教程 19.5.4/19.7.2、设计 v2 同步 |
| v0.94 | 收口 `AsyncTcpStream` 两项缺口：状态机 future 取消钩子向下取消 `_pK` 槽当前内层 future（计时器/fd waiter/嵌套状态机），句柄等待槽只摘 waiter 不取消子任务；`quiesce` 显式状态短路（已 closed 返回 Err、已 quiesced 返回 Ok 不再 syscall、shutdown 失败不置位）；回归示例与 net 集成测试同步 |
| v0.93 | 落地 `core::net::AsyncTcpStream`（L2 异步 socket 最小集：`connect`/`send`/`recv`/`quiesce` 异步方法 + 同步幂等 `close`、`local_port`/`is_closed`/`drop`；`quiesce` 未完成时 `close` 返回 `Err`，`drop` 兜底关闭）；新增运行时 fd waiter poller 与内建 `net_async_connect`/`net_async_send_all`/`net_async_recv`（返回 `Future<Result<_, str>>`，非阻塞重试 + waker 唤醒，取消注销等待项）；示例 `examples/async/async_tcp_stream.lx`、回归 `tests/core/async_tcp_stream.lx` |
| v0.92 | 补异步方法与任务句柄类型标注：非泛型用户类型固有 `impl` 内 `async fn`（`&self`/`&mut self`/`self`/静态关联方法，挂起走状态机并捕获接收者，异步方法互调支持）；trait impl、泛型 impl/泛型 async fn、内建类型上的 async 方法仍报 `LX0301`；`TaskHandle<T>`/`JoinHandle<T>` 可作类型标注（含容器元素类型，实参个数非 1 报 `LX0238`） |
| v0.91 | 补 `core::http::HttpRequest` 请求定制（`new`/`get`/`post`/`set_method`/`set_header`/`set_body`/`set_body_str`/`set_timeout_ms`/`set_follow_redirects`/`send`）：自定义请求头校验与托管头保护、单请求超时覆盖、3xx 重定向解析与次数上限、303/301/302 方法改写与 307/308 保留；`get`/`post`/`post_bytes` 保持默认不重定向 |
| v0.90 | 补 `core::net::TcpListener` 同步 TCP 服务端（`bind` 端口范围 `0..65535`、`accept` 返回 `TcpStream`、`local_port`、幂等 `close` 与 `drop`，漏关告警 `W0101`），`TcpStream` 新增 `local_port()`；内建原语 `net_listen_fd`/`net_accept_fd`/`net_local_port_fd`（POSIX 与 Windows Winsock 双实现） |
| v0.89 | 补 §6.8 第 9 条 / §14：`?` 成功值类型放宽（仅错误类型须兼容，`let _ = f()?;` 可在返回 `Result<U, E>` 的 `main` 中丢弃任意成功值）；`main(): Result<(), str>` 返回 `Err` 向 stderr 打印 `error: <msg>` 并以退出码 1 结束（普通与 `async fn main` 一致）；新增 `core::net::TcpStream` 同步 TCP 客户端与 `core::http` 同步 HTTP/1.1 客户端（GET/POST、`http://` only，`https://` 返回 `Err`） |
| v0.87 | 补 §4.3 第 10 条：`dyn Trait` 第二批——内建 trait object（`Display`/`Eq`/`Hash`/`Ord`）与关联类型绑定 `&dyn Trait<Item = T>`；`Self::Assoc` 允许对象安全；绑定诊断复用 `LX0253`/`LX0254`/`LX0255`/`LX0264`；codegen 按绑定参数化 dyn key |
| v0.86 | 补 §4.3 第 10 条：`dyn Trait` 借用胖指针第一批——`&dyn Trait` / `&mut dyn Trait` 参数、变量、字段、返回值与方法调用；裸 `dyn Trait` 报 `LX0225`；第一批仅用户自定义 trait（未知/内建 `Display` 等报 `LX0263`）；对象安全（仅 `&self`/`&mut self` 接收者、签名无 `Self`、无关联类型、父 trait 也对象安全）不满足报 `LX0264`；`&T`/`&mut T` 强转 `&dyn`/`&mut dyn`，`&dyn Child` 向上强转 `&dyn Parent`；codegen 生成 `lx_dyn_<Trait>` 胖指针、`lx_vtable_<Trait>` 方法表、shim 与静态 vtable，支持默认方法与泛型 impl 单态化；
| v0.85 | 补 §4.3 第 7 条：关联类型界限全量强制——`Copy`/`Display`/`Eq`/`Ord`/`Hash`/`IntoIterator` 及已声明用户 trait 全部生效：impl 显式绑定与回落默认绑定的类型都必须满足每个界限，不满足报 `LX0255`；泛型 impl 绑到类型参数 `T` 时按 `T` 声明的约束判定（未声明 `: Display` 则 `type Out = T` 报 `LX0255`）；未知界限名报 `LX0249`；校验放在签名登记完成后，`impl Display for P` 写在 `impl Holder for P` 之后也能通过 |
| v0.84 | 补 §4.3 第 9 条：泛型约束上的方法解析与关联类型投影——`fn f<T: A>(x: &T)` 体内 `x.m()` 按 `T` 的 trait 约束（含父 trait）静态查方法，默认方法按回落链可用；无约束或约束未声明该方法报 `LX0246`，多个约束都声明同名方法报 `LX0262`；`T::Item` 作为类型位置的关联类型投影（`Self::Item` 在约束上下文中等价），未知关联类型报 `LX0254`，多个约束都声明同名关联类型报 `LX0262`；调用点把 `T` 替换成具体类型后按该类型的 trait impl 绑定解析（含泛型 impl 目标参数代入与 `type Out = T::Item` 嵌套投影）；泛型体内 `T::Item` 只与同一投影兼容，不能把具体类型当 `T::Item` 传入；代码生成单态化按 `(类型参数, 关联类型)` 解析投影（具体目标、`Vec`/`Map`、泛型 struct 目标） |
| v0.83 | 补 §4.3 第 8 条：trait 继承——`trait B: A` 与多重继承 `trait D: A + B + C`；父 trait 未定义报 `LX0249`，继承环报 `LX0259`；`impl B for T` 缺少任一父 trait 的实现报 `LX0261`（父 impl 可写在子 impl 之后）；父 trait 关联类型绑定与约束传递到子 trait，`T: B` 同时满足 `A`；`dyn Trait` 仍不支持 |
| v0.82 | 补 §4.3 第 5 条：用户声明 trait 的 `impl Trait for Type` 必须完整且签名一致——缺无默认体的必需方法报 `LX0256`；接收者（`self`/`&self`/`&mut self`/无接收者）、参数个数、参数类型、命名标记 `~`、返回类型不一致，或 impl 为 trait 方法额外加自身类型参数 / `async` / `blocking` 报 `LX0257`；impl 出现 trait 未声明的方法报 `LX0258`；带默认体的方法可省略，显式覆盖仍校验；`Self::Item` 先按本 impl 关联类型绑定回落再比较（与具体类型等价）；内建 `Display`/`Eq`/`Ord`/`Hash`/`IntoIterator` 沿用各自专门校验（如 `Hash`→`LX0314`、`Ord` 空体） |
| v0.81 | 顶层 `let` / `let mut` 全局变量落地：静态存储、运行期初始化与依赖拓扑排序（LX0373 环）、`&`/`&mut` 稳定地址、非 Copy 移出拒绝（LX0374）、可变性检查（LX0204）、初始化/线程归属运行时检查、GC 根槽登记、split 单次定义。`const` 仍按值内联不变；非法全局类型复用 LX0372（新语义：全局变量类型非法）。 |
| v0.78 | 补 §4.3 第 6 条：泛型 / 带类型实参的 impl 目标（`impl<T> Show for Pair<T>`、`impl Show for Pair<i32>`）上，impl 未提供的 trait 默认体同样回落注册，走与提供方法一致的单态化发射路径；此前这类默认体在代码生成查不到方法签名，调用点报 `LX0250`「只支持直接函数调用」。覆盖方法仍走实现体，回落链不变 |
| v0.77 | 补 §4.3 第 7 条：关联类型默认绑定回落——trait `type Item = T;` 给默认，impl 省略绑定时回落默认类型，显式绑定覆盖；关联类型界限 `type Item: Copy`，impl 绑定时校验具体类型满足 `Copy`（按值复制类别），不满足报 `LX0255`；其余界限（`Ord`/`Eq` 等）v1 只记录、暂不强制。语法表 `trait_assoc` 增 `[ ":" bound { "+" bound } ]` |
| v0.76 | S7 全链路统一 Unicode 字符串口径（新增 §6.22）：`char` 从 8 位字节扩到 32 位码点、`char as u8` 报 `LX0235`，新增 `b'x'` 字节字面量；`s[i]` 改返回 `u8`、`chars()` 改 `Vec<char>`、`to_bytes()` 改 `Vec<u8>`、新增 `str::from_chars`；`trim` 系列与 `split_whitespace` 的空白集扩到 Unicode `White_Space` 25 码点（core 与 codegen 同一份判定）；`to_upper`/`to_lower` 改走压缩区间表做 Unicode 简单大小写映射，`char` 新增 `to_uppercase`/`to_lowercase`/`is_uppercase`/`is_lowercase`/`is_whitespace`；`trim_matches` 族谓词回到 `fn(char): bool` 按码点跳；`split("")`/`splitn(n, "")` 改按码点边界切、首尾各补空段 |
| v0.75 | 关联类型收尾：trait 默认方法体内部（含 `Vec<Self::Item>` 局部标注）的 `Self::Item` 按本 impl 绑定回落；泛型 impl 块可绑 `Item = T`，单态化落成对应实参。codegen 回落方法清单携带本 impl 的关联类型映射，发射默认体前重新挂回 `assoc_cty`。既有泛型目标注册键限制：两个具体实例化 `impl Pair<i32>`/`impl Pair<f64>` 共用方法键报重复定义，单列看板行 |
| v0.74 | 补 §4.3 第 7 条：trait 可声明关联类型 `type Item;`，`impl` 用 `type Item = T;` 绑定；方法签名与体内标注的 `Self::Item` 按本 impl 绑定回落成具体类型；漏绑报 `LX0253`、未知关联类型报 `LX0254`。语法表增 `trait_assoc`/`assoc_binding` 产生式；v1 不支持关联类型界限、默认绑定回落、trait 继承、`dyn Trait` |
| v0.73 | 补 §4.3：trait 方法可带默认体 `fn m(&self): T { … }`；`impl` 缺省该方法时调用回落到默认体，主动覆盖同名方法则用实现体；默认体内部 `self.other()` 沿「impl 实现 → 其他默认方法」回落链解析；纯签名方法仍按宽松口径不强制 impl 提供。语法表 `trait_method = "fn" ident "(" [ params ] ")" [ ":" type ] ( block | ";" )` |
| v0.72 | 新增 §12 第 10 条：统一数值提升——算术、大小比较、相等三类二元运算两侧按同一张表取共同类型（同型不动；任一侧 `f64` → `f64`；两侧同为整数且同符号 → 取宽的，同宽时 `isize`/`usize` 优先）；**符号混合不提升**（`i32` 与 `u32`、`i64` 与 `u64` 报 `LX0211`，要求显式 `as`）；无后缀整数字面量跟随对面类型落地，字面量范围仍按落地类型检查；结果类型即共同类型，窄类型结果按自身宽度回绕。§4.4 同步改写「无任何隐式数值转换」 |
| v0.71 | 补 §4.1：`usize` 落成真正的 `uint64_t`（此前与 `i64` 共用 `int64_t` 只能按有符号解释——MAX 打印成 -1、`0 - 1` 成 -1）——打印 `%llu`、字面量 `UINT64_C`、`to_string`/`Display` 走 `lx_str_from_u64`、同型算术按 2^64 回绕、`as` 正常截断；mangle 独立（`lx_vec_usize`，与 `lx_vec_i64` 分开）；`isize` 仍落 `int64_t`（impl 表键照旧独立） |
| v0.70 | 收口 §8.4 `Map`/`Set` 键资格口径（文档对齐，无语义变化）：泛型 `struct`/`enum` 键 v1 不支持（即便手写 `impl Eq`/`impl Hash` 也报 `LX0313`）；元组结构体不能走 `#[derive(Eq/Hash)]`（`LX0311`），手写 `impl Eq`+`impl Hash` 可作键；不可变借用 / 切片 / 元组不作键。契约口径统一：「相等的键必须哈希相同」是契约、编译器不验证、v1 不做运行期一致性检测，违反会让 `get` 找不到已插入的键（表坏掉但不崩） |
| v0.69 | 补 §4.1：`()` 空元组与 `Ty::Unit` 视为同一类型（修掉 `let u = f()` 后 `g(u)` 与 `fn f(): () { }` 的「期望 ()，实际 ()」自相矛盾诊断）；unit 值能绑不能传——实参与结构体字段位置报 `LX0211` 明确诊断，不再生成 void C |
| v0.68 | 补 §4.1/§6.18：`isize`/`usize` 在 `CTy` 里加独立逻辑变体（C 侧仍落 `int64_t`，与 `i64` 同型；mangle/格式化/混算/coerce 全部跟 `i64` 同族），`impl isize`/`impl usize` 放开——impl 表键各归各的，`impl i64`/`impl isize`/`impl usize` 同名方法互不串台；`usize` 暂仍按有符号口径使用（真无符号是另一条目） |
| v0.67 | 补 §6.14 第 6 条：`Map<K, V>` 直接作 `for` 的迭代对象——元素是 `pairs()` 的 `(K, V)`；`for k, v in m` 的第一个模式绑键（类型 `K`）、第二个绑值（类型 `V`），`for (k, v) in m` 与 `for pair in m` 按 `(K, V)` 元组走。三种形状都落到 `m.pairs()` 这条既有路径（不新增遍历生成路径），顺序与显式 `pairs()` 一致——由哈希桶位置决定，跨平台稳定但非插入序；遍历期间按贯穿循环体的共享借用处理（体内 `insert`/`remove`/`clear` 报 `LX0217`），遍历结束后表照常可用。`Set<T>` 不走这条：C 侧同为 `lx_map_T_bool`、元素是裸键，仍用 `s.iter()` |
| v0.66 | 补 §3.1：`#[derive(...)]` 新增 `Hash`——声明期展开成 `fn hash(&self, seed: u64): u64`，字段按声明顺序链式混合（`self.y.hash(self.x.hash(seed))`，链式而非异或：异或会把两个相等的字段抵消）；枚举把变体序号混进 seed，保证不同变体的 seed 不同；字段类型要有 Hash 能力（标量 / `str` / 已实现 `Hash` 的具名类型），否则报 `LX0315`；泛型 / 元组结构体仍报 `LX0311`，与手写 `impl Hash` 并存报 `LX0231` |
| v0.65 | §3.3 支持结构体函数式更新 `T { f: v, ..base }`：`..base` 必须写在字段列表末尾，把基值中未被显式覆盖的字段逐个搬出来；搬移语义与字段级移动检查一致（Move 类型的基值被部分移动后整体不可再用，Copy/Share 类型等价于复制）；基值类型必须是目标结构体（LX0222），枚举变体不支持（LX0226），有 `..` 时 `LX0212` 缺字段豁免 |
| v0.64 | 补 §8.4：`Map`/`Set` 的键类型资格放开到「Copy + Eq + Hash」——手写 `impl Hash for T { fn hash(&self, seed: u64): u64 }` + `impl Eq` 的 `copy struct` / `enum` 可以当键（键的哈希转调 `T_hash`、相等转调 `T_eq`）；标量与 `str` 新增内建 `hash` 方法（`fn hash(&self, seed: u64): u64`，带 seed 才能把哈希往下传给字段）；浮点键改按位混合（此前截断成整数部分，`1.5` 与 `1.0` 同桶）；`hash` 方法签名不对报 `LX0314`；口径见《Map/Set 键设计 v1》 |
| v0.64 | 补 §12 第 3 条：浮点 `%` 走 libm 的 `fmod`（此前 codegen 把 C 不接受的 `double % double` 原样搬进生成代码，拖到 cc 阶段才炸）；整数 `%` 仍是 C 整数取余，符号跟随被除数 |
| v0.63 | 补 §8.4：`Map`/`Set` 的键类型资格——v1 限整数/`char`/`bool`/`str`（浮点可用但哈希只取整数部分），结构体/枚举等其它键类型报 `LX0313`（此前语义层放行、拖到 cc 阶段才炸）；结构体键要 `impl Hash` + `impl Eq` + `copy`，口径见《Map/Set 键设计 v1》 |
| v0.62 | 补 §6.21/§17：`catch (e)` 绑定名与外层重名单独拆出 `LX0312`（此前与 `errdefer` 用在块外共用 `LX0307`，两件事混在一个码里，读者查不到该改哪）；`catch` 的 `LX0305`/`LX0306` 补进 §17 码表 |
| v0.61 | 补 §4.1/§4.4/§6.18/§6.19：`u64` 落成真正的 `uint64_t`（此前与 `i64` 共用 `int64_t` 只能按有符号解释）——打印 `%llu`、字面量 `UINT64_C`、`to_string`/元组/结构体 `Display` 走 `lx_str_from_u64`、`pow` 在 `uint64_t` 域计算、同型算术按 2^64 回绕、`as` 到 `u64`/从 `u64` 正常截断；`impl u64` 放开（`isize`/`usize` 仍 `LX0251`）；赋值语句右侧按左侧类型取宽（字面量不再回落成裸数字）。`char` 与 `u8` 放开 `as` 互转（同一字节的位模式重解释，`char as u32` 的符号扩展不变） |
| v0.60 | 新增 §6.21 `expr catch (e) { … }` panic 边界：后缀关键字、绑住前置整个表达式；`catch (e)` 绑 panic 载荷（`str`），`catch { }` 不绑；块类型必须等于左侧类型（LX0306）；绑定与外层重名报 LX0312、跨 `.await` 报 LX0305；并修正 §6.10 第 6 条与 §7.2 第 4 条「panic 不跑 `defer`」的过时口径 |
| v0.59 | §9 支持变体短写：`match` 臂里省略枚举名直接写变体名（`Row`/`Text(s)`/`Rect { w, h }`），枚举由被匹配值类型给出，纯类型驱动、不做全局名字猜测；首字母大写才按变体解析（小写与 `_` 开头仍是绑定）；被匹配值不是枚举或变体不存在报 `LX0209`；构造位置仍要求全名 |
| v0.58 | 补 §4.3/§6.8/§11.1：`Copy` 成为内建约束（Copy/Share 类型：整数/浮点/`bool`/`char`/`str`/切片/不可变借用/元素可复制的数组与元组/`copy struct|enum`；泛型参数须显式 `T: Copy`，未声明按 Move）；`core/vec.lx` 新增关联构造器 `Vec::filled(n, x)`（长度 + 初值，要求 `T: Copy`，不满足报 LX0249）与 `Vec::from_fn(n, f)`（长度 + 下标闭包 `fn mut(usize): T`，元素不必 Copy、`n == 0` 不调用闭包）；泛型关联函数支持内建容器目标（`Vec__T__name` 单态化）与无标注闭包字面量推断目标类型实参 |

| v0.57 | 补 §7.1 的行内豁免：丢弃 `Result`/`Option` 的语句同一行末尾可写 `// ok-to-drop: <原因>` 压掉 `W0121`，原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值；判据文件零容忍（`W0124`）、原因非法报 `W0123`、`no-channel` 缺上报调用报 `W0126`、单文件豁免超 3 处报 `W0125` |
| v0.56 | 新增 `errdefer`（错误路径设计稿 §5）：仅在 `?` 早退与 `panic` 展开时执行的清理，正常块尾 / `return` / `break` / `continue` 不执行；同层先 `defer` 再 `errdefer`、各段逆序；`?` 早退先构造错误值（托管值挂 GC 根）再清理；`errdefer` 成为关键字，顶层报 `LX0307`，返回类型非 `Result`/`Option` 且块内无 `?` 告警 `W0122`（§6.10、§7.2） |
| v0.55 | 补 §8.4：`Map<K, V>` 支持下标读 `m[k]`——下标是键（类型 K），取出来的是值（类型 V，按值拷出，与 `Vec` 下标同口径）；键不存在时 panic（panic 通道，消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203 |
| v0.54 | §7.1 支持 `let _ = expr` 显式丢弃（右侧照常求值、`_` 不绑定不进借用表），并对语句位置裸丢弃 `Result`/`Option` 报 `W0121`：只盯调用形状 `f()`/`x.f()`/`f().await`，只告警不阻断 |
| v0.53 | 新增 §6.20 `expr or { … }` 就地兜底：后缀关键字、绑住前置整个表达式；`Result` 的兜底块隐式绑定 `e: E`，`Option` 不绑定；左侧不是 `Result`/`Option` 报 LX0308，兜底块类型不符按 `match` 分支口径报 LX0211；`or` 因此成为关键字 |
| v0.52 | `for` 循环头支持双绑定 `for i, v in xs`：第一个模式是下标（`usize`），第二个是元素（可解构元组）；范围只产生一个值，不接受双绑定，报 LX0241（§6.14 第 5 条） |

---

# 目录

1. 范围与约束
2. 词法
3. 语法
4. 类型系统
5. 所有权与借用
6. 闭包
7. 语句
8. 表达式
9. 模式匹配
10. 模块与可见性
11. 内建项
12. 数值与运算语义
13. 错误处理
14. 编译流程与入口
15. 与 DESIGN.md 的对应
16. 已确认决议

---

# 1. 范围与约束

本文冻结 v0 的**语法**与**类型系统**，供 Parser、类型检查器与 C 后端使用。不包含标准库细节、GC 实现与代码生成（见 `DESIGN.md`）。

必须服从的既有决议：

| 来源 | 约束 |
|---|---|
| DESIGN §2.2 | 返回类型统一用 `:`，不用 `->` |
| DESIGN §3.1 | 捕获全自动，无捕获列表、无 `move`/`ref` 关键字 |
| DESIGN §4.1 | 逃逸自动提升，提升为移动（Patch-01 P1-03） |
| DESIGN §5.1 | 普通函数与闭包统一 `fn(...)` 类型 |
| DESIGN §24.1 | 可变闭包唯一句柄，不可复制 |
| DESIGN §24.2 | 函数类型两态：`fn(...)` / `fn mut(...)` |
| DESIGN §24.9 | 嵌套返回隐式线性移交 |
| DESIGN §13 | 托管对象由精确非移动 Mark-Sweep 回收，无手动 GC |

设计取向：语法保持少而正交，语义可静态判定；不引入异常、不引入析构函数、不引入用户可见生命周期标注。

# 2. 词法

## 2.1 源文件

- 扩展名 `.lx`，UTF-8 编码。
- 行注释 `//` 到行尾；块注释 `/* ... */` 可嵌套。
- 空白与注释不作为记号。

## 2.2 标识符与命名约定

- 标识符：`[A-Za-z_][A-Za-z0-9_]*`，ASCII 限定。
- 约定（编译器不强制）：值与小写 `snake_case`；类型 `PascalCase`；常量 `SCREAMING_SNAKE`。
- 预置原始类型（`i32`、`f64`、`bool`、`char`、`str`）沿用内建类型的全小写写法；预置泛型容器（`Vec`、`Range`）与用户类型同一风格，用 `PascalCase`；可选值写 `T?`，可恢复错误写 `T raise E`。

## 2.3 关键字

```text
let   mut    fn     struct  enum    impl    trait   copy
mod   use    pub    const   defer   return  if      else
errdefer
match while  loop   for     in      break   continue
true  false  self   as      or      catch
```

保留字（v0 不可作为标识符使用，也不产生语法）：`dyn`、`move`、`ref`、`where`、`async`、`await`、`unsafe`。
`type` 是上下文关键字（只在项位置声明函数类型别名时生效，见 §3.1），不是保留字，仍可作标识符。

## 2.4 字面量

| 形式 | 示例 | 类型 |
|---|---|---|
| 十进制整数 | `42`、`1_000` | 默认 `i32`，可由上下文或后缀确定 |
| 十六/八/二进制 | `0xFF`、`0o17`、`0b1010` | 同上 |
| 整数后缀 | `42i64`、`7u8`、`9usize` | 指定类型 |
| 浮点 | `1.0`、`1e9`、`1.5f32` | 无后缀默认 `f64`；后缀 `f32`/`f64` 指定类型；期望 `f32` 处无后缀字面量取 `f32` |
| 布尔 | `true`、`false` | `bool` |
| 字符 | `'a'`、`'\n'`、`'\u{1F600}'` | `char` |
| 字符串 | `"hello"`、`"a\nb"` | `str` |
| 模板字符串 | `` `hello ${name}` `` | `str`，支持 `${expr}` 插值与跨行 |
| dedent 模板 | `d\`...\`` | `str`，parser 阶段去缩进，支持 `${expr}` |
| 正则 | `/\d+/`、`/[a-z]+/gi` | `core::regex::Regex`（预置类型 `Regex`）；标志 `i`/`m`/`s`/`g`，见 §6.25 |

普通字符串转义：`\n`、`\r`、`\t`、`\\`、`\"`、`\'`、`\0`、`\u{...}`。反引号模板字符串保留原始文本，支持 `${expr}` 插值，`\`` / `\${` 可转义反引号和插值起始符；`d` 前缀模板在 parser 阶段做编译期 dedent，插值表达式结果不参与缩进删除。模板插值在语法层展开为 `str + to_string(expr)`。

## 2.5 记号与分隔

- 运算符与标点：`+ - * / % == != < <= > >= && || ! & = += -= *= /= . :: , : ; ( ) [ ] { } => .. ..= << >> | ^ ?`
- 语句以换行分隔；`;` 可选，含义与换行相同。
- 行尾若处于未闭合的括号或未完成的中缀表达式，允许续行。
- 类型上下文中连续的两个 `>`（如 `Vec<Vec<i32>>`）按两个独立记号解析。

# 3. 语法

约定：`{ x }` 表示重复零次或多次，`[ x ]` 表示可选，`|` 表示选择。

## 3.1 程序与项

```ebnf
program      = { item } ;

item         = mod_decl | use_decl | fn_decl | struct_decl
             | enum_decl | trait_decl | impl_block
             | const_decl | global_let | type_alias ;

mod_decl     = "pub"? "mod" ident ( ";" | "{" { item } "}" ) ;
use_decl     = "use" path [ "as" ident ] [ ";" ] ;
fn_decl      = "pub"? "fn" ident [ generic_params ] "(" [ params ] ")" [ ":" type ] block ;
params       = param { "," param } ;
param        = self_param | [ "mut" ] ident ":" type ;
self_param   = [ "&" [ "mut" ] ] "self" ;

pub_vis      = "pub" [ "(" "all" ")" ] ;   // `pub(all)` 只能用在 struct / enum 前

struct_decl  = pub_vis? [ "copy" ] "struct" ident [ generic_params ]
               ( "{" [ fields ] "}" | "(" types ")" ) ;
fields       = field { "," field } ;
field        = "pub"? ident ":" type ;

enum_decl    = pub_vis? [ "copy" ] "enum" ident [ generic_params ] "{" variants "}" ;
variants     = variant { "," variant } ;
variant      = ident [ "(" types ")" | "{" fields "}" ] ;

trait_decl   = "pub"? "trait" ident [ ":" path { "+" path } ] "{" { trait_method | trait_assoc } "}" ;
trait_method = "fn" ident "(" [ params ] ")" [ ":" type ] ( block | ";" ) ;
trait_assoc  = "type" ident [ ":" bound { "+" bound } ] [ "=" type ] ";" ;

impl_block   = "impl" type [ "for" type ] "{" { fn_decl | assoc_binding } "}" ;
assoc_binding = "type" ident "=" type ";" ;

const_decl   = "pub"? "const" ident ":" type "=" expr [ ";" ] ;
global_let   = "pub"? "let" "mut"? ident [ ":" type ] "=" expr [ ";" ] ;
type_alias   = "pub"? "type" ident "=" type [ ";" ] ;   // RHS 目前必须是函数类型 `fn(...)`

generic_params = "<" generic_param { "," generic_param } ">" ;
generic_param  = ident [ ":" bound { "+" bound } ] ;
bound          = path ;
```

约束：`global_let` 只能出现在模块顶层；`mut` 在顶层表示线程受限的全局可变量（DESIGN §24.5）。
`pub(all)` 是解析期糖：把 `struct` 全部字段（含元组结构体位置字段）/ `enum` 全部变体的具名字段标成 `pub`，
等价于逐字段写 `pub`，不新增 AST 形态；它只能出现在 `struct` / `enum` 前，其它项或 `pub(crate)` 等其它括号形态报 `LX0297`。

`type` 别名开放两类**纯书写别名**（RHS 必须是 `fn(...)` 或类型路径，否则 `LX0298`；引用、切片等不成别名目标）：
- **函数类型别名**（`type Cb = fn(i32): bool`，无泛型）：解析期/语义期在类型位置直接按等价的函数类型处理。
- **泛型名义类型别名**（`type Text[T] = Widget[T]`，RHS 是带同名参数的目标路径；非泛型别名也可指向
  全实例化路径 `type Numbers = Vec<i32>`）：调用点把实参替换进目标类型（`Text<str>` 的目标是
  `Widget<str>`），别名名**不进方法表**——方法登记键是（所有者, 名），别名若参与登记会与目标撞车
  （MoonUI 的坑），所以 `impl Text` 报 `LX0251`（写目标类型）、`Text::new` 直接构造报 `LX0381`（写
  `Widget`）；调用侧的限定符同样被擦除，别名只用于类型位置。

两类都不接受类型实参给函数别名（`LX0238`）、不能作为 `impl` 目标（`LX0251`），循环引用报 `LX0299`。
别名可标 `pub` 跨模块引用（未标 `pub` 跨模块访问报 `LX0277`），与 `struct`/`enum` 同名报 `LX0231`。
`type` 是上下文关键字（不在词法关键字表里：只在项位置、后跟标识符时解析成别名声明），
仍可作为普通标识符（如 `let type = …`）。

`#[derive(Eq, Ord, Display, Hash, Json, Hot)]` 写在 `struct` / `enum` 声明前（可叠多行、可与 `pub`/`copy` 混用），
解析出口（`lower_struct_methods` 之后）展开成等价的合成 `impl`，后续语义/代码生成按普通 `impl` 处理：
`Display` 生成 `fn to_string(&self): str`，`Eq` 生成 `fn eq(&self, other: &T): bool`，`Ord` 生成空体 `impl Ord for T {}`
（比较函数由代码生成按字段声明顺序产出），`Hash` 生成 `fn hash(&self, seed: u64): u64`
（字段按声明顺序**链式混合**：`self.y.hash(self.x.hash(seed))`——链式而非异或，异或会把两个相等的字段抵消；
枚举额外把变体序号混进 seed，保证不同变体的 seed 不同）。`Eq` 与 `Hash` 支持泛型 `struct` / `enum` 和元组结构体：
派生 impl 的泛型参数自动并入 `T: Eq` / `T: Hash` 界限，字段类型为 `Ty::Param` 时允许派生，泛型 impl 的
参数界限在判定具体实例（如 `Pair<X>`）是否满足 trait 时按目标实参逐条核验（`Pair<f32>` 不算实现 `Eq`）。
`Display` / `Ord` / `Json` / `Hot` 仍只支持**非泛型、具名字段**的 `struct` / `enum`（泛型或元组结构体报 `LX0311`），
`Ord` 只支持 `struct`（enum 报 `LX0249`）。默认 `Display` 格式：具名 struct 为 `Name { f: v, ... }`（零字段为 `Name`），
枚举为 `E::V`、`E::V(a, b)`、`E::V { f: v }`（零字段变体不带括号）。`Eq` 逐字段/逐变体比较，字段限标量
（整数/浮点/`bool`/`char`/`str`）或已实现 `Eq`/`Ord` 的具名类型，其它类型（数组/元组/引用/`Vec` 等）报 `LX0244`；
`Hash` 的字段限标量或已实现 `Hash` 的具名类型，其它类型报 `LX0315`；`Json` 支持 bool/整数/浮点/`str`/`Json`/`Option`/`Vec` 及已派生 `Json` 的具名类型；`Hot` 生成 `lx::hot` 快照编解码方法（详见 §6.23）。
未知/重复/空列表/缺括号的 derive 报 `LX0310`；`#[derive(...)]` 只能用在 `struct`/`enum` 前，其它位置报 `LX0281`。
合成 `impl` 不进入 `lx doc` 输出；与手写方法同名冲突按重复定义 `LX0231`。

`#[export(symbol = "...")]` 写在顶层函数前，把 lx 函数导出为精确的 C ABI 符号（共享库热模块等宿主入口使用；
代码生成在函数定义后补一个同 TU 的薄包装，配合 `-fvisibility=hidden` 只暴露导出符号）。只能用于非 `extern`、非泛型、
无 `raise` 效应的顶层函数；形参/返回值限 `bool`/`char`/整数/浮点/`Ptr<T>` 与指向它们的引用，其它类型报 `LX0320`。
`symbol` 必须是合法 C 标识符；若与 lx 函数生成的 C 符号 `lx_<函数名>` 同名，编译期报 `LX0320` 要求改名。

## 3.2 语句

```ebnf
block        = "{" { stmt } "}" ;
stmt         = let_stmt | defer_stmt | errdefer_stmt | assign_stmt | return_stmt
             | break_stmt | continue_stmt | loop_stmt | expr_stmt ;

let_stmt     = "let" [ "mut" ] pattern [ ":" type ] "=" expr [ ";" ] ;
defer_stmt   = "defer" expr [ ";" ] ;
errdefer_stmt= "errdefer" expr [ ";" ] ;
assign_stmt  = place ( "=" | "+=" | "-=" | "*=" | "/=" ) expr [ ";" ] ;
return_stmt  = "return" [ expr ] [ ";" ] ;
break_stmt   = "break" [ ";" ] ;
continue_stmt= "continue" [ ";" ] ;
loop_stmt    = while_stmt | loop_while | for_stmt ;
while_stmt   = "while" expr block ;
loop_while   = "loop" block ;
for_stmt     = "for" [ pattern "," ] pattern "in" expr block ;
expr_stmt    = expr [ ";" ] ;

place        = path { "." ident | "[" expr "]" } ;
```

`let` 必须带初始化表达式；v0 不提供延迟初始化。

## 3.3 表达式

```ebnf
expr          = catch_expr ;
catch_expr    = fallback_expr { "catch" [ "(" IDENT ")" ] block } ;  // panic 边界（§6.21）
fallback_expr = range_expr { "or" block } ;   // 就地兜底（§6.20）
range_expr   = or_expr [ ( ".." | "..=" ) or_expr ] ;
or_expr      = and_expr { "||" and_expr } ;
and_expr     = cmp_expr { "&&" cmp_expr } ;
cmp_expr     = bitor_expr [ cmp_op bitor_expr ] ;
cmp_op       = "==" | "!=" | "<" | "<=" | ">" | ">=" ;
bitor_expr   = bitxor_expr { "|" bitxor_expr } ;
bitxor_expr  = bitand_expr { "^" bitand_expr } ;
bitand_expr  = shift_expr { "&" shift_expr } ;
shift_expr   = add_expr { ( "<<" | ">>" ) add_expr } ;
add_expr     = mul_expr { ( "+" | "-" ) mul_expr } ;
mul_expr     = cast_expr { ( "*" | "/" | "%" ) cast_expr } ;
cast_expr    = unary_expr { "as" type } ;
unary_expr   = ( "-" | "!" | "&" [ "mut" ] | "*" ) unary_expr | postfix_expr ;
postfix_expr = primary { call | index | field | "?" } ;

call         = "(" [ args ] ")" ;
args         = expr { "," expr } ;
index        = "[" [ or_expr ] [ ( ".." | "..=" ) [ or_expr ] ] "]" ;
field        = "." ident ;

primary      = literal | path | self_expr | paren_or_tuple | array_lit
             | if_expr | match_expr | block | closure | struct_lit ;

self_expr    = "self" ;
paren_or_tuple = "(" ")" | "(" expr ")" | "(" expr "," [ exprs ] ")" ;
array_lit    = "[" [ exprs ] "]" | "[" expr ";" expr "]" ;
exprs        = expr { "," expr } [ "," ] ;

if_expr      = "if" expr_no_struct block [ "else" ( if_expr | block ) ] ;
match_expr   = "match" expr_no_struct "{" { match_arm } "}" ;
match_arm    = pattern [ "if" expr ] "=>" expr [ "," ] ;

closure      = "(" [ params ] ")" [ ":" type ] "=>" ( expr | block )
             | "fn" "(" [ params ] ")" [ ":" type ] block ;

struct_lit   = path "{" [ struct_fields ] [ ".." expr ] "}" ;
struct_fields= struct_field { "," struct_field } [ "," ] ;
struct_field = ident [ ":" expr ] ;      // 省略时取同名变量
```

约束：`if`/`while`/`match` 的条件位置使用 `expr_no_struct`，禁止裸结构体字面量（需加括号），避免与块混淆。

结构体字面量支持**函数式更新**：`T { size: 20, ..base }`。`..base` 必须写在字段列表末尾（`..` 之后不得再出现字段，否则 `LX1001`），作用是把 `base` 中**未被显式给出的字段**逐个搬出来。口径：

1. 搬移语义与字段级移动检查一致——`base` 是 Move 类型时整体被部分移动，之后不能再整体使用（`LX0201`）；`base` 是 Copy/Share 类型时等价于复制，`base` 仍可用。
2. `base` 的类型必须就是 `T`，否则报 `LX0222`。
3. 泛型结构体的实参由 `base` 定死（`Pair<i32> { a: 9, ..p }` 的 `T` 取自 `p`）。
4. 有 `..base` 时不再要求写全字段（`LX0212` 缺字段检查豁免）；全字段都显式给出也合法，`base` 仍须给出。
5. 枚举变体（`E::V { .. }`）不支持，报 `LX0226`：枚举类型不带变体信息，编译器无法静态保证 `base` 与目标同变体。

## 3.4 类型

```ebnf
type         = type_core [ "?" ] ;   // `T?` 是可选值类型（解析期归一为内部 `Option<T>`；用户代码不再写 `Option<T>`）
type_core    = primitive
             | path_type
             | "&" [ "mut" ] type
             | "[" type ";" expr "]"
             | "[" type "]"
             | "(" [ type { "," type } [ "," ] ] ")"
             | "fn" [ "mut" ] "(" [ types ] ")" [ ":" type ]
             | "dyn" path ;              // 保留，v0 不支持

primitive    = "i8" | "i16" | "i32" | "i64"
             | "u8" | "u16" | "u32" | "u64"
             | "isize" | "usize" | "f32" | "f64"
             | "bool" | "char" | "str" | "!" ;

path_type    = ident { "::" ident } [ generic_args ] ;
generic_args = "<" type { "," type } ">" ;
types        = type { "," type } ;
```

`T?` 与 `T?` 完全等价，只在解析阶段展开成同一个 `T?` 类型节点（不新增类型变体）：`str?`、`Vec<i32>?`、`(i32, str)?`、`Vec<i32?>` 均合法；`?` 贴紧左侧最近的类型，所以 `&str?` 是 `&str?`（可选借用写 `(&str)?`）、`fn(): i32?` 是返回 `i32?` 的函数（可选函数写 `(fn(): i32)?`）；连续 `??` 不允许，写 `(T?)?`。类型位置之外，表达式里的 `?` 传播仍只能用于返回 `T?` 的函数体；可恢复错误用自动上抛或 `or`，不再有 `Result` 的 `?`。

# 4. 类型系统

## 4.1 类型总表与复制类别

每个类型必属以下四类之一：

| 类别 | 含义 | 赋值/传参 | 可复制 |
|---|---|---|---|
| **Copy** | 位级值 | 复制 | 是 |
| **Share** | 不可变托管句柄 | 复制句柄 | 是 |
| **Move** | 值语义但不可复制 | 移动，源失效 | 否 |
| **Unique** | 唯一托管句柄 | 移动，源失效 | 否 |

| 类型 | 类别 | 说明 |
|---|---|---|
| `i8`–`i64`、`u8`–`u64`、`isize`、`usize` | Copy | 定宽整数；`usize` 为指针宽度无符号（当前目标平台落 `uint64_t`，打印/比较/混算按无符号），`isize` 为同宽有符号（落 `int64_t`） |
| `f32`、`f64` | Copy | IEEE-754 浮点：`f32` 是 4 字节单精度（C `float`），`f64` 是 8 字节双精度（C `double`）；两者不隐式互转或混算（`LX0211`），用 `as` 显式转换 |
| `bool` | Copy | |
| `char` | Copy | 32 位 Unicode 标量值（C 侧 `uint32_t`）。`char as u32` 就是码点本身，`u8 as char` 是 U+0000..=U+00FF 的无损升；反向 `char as u8` 会截掉高位码点，报 `LX0235` |
| `()` | Copy | 单位类型；**能绑不能传**——可作 `let` 绑定、返回值、类型标注（`let v: () = u`、`fn f(): () { }`），不能作函数实参或结构体字段（C 后端表达不了 void 参数/字段，报 `LX0211`） |
| `!` | — | 无值；可协变到任意类型 |
| `&T` | Copy | 共享借用，句柄可复制 |
| `&mut T` | Unique | 独占借用，只可移动 |
| `[T; N]` | 由 `T` 决定 | `T` 为 Copy/Share 则 Copy，否则 Move；内联存储。`N` 必须是编译期整数（字面量、顶层 `const` 及其算术/位运算/整数 `as`），且 > 0。是**值**：可作返回值、整体赋值，以及 `if`/`match`/块/`loop` 的值、元组元素、结构体字段；整体赋值按类别复制或移动（C 后端以包装 `struct` 按值返回、`memcpy` 拷贝，对外语义不变）。`extern fn` 不能返回数组（`LX0321`） |
| `[T]` | — | 无独立值，仅以 `&[T]` / `&mut [T]` 形态出现 |
| `(T1, ..., Tn)` | 由元素决定 | 全 Copy/Share 则 Copy，否则 Move |
| `struct` / `enum`（无 `copy`） | Move | 整体移动 |
| `copy struct` / `copy enum` | Copy | 要求所有字段为 Copy 或 Share |
| `str` | Share | 不可变 UTF-8 字符串，运行时表示为 `lx_str`（`data` + 字节长度），自由复制；拼接分配新缓冲 |
| `Vec<T>` | Unique | 可增长数组，GC 托管，唯一句柄 |
| `RawBuf<T>` | Unique | 无托管连续缓冲（设计稿阶段 B）：C 布局 `{ T *data; int64_t len; int64_t cap; }`，64 字节对齐的 malloc/free 内存，不经 GC、不被扫描或搬动、无 GC 头。`T` 限标量 Copy（整数族/`f32`/`f64`/`bool`/`char`，否则 `LX0390`）；必须恰好一个类型实参（`LX0392`）；不可进 `Vec`/`Map`/`Set`/`Box`/迭代器、不可闭包捕获、不可进 `unsafe share` 类型（`LX0391`）；按 Unique 参与 Copy 判定；作用域退出确定性释放，`free()` 幂等；FFI 阶段 C：`#[ffi(borrow)]` 形参展开为 `(T *data, int64_t len)`（不移动、不 `lx_gc_keep`），`&[T]`/`&mut [T]` 切片借用可用，返回 `RawBuf<T>`/非 `borrow` 等 FFI 越界用法报 `LX0393` |
| `Box<T>` | Unique | 拥有式堆盒：`Box::new(x)` 构造具体 `Box<T>`（`T` 须为具体拥有值，`Box<dyn Trait>` 归一为拥有式 trait object）；具体 `Box<T>` 支持 `*b` 复制读/非 Copy 移出、`*b =` 赋值、`b.field` 自动解引用读写/部分移动、`b.method()` 自动解引用、`&*b`/`&mut *b` 与 `&Box<T>`/`&mut Box<T>` 形参，可用于递归结构；`Box<dyn Trait>` 只走 trait object 方法分派，不支持字段访问或普通 `*b` |
| `fn(T1, ...): R` | Copy | 函数指针 + NULL 环境 |
| `fn mut(T1, ...): R` | Unique | 函数指针 + 捕获环境所有权 |

规则：

1. `copy` 必须显式声明（DESIGN §24.3 的“提升即移动”要求默认 Move，避免隐式大对象复制）。
2. `Share` 与 `Copy` 在移动语义上表现一致（都可自由复制），区别只在存储位置；`Share` 句柄的复制不改变对象身份。
3. `Unique` 句柄不可复制，只能移动或以 `&mut` 借出（DESIGN §24.1）。`&mut` 本身也是 Unique。
4. struct/enum 的字段类型决定其可用性：`copy` 声明与实际字段不符时报错。
5. 整数的落地宽度：`i8`/`i16`/`u8`/`u16` 在 C 侧就是 `int8_t`/`int16_t`/`uint8_t`/`uint16_t`，`u64` 是 `uint64_t`（真宽度），`isize`/`usize` 落 `int64_t`。同类型算术按 2^N 回绕、不 panic；到窄整数的 `as` 是**截断**（以掩码实现，不依赖 C 的实现定义行为）；`println` 按符号正确打印（`u64` 按无符号）。字面量超出目标范围在语义阶段报 `LX0304`。窄整数与 `u64` 上的 `impl` 已放开：`self` 按真宽度传（如 `uint8_t v_self`、`uint64_t v_self`），返回值也留在本类型。`isize`/`usize` 在 `CTy` 里是独立逻辑变体（C 侧仍与 `i64` 同为 `int64_t`），`impl` 同样放开：`impl isize` / `impl usize` 各登记各的表键，同名方法互不串台；`usize` 暂仍按有符号口径使用（真无符号是另一条目）。

## 4.2 函数类型与闭包类型

```lx
fn(i32, i32): i32        // 普通函数、无捕获闭包、只读捕获闭包
fn mut(i32, i32): i32    // 含可变捕获的闭包
```

判定规则（DESIGN §24.2）：

1. 捕获集合含可变捕获（含传递捕获）即带 `mut`。
2. 无捕获闭包退化为普通函数（DESIGN §10），类型永远不带 `mut`。
3. 两态之间无隐式转换，任一方向都不行。
4. `fn` 可自由复制；`fn mut` 只可移动，或以 `&mut` 借出（写 `&mut fn mut(...)`）。
5. 抽象类型里不出现 `Fn`/`FnMut`/`FnOnce`，只有 `fn(...)` 一个名字加一个标记位。

## 4.3 泛型与 trait

```lx no-run
// 伪代码：`{ ... }` 是省略号占位，不是可编译代码

fn map<T, U>(f: fn(T): U, xs: &[T]): Vec<U> { ... }

trait Display {
    fn to_str(self): str
}

impl Display for i32 {
    fn to_str(self): str { ... }
}
```

规则：

1. 泛型采用**单态化**：每个实参组合生成一份代码，无运行时泛型信息。
2. 约束写作 `T: Display + Eq`；约束只用于静态分派，不产生 `dyn`。
3. 方法解析：先固有 `impl Type`，再 trait `impl`；同名冲突报错，需显式限定 `Type::method`。
4. `dyn Trait` 保留字，v0 不支持 trait object。
5. 内建 trait：`Display`（供 `print` 使用）、`Eq`（供 `==` 使用）、`Ord`（供大小比较使用）、`IntoIterator`（供 `for` 使用）、`Copy`（元素可复制，供 `Vec::filled` 这类需要复制元素的泛型接口使用）。

**v0 实现口径（已落地）**

1. `impl Trait for Type` 的 trait 名必须已在程序里用 `trait` 声明，或是上面几个内建 trait；否则报 `LX0249`。
2. 泛型函数在调用点做单态推断：把参数类型模式与实参类型对齐推出 `T` 的实际类型；推不出时保留 `T`，不要求显式 turbofish。
3. 推断结果逐个检查声明的约束 `T: A + B`，不满足报 `LX0249`；函数体内部对 `T` 的 `print`/`==` 只按声明过的约束放行。
4. 内建规则：`Display` = 整数/浮点/`bool`/`char`/`str` + 有 `impl Display` 的类型；`Eq` = 整数/`bool`/`char`/`str`/引用/数组/元组 + 有 `impl Eq` 的类型（浮点不算 `Eq`，但可直接 `==`，见 §12.6）；`Ord` = 整数/浮点/`bool`/`char`/`str` + 有 `impl Ord` 的类型；`IntoIterator` = 数组/切片/`Vec<T>`/`Range` + 有 `impl IntoIterator` 的类型；`Copy` = `Copy`/`Share` 两类类型（整数/浮点/`bool`/`char`/`str`/切片/不可变借用/元素可复制的数组与元组/`copy struct|enum`），泛型参数必须在约束里显式写 `: Copy` 才算。
5. `impl Trait for Type` 必须完整且签名一致（用户声明的 trait；内建 `Display`/`Eq`/`Ord`/`Hash` 沿用各自专门检查；内建 `IntoIterator` 具备协议 `type Item; fn into_iter(&self): Iter<Self::Item>`，走同一套完整性/签名校验）：
   - trait 声明的方法在 impl 里缺省且没有默认体 → 报 `LX0256`；
   - impl 方法签名与 trait 声明不一致 → 报 `LX0257`：接收者（`self`/`&self`/`&mut self`/无接收者）、参数个数、参数类型、命名标记 `~`、返回类型都要一致；impl 为 trait 方法额外加自身类型参数或 `async` / `blocking` 标记同样算不一致；
   - impl 出现 trait 未声明的方法 → 报 `LX0258`；
   - 带默认体的 trait 方法可以省略（回落默认体），显式覆盖时仍按上述规则校验签名；
   - 签名里的 `Self::Item` 先按本 impl 的关联类型绑定回落成具体类型再比较（因此 `Self::Item` 与等价的 `i32` 写法视为一致）；泛型 impl 的关联类型绑到类型参数 `T` 时同样按回落后的类型比较；参数名可不同，`~` 命名标记必须一致。
6. trait 方法可带默认体 `fn m(&self): T { … }`；`impl` 缺省该方法时调用回落到默认体，`impl` 主动覆盖同名方法则用实现体；默认体内部的 `self.other()` 沿「impl 实现 → 其他默认方法」回落链解析。泛型 / 带类型实参的 impl 目标（`impl<T> Trait for W<T>`、`impl Trait for W<i32>`）同样回落：未提供的默认体登记进泛型方法表，随调用点单态化发射。
7. trait 可声明关联类型 `type Item;`，可带默认绑定 `type Item = T;`，也可带界限 `type Item: Copy`；`impl` 用 `type Item = T;` 给出具体绑定。方法签名、体内标注与 trait 默认方法体里的 `Self::Item` 按本 impl 的绑定回落成具体类型。impl 省略带默认绑定的关联类型时回落默认类型；漏绑无默认的关联类型报 `LX0253`，绑定了 trait 上不存在的关联类型报 `LX0254`。关联类型可声明界限 `: Copy` / `: Display` / `: Eq` / `: Ord` / `: Hash` / `: IntoIterator` 或已声明的用户 trait（多个界限用 `+` 连接；未知界限名报 `LX0249`）。impl 显式绑定与回落默认绑定的类型都必须满足声明的每个界限，不满足报 `LX0255`；判定按 `satisfies` 口径：内建类型按各自规则、具名类型需实现对应 trait（或 `#[derive]`）、泛型 impl 绑到类型参数 `T` 时按 `T` 在 impl 头上声明的约束判定。校验在全部签名登记后统一进行，`impl Display for P` 等实现写在关联类型 impl 之后也能通过。泛型 impl 块（`impl<T> … for W<T>`）可把关联类型绑到类型参数 `T`，单态化后落成对应实参。
8. trait 支持继承：`trait B: A { … }` 单继承，`trait D: A + B + C { … }` 多重继承（父 trait 去重，钻石继承的公共祖先只算一次；父 trait 可在同模块中声明在子 trait 之后）。父 trait 未定义报 `LX0249`；继承关系成环报 `LX0259`（环内每个 trait 各报一次）。实现 `impl B for T` 时必须同时实现 `B` 的每个直接父 trait（传递父 trait 由其父 impl 覆盖），缺少任一父 impl 报 `LX0261`；父 trait 的 impl 写在子 impl 之后仍可通过。子 trait 继承父 trait 的关联类型绑定（`Self::Item` 等）与约束：`T: B` 在 `B` 继承 `A` 时也满足 `A` 约束；子 trait 默认方法可以调用父 trait 方法。`dyn Trait` 见第 10 条；同一泛型结构体的两个具体实例化（`impl Pair<i32>` 与 `impl Pair<f64>`）当前共用同一 impl 方法键、会报重复定义（既有泛型目标注册键限制，与关联类型无关）。
9. 泛型约束上的方法解析与关联类型投影：在 `fn f<T: A>(x: &T)` 体内可以写 `x.m(...)`，方法从 `T` 的约束（含继承的父 trait）里静态查找，默认方法按回落链可用；`T` 没有约束或约束未声明该方法报 `LX0246`，多个约束都声明同名方法报 `LX0262`（当前无 UFCS 消歧语法，需拆分约束或改名）。`T::Item` 在类型位置表示关联类型投影，trait 方法签名里的 `Self::Item` 在泛型约束上下文中等价于 `T::Item`；泛型参数没有该关联类型报 `LX0254`，多个约束都声明同名关联类型报 `LX0262`。投影在调用点把 `T` 替换为具体类型后按该类型的 trait impl 绑定解析（含泛型 impl 的目标参数代入与嵌套投影，如 `impl<T: A> B for W<T> { type Out = T::Item }`）；泛型函数体内 `T::Item` 只与同一投影兼容，不能把具体类型（如字面量 `5`）当作 `T::Item` 传入。代码生成在单态化时按 `(类型参数, 关联类型)` 解析投影，覆盖具体目标、内建 `Vec`/`Map` 目标与泛型 struct 目标的 trait impl。

10. `dyn Trait` 运行时多态（借用胖指针；第二批）：支持借用胖指针 `&dyn Trait` / `&mut dyn Trait` 与拥有式 trait object `dyn Trait` / `Box<dyn Trait>`（同一类型）作为参数、变量、结构体字段与返回值。trait 可为用户 trait，或内建 trait object `Display`/`Eq`/`Hash`/`Ord`/`IntoIterator`（`Display` 可用 `to_string()`/`println`/插值，`Hash` 用 `hash(seed)`，`Eq` 用 `eq(other: &dyn Eq)`，跨具体类型返回 `false`；`Ord` 用 `cmp(other: &dyn Ord): Ordering`，同一具体类型按三态比较，跨具体类型运行时 panic；`&dyn Eq` 支持 `==`/`!=`，`&dyn Ord` 支持 `<`/`<=`/`>`/`>=`（`Ord` 不蕴含 `Eq`，`==`/`!=` 仍须走 `&dyn Eq`），继承 `Eq`/`Ord` 的用户 trait object 通过向上强转使用同名方法与操作符；`IntoIterator` 内建协议为 `type Item; fn into_iter(&self): Iter<Self::Item>`，`&dyn IntoIterator<Item = T>` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>` 调用 `into_iter()` 返回 `Iter<T>`，`for x in dyn` 经 vtable 取句柄后迭代，`&Vec<T>`/`&[T; N]`/`&[T]`/`&Iter<T>`/用户类型 `&T` 均可强转，`Item` 对内建容器解析为元素类型，用户 `impl IntoIterator` 支持 `for x in f`/`for x in &f`；其余内建 trait 仍报 `LX0263`）。trait 必须对象安全：所有方法接收者必须是 `&self` 或 `&mut self`、参数与返回类型不能出现裸 `Self`（已知关联类型 `Self::Assoc` 允许）、父 trait 也必须对象安全，不满足报 `LX0264`。支持关联类型绑定语法 `&dyn Trait<Assoc = Ty, ...>` / `&mut dyn Trait<...>`：必需绑定缺失报 `LX0253`，未知关联类型或给内建 trait 绑定报 `LX0254`，重复绑定报 `LX0264`，绑定类型不满足关联类型界限报 `LX0255`；默认绑定可省略并自动补齐，绑定按关联类型名规范化排序。`&T`/`&mut T` 可强转 `&dyn Trait<...>`（T 须实现 Trait 且 impl 关联类型绑定与目标绑定一致，否则报 `LX0211`），`&mut T` 可强转 `&mut dyn Trait<...>`，共享胖指针不能强转 `&mut dyn Trait`；`&dyn Child<...>` / `&mut dyn Child<...>` 可向上强转为祖先 `&dyn Parent<...>` / `&mut dyn Parent<...>`（绑定按祖先关联类型投影）。对象方法调用按 trait 及其父 trait 查签名（多个 trait 同名方法报 `LX0262`，找不到报 `LX0246`），`&mut self` 方法只能通过 `&mut dyn Trait` 调用（否则报 `LX0204`）；方法签名中的 `Self::Assoc` 按对象绑定解析。代码生成用 `lx_dyn_<key>`（`{ void *data; const lx_vtable_<key> *vt; }`）胖指针与 `lx_vtable_<key>` 方法表，`key` 无绑定时为 trait 名、有绑定时为 `Trait__Assoc_Type`（绑定按名排序）；子 trait vtable 头部带投影绑定的祖先 vtable 指针，具体类型 vtable 为静态实例 + 薄 shim，泛型 impl 目标按单态化具体类型生成 vtable。 拥有式 trait object 与 `Box<T>`（v0.98）：`Box<T>` 是拥有式堆盒，`Box::new(x)` 返回 `Box<T>`（`T` 须为具体拥有值，拒绝嵌套 `Box`、`dyn`、引用、切片、数组、函数，否则报 `LX0211`；参数个数错误报 `LX0210`），`Box<dyn Trait>` 在类型降级时归一化为与裸 `dyn Trait` 相同的拥有式类型；具体值 `T`（`T: Trait`）与 `Box<T>` 可隐式装箱为拥有式 `dyn Trait`（`Box<T>` 复用盒指针，具体值分配 GC 单元），`dyn Child` 可向上强转 `dyn Parent`，`&owning_dyn` / `&mut owning_dyn` 借出 `&dyn Trait` / `&mut dyn Trait`，`&Box<T>` / `&mut Box<T>` 按 `T` 参与分派；拥有式对象的方法调用与内建 trait object（`Display`/`Eq`/`Ord`/`Hash`）分派同借用版，`println` 与字符串插值只读不移动实参，比较运算按值读不移动操作数；拥有式 trait object 离开作用域时按 vtable 的 `drop` 槽析构堆上具体值（用户 `drop`/`close` 与字段析构），`Box<T>` 析构 `T`，移动后不重复析构；拥有式 trait object 仍禁止作全局变量类型（`LX0372`）。具体 `Box<T>`（`T` 非 `dyn`，v1.42）：`*b` 支持 Copy 读与非 Copy 移出、`*b =` 赋值；`b.field` 自动解引用读/写与部分字段移动；`b.method()` 自动解引用（含按值消费从 Box 移出）；`&*b`/`&mut *b` 与 `&Box<T>`/`&mut Box<T>` 形参可用；递归类型按 `struct Tag *` + 前向声明生成；部分移动/整体移出时 Box 与内层析构跳过已移出部分，用户 `drop` 恰一次；`Box<dyn Trait>` 不开放字段访问或普通 `*b`（报 `LX0228`）。多 trait object（v1.11）：`dyn` 后可写多个 trait 交集 `&dyn A + B` / `&mut dyn A + B` / 拥有式 `dyn A + B` / `Box<dyn A + B>`；成员顺序无关、重复去重、被其他成员蕴含的成员自动省略；每个成员及其父 trait 必须对象安全（`LX0264`），跨成员关联类型重名报 `LX0264`；`&T` 可强转为交集，交集可向上强转到成员或祖先的单 trait object，子 trait object 可转交集，交集之间按蕴含关系转换；成员方法均可调用，跨成员同名方法调用报 `LX0262`；内建 trait 可作成员；泛型 trait 成员与实参推断可用；交集身份以成员排序拼接为内部键，复用 `{data, vt}` 胖指针布局与 `super_*` vtable 头，动态源到交集目标的强转在 GC 堆构造交集 vtable。

11. trait 与模块作用域：trait 按声明处模块的全路径键登记（包根 trait 仍用裸名，内建 trait 为全局预置裸名），同一包内不同模块可以声明同名 trait，各自的 `impl`、泛型约束、父 trait 继承、`dyn Trait` 与关联类型投影按路径解析互不串台。trait 引用支持限定路径（`a::Trait` / `@a::Trait` / `self::` / `super::`）与 `use` 导入后的短名，且 `use` 绑定在签名阶段即可解析；同模块重复声明同名 trait 报 `LX0231`，跨模块访问未标 `pub` 的 trait 报 `LX0277`，未解析到的 trait 在 `impl`/父 trait 处报 `LX0249`、在 `dyn` 处报 `LX0263`。代码生成前 modnames 把 trait 声明名、`impl` 的 trait 路径、父 trait、泛型约束、`dyn` trait 路径与关联类型默认/绑定改写为模块唯一名，vtable/shim 符号随之分家。

12. trait 泛型参数（v1.02）：trait 声明可带类型参数 `trait Trait<T, U: Bound>`；`impl Trait<i64> for X`、`impl<U> Trait<U> for Wrap<U>` 按实参实例化，泛型约束写作 `C: Trait<i64>`（约束内方法与关联类型投影沿用第 9 条）。trait 引用统一解析为实例键（sema `Trait<arg1, arg2>`，非泛型 trait 保持基键；codegen 用合法 C 标识符 `Trait__mangle1__mangle2`），实参个数不匹配（含给非泛型 trait 写实参）报 `LX0238`，trait 泛型参数自身约束不满足报 `LX0255`，约束不满足/未知 trait 报 `LX0249`。默认方法体、关联类型与默认绑定、父 trait 实参（含 `Parent<Vec<T>>` 变换）按实例键替换后生效；子 trait 泛型 object 可向上强转为父 trait 实例 object。`dyn Trait<Args>` 支持 `&`/`&mut`/拥有式/`Box`/`Vec` 容器，关联类型绑定与 `dyn Trait<Args, Assoc = Ty>` 语法沿用第 10 条；泛型函数形参 `&dyn Show<T>` 从具体实参类型已实现的实例或已有 dyn 值反推 `T`。同一类型可实现对同一泛型 trait 的多个实参实例（v1.53）：调用点按实参类型与期望返回类型选择实例，多候选均匹配报 `LX0262`，同一实例重复实现报 `LX0231`；默认方法体、泛型约束、`dyn Trait<...>` vtable 与泛型 impl 模板按完整实参键区分。trait 方法自身的泛型参数见第 13 条。

13. trait 方法自身的泛型参数（v1.03）：trait 方法声明可写 `fn m<U: Bound>(&self, x: U): U`，impl 方法类型参数按位置对应（允许改名），个数不一致或缺少 trait 要求的约束报 `LX0257`；方法类型参数不能与 trait 参数或 impl 目标泛型参数重名（`LX0231`）。方法签名可同时使用 trait 参数与方法参数（`Pair<T, U>`），trait 实例化只替换 trait 参数；默认泛型方法在具体目标与泛型 impl 目标上按调用点单态化。调用点沿用泛型方法推断（无 turbofish），方法泛型 bounds 里未知 trait / 约束不满足报 `LX0249`。带泛型方法的 trait 不满足对象安全：`&dyn` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>` 报 `LX0264`；泛型约束 `T: Trait` 的静态分派仍支持。边界：不支持默认类型参数与显式 turbofish；`async`/`blocking` 修饰见第 14 条。

14. trait 方法 `async` / `blocking`（v1.04；trait object 支持见 v1.06）：trait 方法声明/impl/默认体支持在 `fn` 前写 `async` 或 `blocking`，impl 修饰必须与 trait 一致（`LX0257`），两者同时标记报 `LX0302`。`async fn` trait 方法返回 Future，可带默认异步体（`.await` 其他方法）；默认 async 方法体支持 trait 泛型参数与关联类型 `Self::Out` 按实例替换，具体目标单态化；泛型约束 `C: Trait` 的静态分派可调用 async 方法。`blocking fn` 是同步方法的运行时策略标记：async 上下文直接调用报 `E0520`，默认体、泛型约束分派与 trait object 调用均支持（blocking 方法满足对象安全）。带 `async fn` 的 trait 可作为 trait object：`&dyn` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>` 调用异步方法返回 `Future<T>` 并可 `.await`（沿用既有状态机边界：语句位置可挂起、`yield_now()` 真挂起、嵌套 `E0408`、非 async 上下文 `E0404`）；dyn vtable 异步槽返回擦除后的 `lx_future *`，具体实现生成构造 Future 的 shim；支持同步/异步/blocking 混用、多实现类型、默认 async 方法、trait 泛型参数、关联类型绑定与父 trait 向上强转；`&mut self` 异步方法仍只能经 `&mut dyn` 调用（`LX0204`）。对象安全不再因 async 方法报 `LX0264`；泛型方法仍报 `LX0264`；trait 声明中方法自身带类型参数的泛型 async 方法、内建类型（含 `Vec`/`Map`/`Set`）上的 async 方法沿用 `LX0301`；泛型 impl 目标上的 async trait 方法与默认 async 方法已支持（v1.54，与泛型自由 async fn、泛型 impl 固有 async 方法一并开放）。

## 4.4 类型等价与转换

- struct/enum 为名义类型：名字与泛型实参都相同才等价，结构相同不算同一类型。
- 数值之间只有**二元运算处**的隐式提升（规则见 §12 第 10 条），没有任何「赋值即转换」的隐式行为：`let x: i64 = n` 里的 `n: i32` 仍要 `as`，函数实参同理。
- 允许的隐式转换：`&mut T` 到 `&T`（子类型）、重借用（`&mut T` 到更短生命周期的 `&mut T`）、§12 第 10 条的数值提升，以及 §4.3 第 10 条的 `&T`/`&mut T` 到 `&dyn Trait`/`&mut dyn Trait`、`T`/`Box<T>` 到拥有式 `dyn Trait`、`&Box<T>`/`&mut Box<T>` 到 `&dyn Trait`/`&mut dyn Trait` 和 trait object 向上强转（含拥有式）。
- `as` 规则：整数间截断/扩展；整数与浮点互转（浮点转整数向零取整，越界为 panic）；`char` 与 `u32` 互转（`u32` 转 `char` 越界 panic），`char` 与 `u8` 互转（同一字节的位模式重解释，不查范围；`char` 是有符号单字节，`char as u32` 仍符号扩展）；`bool` 不可 `as`。
- 类型推断为局部双向推断：函数签名必须显式标注类型；函数体内局部变量与闭包参数可省略类型，由上下文推断，推断失败即报错。

# 5. 所有权与借用

## 5.1 移动

1. 除 Copy/Share 外，赋值、传参、返回、结构体构造都会移动值；移动后源不可再用。
2. 移动是浅层的：结构体字段整体移动，不递归复制。
3. 字段级部分移动：`let Point { x, .. } = p` 或 `let x = p.x` 可移出单个 Copy 字段；移出非 Copy 字段后，整体不可再用，其余字段仍可单独使用。
4. 已移动的值再次使用报错 `LX0201`。

## 5.2 借用规则

与 DESIGN §3.2 一致，外加字段粒度：

1. `&T` 可同时存在多个；`&mut T` 在同一时刻只能有一个。
2. `&T` 与 `&mut T` 不得同时指向重叠路径。
3. 借用随最后一次使用结束（NLL），不按词法块结束。
4. `&mut T` 可自动重借用为更短的 `&mut T` 或 `&T`。
5. 结构体与闭包环境按字段独立借用（DESIGN §8.1）；重叠路径按普通冲突规则处理。
6. 不能在可变借用期间通过其他别名访问同一对象。
7. 被借用的值在借用存续期间不得移动、不得重新赋值、不得离开作用域。
8. `Vec<T>` 的 `push` 等需要 `&mut self`，会与同时存在的元素借用冲突（按第 2、6 条报错）。
9. `&v[lo..hi]`、`&mut v[..]` 等切片借用目标是底层容器 `v`（数组同理是数组本身），不是临时切片值；因此在切片存活期间对 `v` 调用 `push`、直接写 `v[i]` 都报 LX0217。

**v0 实现口径（顺序点近似，已落地于 `sema.rs` 的 `resolve_borrows`）**

编译器不建完整控制流图，而是给每条语句、每个调用实参分配一个递增的"顺序点"，用区间近似借用存活期：

1. 借用区间 = `[创建点, end]`，其中 `end = max(持有该借用的局部在其上最后一次被访问的顺序点, 创建语句末尾的顺序点)`。这里的"创建语句"指创建它的**那条内层语句**：块 / 循环 / `if` 在语法上是外层的一条语句，但内层语句已经按各自的语句末尾定过区间，外层不再二次拉伸（`Borr.scope` 记录创建时的词法作用域深度）。否则同一局部在块内的前后两次 `&mut` 方法调用会互撞，而同样的写法放在函数体顶层是合法的。
2. 借用交给 `return`、存入结构体或其它逃逸位置时，`end` 直接取函数末尾（`fn_end`）。
3. 闭包捕获的环境借用以闭包变量为持有者，区间到该闭包变量的最后一次使用为止；闭包体内部另属一个 region，不与外层事件配对。
4. 路径重叠用前缀比较：`p.a` 与 `p.a.v` 重叠，`p.a` 与 `p.b` 不重叠；下标统一记为 `[]` 段，因此 `v[0]` 与 `v[1]` 视为重叠（保守）；普通引用解引用记为 `*` 段；具体 `Box<T>` 作为拥有者时 `*b` 与 `b.field` 归到同一个根所有权路径（不额外插 `*` 段），使移动/部分移动与析构去重记账一致。
5. 这是"线性近似"，比真实 NLL 保守：循环体会把区间撑到整个循环，跳转边不做流敏感分析。M3 之后的 region 推断再收紧。
6. `for x in v`（`v` 是 `Vec`）登记一次**贯穿循环体**的共享借用：代码生成把句柄拷成临时变量后按下标取元素，循环体内 `push` 触发 realloc 会让临时变量里的 `data` 悬垂（实测 ASan: heap-use-after-free）。因此体内改写 `v`（含 `v` 的字段路径）报 `LX0217`，只读遍历与循环之后的使用不受影响。要边遍历边改，先物化快照（`let s = v.iter().collect()`）或按下标遍历 `for i in 0..n`。

## 5.3 生命周期推断

v0 不要求用户书写生命周期标注，由编译器推断 region。函数签名的省略规则：

1. 返回值不含引用：各参数的 region 互不相关，按调用点推断。
2. 返回值含引用且**恰好一个**参数含引用：返回值绑定该参数（`self` 优先）。
3. 返回值含引用且**多个**参数含引用：报错 `LX0202`，要求改为 `self` 方法、或返回 GC 句柄、或拆分函数。
4. 返回值引用指向 GC 托管对象时视为 `'gc`：只要调用方持有该引用并将其纳入根集合，对象就存活（DESIGN §16.2）。这条是 v0 能去掉生命周期标注的关键。
5. 返回引用指向栈上对象（非 GC）必须满足第 2 条，否则悬空。

## 5.4 三层生命周期的分工

| 概念 | 由谁保证 |
|---|---|
| Storage Lifetime（存储有效期） | 栈对象由作用域保证；GC 对象由可达性保证 |
| Borrow Lifetime（引用可用期） | 借用检查器（NLL + region 推断） |
| Object Lifetime（对象存在期） | GC（仅托管对象） |

借用检查保证“引用在借用期内合法”，GC 保证“托管对象在可达期内不回收”。二者不互相替代：GC 不能让悬空的栈引用变合法，借用检查也不能阻止已被根引用的对象被回收（它本来就不会被回收）。

# 6. 闭包

## 6.1 两种语法

```lx no-run
// 设计草案：闭包参数/返回类型省略（由上下文推断）与 `fn(...) { ... }` 表达式均未实现

let f = (x) => x * 2
let g = (x: i32): i32 => x * 2
let h = fn(a: i32, b: i32): i32 { return a + b }
```

- 单表达式体用 `=>` 后直接跟表达式；块体用 `=> { ... }` 或 `fn(...) { ... }`。
- 参数类型、返回类型均可省略，由上下文推断。

## 6.2 捕获（Auto）

| 使用方式 | 捕获形式 | 结果类型 |
|---|---|---|
| 只读、类型为 Copy/Share | 值捕获（复制） | `fn(...)` |
| 只读、类型为 Move/Unique | 共享借用 `&T` | `fn(...)` |
| 修改外部变量 | 可变借用 `&mut T` | `fn mut(...)` |
| 闭包内部新建的状态 | 环境拥有 | 视是否修改而定 |
| 嵌套访问外层变量 | 传递捕获 | 同上 |

用户不写捕获列表；捕获由编译器从使用方式推导（DESIGN §3.1）。

## 6.3 环境与提升

1. 一次捕获的所有变量放在同一个连续环境对象中（DESIGN §9.1）。
2. 环境不逃逸时优先栈分配；逃逸时整体提升到 GC 堆，且被引用变量本身随之迁移（DESIGN §24.3）。
3. 提升后旧栈槽与旧引用全部失效，报错 `LX0102`。

## 6.4 唯一性与线性返回

1. 可变闭包的值唯一，不可复制（DESIGN §24.1）。
2. 调用可变闭包时，编译器在调用表达式内建立环境独占借用；调用结束归还。
3. 内层闭包作为返回值逃逸时，所有权在逃逸点转移；返回方对已转移字段降为只读（DESIGN §24.9）。
4. 同一次调用内新建的状态可随返回值一起逃逸，不受“已移出”限制。
5. 重复移交同一预存状态报错 `LX0103`。

## 6.5 调用与优化

| 场景 | 生成的调用 |
|---|---|
| 编译期已知普通函数 / 无捕获闭包 | 直接调用 |
| 编译期已知有捕获闭包 | 直接调用并传环境 |
| 运行期目标未知 | 经 `LxFunction` 间接调用 |
| 可内联 | 内联 |
| 可去虚拟化 | 去虚拟化 |

## 6.6 v0 代码生成口径（M3.4）

1. 统一表示：`typedef struct lx_closure { void *fn; void *env; }`。`fn` 的真实签名是 `R (*)(void *_env, 参数…)`，调用点按 `lx_closure` 里存的参数/返回类型强转。
2. 无捕获闭包：`.env = NULL`，`fn` 直接指向生成的静态函数。
3. 有捕获闭包：每个闭包字面量生成一个 `lx_env_N` 结构体，分配在 GC 堆上；环境字段保存指向捕获存储的指针（见 §6.11）。自 C11.1 起环境与其捕获单元参与回收，字符串/`Vec`/`Map` 的数据缓冲自 C11.2 起同样托管（README 限制 18）。
4. 捕获变量在闭包体内读写作 `(*((lx_env_N*)_env)->name)`；被捕获变量本身已提升为堆单元，外层同一变量也走同一单元，因此外层与闭包共享状态，`fn mut` 的累加对外层可见。
5. 捕获变量的类型必须是代码生成可表示的类型（标量 / struct / enum / 数组 / 闭包）；数组按数组指针保存，`Vec<T>` 保存句柄指针（底层缓冲共享），切片仍不支持捕获。

## 6.7 v0 泛型单态化口径（M3.5）

1. **只在调用点推断**：用实参的已推断类型去匹配声明里的类型参数（`T`、`&T`、`[T; N]`、`fn(T): R` 可嵌套匹配），返回类型不参与反推。参数位置出现不到的泛型参数视为无法推断，报 LX0250。
2. **每个组合生成一份**：具体类型组合不同的调用生成不同的 C 函数，命名 `lx_<fn>__<mangled>`，例如 `lx_id__i32`、`lx_show__s`、`lx_pick__mcTPoint`。
3. **只生成一次**：同一定义 + 同一类型组合只特化一次；泛型函数内部再调用泛型函数时按当时的替换环境继续推断，递归调用命中已实例化名字，不会无限展开。
4. **约束不重复检查**：`T: Display` 之类的 bound 在语义阶段（M3.3）已校验；代码生成信任该结论，只负责把 `T` 换成具体 C 类型。
5. **名字修饰**：`i32`/`i64`/`f64`/`b`/`c`/`s`/`u` 分别对应标量；`Named` 为 `T<类型名>`；不可变引用 `cr…`、可变引用 `mr…`；定长数组 `a<N>_<elem>`；闭包 `fn`。非字母数字字符替换为 `_`。
6. **`print`/`println` 与自定义类型**：两者在 `x` 是 struct 时查找 `Type_to_string`（来自 `impl Display`，`self`/`&self` 均可），字符串结果按 `lx_str` 的 `len` 用 `printf("%.*s", (int)len, data)` 输出；没有该方法仍报 LX0251。trait impl 的方法体与固有方法一样会被生成。
7. **泛型 struct**：`struct Pair<T> { a: T, b: T }` 在首次出现某个实参组合时生成独立 typedef，命名规则同函数（`Pair__i32`、`Pair__TPair__i32`），支持嵌套实例与泛型函数返回 `Pair<T>`。字段实参的推断来源有两处：字段初值的类型，以及上下文期望类型（如 `let p: Pair<i32> = Pair { … }`）；两处都没有就报 LX0252。
8. **泛型 enum**：`enum Maybe<T> { None, Some(T) }` 首次出现实参组合时生成独立 typedef（`Maybe__i32`、`Maybe__f64`、`Maybe__s`）。实参推断来源有两处：变体载荷的类型（`Maybe::Some(3)` → `Maybe<i32>`），以及上下文期望类型（`let m: Maybe<i32> = Maybe::None`）；两处都没有就报 LX0252。`match` 绑定的载荷字段按 `substitute` 后的类型生成。
9. **泛型方法**：`impl Pair<T> { fn first(&self): T { … } }` 里的 `T` 来自目标类型实参；方法自己还可以带 `fn map<U>(self, f: fn(T): U): Pair<U>`。实例化时先按接收者实参替换 `T`，再用实参类型推断 `U`（`map(to_f64)` → `U = f64`），C 名为 `<具体类型>__<U 修饰>_<方法>`（`Pair__i32__f64_map`）；`U` 的 bound 与泛型函数一样用 LX0249 检查，推断不出报 LX0250。实参是闭包字面量时同样成立：形参类型取自声明的 `fn(T): U`，`U` 取闭包体（表达式或块尾）的类型，如 `p.map((v) => v * 2)` → `U = i32`。
10. **函数值实参与间接调用**：把普通函数（如 `to_f64`）传给 `fn(T): U` 形参时，生成一个不带捕获的 thunk（`lx_fnwrapN(void*, …)`）再包成 `lx_closure`，避免直接强转函数指针导致调用约定不匹配。结构体字段（`h.cb(3)`）、`Vec`/数组下标（`v[0](4)`）、调用结果（`pick()(5)`）等间接位置的函数值调用，先把被调用值求值到临时 `lx_closure` 再按 `fn(...)` 签名调用，保证被调用表达式只求值一次。泛型函数作值按上下文期望的 `fn(...)` 类型单态化并包 thunk；`let f = ident` 可从后续调用实参反推类型实参（sema 回填 `let` 类型标注供 codegen 单态化），推断不出报 `LX0252`。
11. **关联函数**：`impl Point { fn new(x: i32, y: i32): Point { … } }` 用 `Point::new(1, 2)` 调用，生成 `static Point Point_new(...)`。`impl Pair<T>` 的关联函数先按实参推断目标类型（`Pair::new(1, 2)` → `Pair__i32`），再生成 `Pair__i32_new`；方法自己带泛型时继续在名字后追加 `__<U>`。关联函数没有 `self`，C 签名不含接收者。
12. **右值接收者**：`r.swap().first()` 这类对临时值调用 `&self` 方法时，C 端不能用 `&expr` 取址，生成 `&((T[]){ expr })[0]`（C99 复合字面量数组）；左值仍用 `&expr`。
13. **仍未覆盖**：复杂 `let` 模式、`match` 分支守卫/嵌套模式、开区间 `for` 等；`T?` 的 `?` 见 §6.8，可恢复错误见 §13，`Vec::pop` 见 §6.8，切片见 §6.9，`defer` 见 §6.10。

## 6.8 `Vec<T>` 的 v0 代码生成

每个元素类型生成一套独立运行时，命名 `lx_vec_<mangled>`：

```c
typedef struct lx_vec_i32 { void *data; int64_t len; int64_t cap; } lx_vec_i32;
static lx_vec_i32 lx_vec_i32_new(void);
static int64_t lx_vec_i32_len(const lx_vec_i32 *v);
static void lx_vec_i32_check(const lx_vec_i32 *v, int64_t i);
static void lx_vec_i32_push(lx_vec_i32 *v, int32_t x);
```

1. 句柄按值传递，内部 `data` 是 `void*`，元素访问时强转为 `T*`；因此 Vec 的 typedef 不依赖元素 struct 的 typedef，可统一先于 struct/enum 输出。
2. `Vec::new()` 的类型从上下文期望类型取（`let v: Vec<i32> = Vec::new()`）；没有期望类型报 LX0252。生成 `lx_vec_i32_new()`。
3. `push` 首次容量 4，之后翻倍；`realloc` 失败打印 `panic: out of memory` 并 `exit(1)`。`push` 需要 `&mut self`，不可变绑定报 LX0204。
4. `len` 返回 `usize`（C 端 `int64_t`），`is_empty` 返回 `bool`，`clear` 只把 `len` 置 0。
5. `v[i]` 生成 GNU 语句表达式：先 `check` 边界（越界 panic），再取 `&((T*)v->data)[i]`，整个表达式是左值，因此读和 `v[i] = x` 赋值共用同一条路径；下标只求值一次。
6. `for x in v` 生成按索引的 C 循环，先把句柄拷到临时变量，再把元素拷出绑定 `v_x`。临时变量沿用创建时的 `data`/`len`，因此语义上等价于一次贯穿循环体的共享借用，见 §5.2 第 6 条。
7. `pop` 需要 `&mut self`，清空后返回 `T?`；运行时生成 `lx_vec_T_pop`：空时返回 `None`，否则 `len -= 1` 并把尾部元素写进 `Option__T` 的 `Some` 载荷。`T?` 是预置泛型 enum（`Some(T)` / `None`），按 §6.7 的单态化规则生成 `Option__i32` 等 typedef，可直接 `match`。切片见 §6.9。
8. **Option 方法**：`unwrap_or` 生成语句表达式，先求默认值再按 `tag` 取 `Some` 载荷；`unwrap_or_else` 只在 `None` 时创建并调用 `fn(): T` 闭包；`expect` 先保存消息，`None` 时打印 `panic: <消息>` 并 `exit(1)`；`is_some`/`is_none` 比较 `tag`。裸 `unwrap` 在语义层直接报 LX0250，不进入代码生成。
9. **`?`**：操作数只能是 `T?`；外层必须返回 `U?`，`tag` 不是 `Some` 时直接 `return` 一个 `None`，否则产出载荷。可恢复错误不使用 `Result`/`?`：可失败调用直接写就会自动上抛，就地处理用 `or`（见 §6.20、§13）。
10. **`Result<T, E>` 已移除**：不再预置 `Result`、`Result::Ok`/`Result::Err`，也没有 `Result` 的 `?`、`match` 解构或组合子；旧写法在解析/语义阶段硬切报错并给出改写建议，`core/result.lx` 已删除。可恢复错误统一用 `T raise E`（§13）。
11. **错误模型衔接**：编译器内部仍以内部错误通道实现 `raise`/自动上抛（lower 阶段合成），但该通道不出现在用户类型系统里，也不允许用户命名为 `Result` 的预置类型参与重载。
12. **构造器**：`Vec::filled(n, x)` / `Vec::from_fn(n, f)` 是 `core/vec.lx` 里的关联函数（`impl<T: Copy> Vec<T>` / `impl<T> Vec<T>`），按目标类型实参单态化为 `Vec__i32__filled(n, x)` / `Vec__i32__from_fn(n, f)`：`filled` 在循环里把 `x` 压入 `n` 次（`T` 必须是 Copy/Share，否则调用点按目标约束报 LX0249）；`from_fn` 在循环里调用 `f(i)`（`i: usize`，`0..n`），`n == 0` 时不调用闭包。泛型关联函数的实参推断：形参不含目标类型参数时照常传期望类型（`n: usize` 收字面量），闭包字面量按 `fn(…)` 只约束参数类型、由闭包体推出返回类型以定出 `T`。

## 6.9 切片的 v0 代码生成

每个元素类型生成一套胖指针与运行时，命名 `lx_slice_<mangled>`：

```c
typedef struct lx_slice_i32 { void *data; int64_t len; } lx_slice_i32;
static lx_slice_i32 lx_slice_i32_range(void *p, int64_t n, int64_t lo, int64_t hi);
static int64_t lx_slice_i32_len(lx_slice_i32 s);
static void lx_slice_i32_check(lx_slice_i32 s, int64_t i);
```

1. `&a[lo..hi]` / `&v[lo..hi]` 生成 `lx_slice_T_range(base, n, lo, hi)`；`lo` 缺省 0，`hi` 缺省 `n`，`..=` 时 `hi = h + 1`。越界打印 `panic: slice out of bounds` 并 `exit(1)`。
2. 数组切片的基址是数组名（退化为 `void*`），长度是编译期常量；`Vec` 切片用 `(v).data` / `(v).len`；对切片再切片直接用其 `.data` / `.len`。
3. `&slice` / `&mut slice` 不取地址：切片表达式本身已经是胖指针值，引用对切片是恒等操作（C 端不再套 `&`）。
4. `s[i]` 生成 GNU 语句表达式：先把切片拷到临时变量，求值下标一次，`_check` 越界检查后取 `&((T*)s.data)[i]`，整个表达式是左值。
5. `s.len()` → `_len(s)`，`s.is_empty()` → `len == 0`；语义层把 `&[T]` 归为 `[T]` 以便方法解析。
6. `for x in s` 生成按索引的 C 循环：先拷切片临时变量，再逐元素拷贝绑定 `v_x`。
7. 切片 typedef 在 `Vec` typedef 之后、struct/enum typedef 之前输出（`void*` 不依赖元素 typedef）；运行时 helper 在 enum typedef 之后与 Vec helper 并列输出。
8. 借用检查把 `&v[..]` / `&mut v[..]` 的借用目标记为容器 `v` 本身（路径为空），因此 `push` 或直接写 `v[i]` 与切片借用重叠，按 §5.2 第 9 条报 LX0217。
9. **可变切片**：`&mut [T]` 与 `&[T]` 共用 `lx_slice_T` 表示，区别只在语义层。`let s = &mut a[..]` 后可 `s[i] = x`、`s[i].field = x`、把 `s` 传给 `&mut [T]` 形参、或从函数返回；C 端 `s[i]` 仍是 `&((T*)s.data)[i]` 这个左值，写入不需要额外转换。`&mut [T]` 的绑定本身不必 `let mut s`（改写的是它指向的数据，不是切换指向）。
10. **切片方法**：每个元素类型另生成 `_fill` 与 `_swap`。`s.fill(x)` → `lx_slice_T_fill(s, x)`，循环写每个元素，要求 `T` 是 Copy/Share（非 Copy 报 LX0250）；`s.swap(i, j)` → `lx_slice_T_swap(s, i, j)`，先用 `_check` 检查两个下标，再用临时变量交换，对 Move 类型也成立。两者都要求接收者可写：`&[T]` 上调用报 LX0204。

## 6.10 `defer` / `errdefer` 的 v0 代码生成

`defer` / `errdefer` 不生成 C 的 `defer`（C 没有），而是在代码生成阶段把被延迟的调用收集到当前词法作用域的清理列表，最后按后进先出执行：

1. 进入每个块（函数体、`if` 分支、`match` 分支块、循环体、普通 `{}` 块）时压入一层清理栈；正常走到块尾时逆序发射该层清理。
2. `return` 之前发射所有仍存活作用域的清理；如果有返回值，先把返回值求值到 `_retN` 临时变量，再执行清理，最后 `return _retN;`，保证返回值先于清理确定。
3. `break` / `continue` 只发射循环体内部各层的清理，不执行循环外的 `defer`；嵌套循环按最内层循环确定清理边界。
4. 同一作用域内多个 `defer` 逆序；内层作用域先于外层。
5. v0 在**作用域退出点**求值 `defer` 的调用表达式，变量取退出时的值，不做 `defer` 语句点的实参快照。
6. `panic` 走帧链展开：每层先执行已登记的 `defer`（逆序），再执行 `errdefer`（逆序），然后释放局部量，最后把 panic 交给上层（最近一个 `catch`，§6.21）或进程（退出码 101）。
7. 函数/方法/闭包各自有独立的清理栈；泛型实例化递归生成函数体时不会污染外层函数的 defer。
8. `errdefer` 与 `defer` 共用清理栈但分开两段：每层先 normal 再 error、各段内部仍逆序。块尾正常退出、`return`、`break`、`continue` 只发 normal；`?` 早退与降落垫（panic 展开）两段都发。降落垫用块级标志区分「展开进入」，正常块尾不跑 `errdefer`。
9. `?` 早退点先把错误值构造到 `_rtryN` 临时量（托管类型挂 GC 根），再执行清理，最后 `return`——`errdefer` 或析构里引用块内变量时不会被提前释放（错误路径设计稿 §5.3）。
10. `errdefer` 与 `defer` 同形同约束（参数必须是调用表达式，返回 `()`；失败用 `or` 就地处理，不外抛）；写在块外报 `LX0307`；返回值不是可失败 `T raise E` 也不是可选值 `T?` 且块内没有可失败上抛/`?` 时告警 `W0122`（只告警不阻断，panic 展开仍会触发）。

```lx
fn read_config(path: str): str {
    let f = open(path)
    defer f.close()
    f.read()
}
```

## 6.11 闭包捕获提升（M4.1）

M4.1 的目标不是完整 GC 环境，而是先让“外层与闭包共享同一份捕获状态”成立：

1. 代码生成先扫描函数体/闭包体，找出被嵌套闭包捕获的参数、简单 `let` 绑定、`for` 绑定和 `match` 分支绑定。
2. 对这些变量，不再生成栈上的 `v_x`，而是在声明处 `malloc` 一个堆单元 `_cell_x`，函数体内所有引用改写为 `(*_cell_x)`；被捕获参数在函数入口立即提升。
3. 闭包环境 `lx_env_N` 不再按值保存捕获值，而是保存指向捕获存储的指针（如 `int32_t *x;`）；闭包体通过 `(*((lx_env_N*)_env)->x)` 读写。
4. 因此 `let mut x = 0; let mut f = () => { x += 1 }; f(); println(x)` 输出 `1`，两个闭包捕获同一个 `x` 时也共享累加结果。
5. 每次函数/闭包调用各自分配自己的捕获单元；`create_counter` 两次调用得到的计数器状态彼此独立。
6. 数组捕获使用 `T (*cell)[n]` 的堆单元与数组指针字段；`Vec<T>` 保存句柄指针，底层缓冲仍共享。
7. `for` 的范围绑定用临时循环变量驱动，并在每次迭代开头为绑定分配新单元；切片/Vec 循环的元素绑定同样在迭代体开头提升。`match` 的分支绑定在进入对应 `case` 时分配。
8. `for` 每次迭代的闭包捕获该次迭代的单元，多个迭代产生的闭包不会共享同一个循环变量。
9. 只有真正被内层闭包引用的绑定才提升；只在当前层直接使用的参数/绑定保持普通栈变量。
10. 复杂嵌套模式（嵌套 `match`、复杂 `let` 解构等）仍不支持，代码生成报 LX0251；捕获单元与环境结构体自 C11.1 起由运行时回收，不再是只分配不释放。

## 6.12 闭包返回类型推断（M4.3）

M4.3 解决“闭包体尾表达式是闭包”时返回类型丢失的问题：

1. `peek_ty` 能分析闭包字面量：参数类型来自标注；返回类型来自显式标注，或由闭包体尾表达式推断。
2. 闭包体是块时，复用 `peek_block_tail`：先登记块内 `let` 的类型，再推断末尾未加分号的表达式。
3. 尾表达式本身是闭包时递归推断，因此 `let make = () => { let mut y = 1; let mut g = () => { y += 1; y }; g }` 的返回类型是 `fn mut(): i32`。
4. 返回的闭包仍是普通 `lx_closure` 值；它的捕获单元在堆上，因此 `make()` 返回后环境仍然有效。
5. 未标注参数、且没有期望类型可用的内层闭包仍无法推断参数类型；递归闭包（闭包体引用自身）仍不支持。

## 6.13 字符串运行时与模板（M4.4/M4.5）

`str` 在 C 代码生成中的运行时表示：

```c
typedef struct lx_str { const char *data; int64_t len; } lx_str;
```

1. 字符串字面量生成复合字面量 `((lx_str){ "hello", INT64_C(5) })`，长度取源字符串的字节长度。
2. 运行时 helper：`lx_str_len` 返回 `len`；`lx_str_eq` 先比长度再 `memcmp`；`lx_str_cmp` 按字节做字典序比较并返回 `-1/0/1`；`lx_str_concat` 用 `malloc` 分配 `a.len + b.len + 1`，复制两段并补 `\0`，失败时打印 `panic: out of memory` 后退出。
3. `s.len()` 生成 `lx_str_len(s)`；`s.is_empty()` 生成 `(lx_str_len(s) == 0)`。
4. `s1 + s2` 生成 `lx_str_concat`；`==`/`!=` 走 `lx_str_eq`，`< <= > >=` 走 `lx_str_cmp`。长度按字节计，不是 Unicode 标量数量。
5. `print`/`println`、`panic`、可选值 `T?` 的 `expect` 输出字符串时统一用 `%.*s` 配 `(int)len` 与 `data`，因此字符串切片不会打印超出切片长度的尾部；结构体字段、数组元素、闭包捕获、函数参数/返回值中的 `str` 都随 `CTy::Str` 变成 `lx_str`。
6. `str` 拼接、模板与 `to_string` 生成的缓冲自 C11.2 起由运行时回收（拼接结果走 `lx_str_concat`、模板走 `to_string` 拼接链），不再只分配不释放。
7. 反引号模板 `` `文本${expr}文本` `` 保留原始文本，支持 `${expr}` 插值；模板内的 `\`` 与 `\${` 分别转义反引号和插值起始符。插值由 parser 展开为 `文本 + to_string(expr) + ...`，因此复用 `str` 拼接与 `Display`。
8. `d\`...\`` 为编译期 dedent 模板：parser 去掉开头换行、结尾换行/末尾纯空白行，并按非空行的公共前导空白前缀删除缩进；空行不参与计算，行首 `${` 时该行可见缩进视为 0，表达式源码内部行忽略。纯字面量折叠为常量 C 字符串，插值表达式结果不参与 dedent。普通反引号模板不带 `d` 时保留原始空白。
9. `s[lo..hi]` / `s[..hi]` / `s[lo..]` / `s[lo..=hi]` 生成 `lx_str_slice`，按**字节**下标并检查 `0 <= lo <= hi <= len`；越界 panic。切片不复制数据，输出时用 `%.*s` 按 `len` 截断。`&s[lo..hi]` 的 `&str` 形式也归约为同一个 `str` 切片值。`s[i]` 生成 `lx_str_at`，返回第 `i` 个字节的 **`u8`**（不是字符），越界 panic；`str` 不可按字节写入。要按字符取用 `s.chars().collect()[i]`（`chars()` 是惰性迭代器，先 materialize 再下标）。

## 6.14 循环与类型推断的补充口径（M4.7）

1. `for x in a`（定长数组）：先取首元素指针 `T *__aN = (a)`，再用 `for (int64_t __iN = 0; __iN < n; __iN += 1)` 按索引遍历，上界 `n` 直接取自数组类型。数组表达式只求值一次——C 里数组在非 `&`/`sizeof` 语境自动退化为首元素指针。
2. `u32` 落地为 `uint32_t`（无符号 32 位），`println` 用 `%u`；无后缀整数字面量跟随期望宽度，`u32` 上下文里的 `1` 也是 `u32`，二元运算两侧同宽。`char` 是 32 位码点、C 侧 `uint32_t`：`'A' as u32` 生成 `((uint32_t)'A')`，`u32 as char` 生成 `((uint32_t)x)`，`u8 as char` 是无损升；`char as u8` / `char as i8` / `char as i32` 会截断或改变码点语义，一律报 `LX0235`。
3. 块表达式作为值：`let x = { …; expr }` 在没有标注类型时，块值类型取尾表达式的类型；生成 `__extension__ ({ … })`（`match` 作值自 12-21 起改为语句块 + 块级临时量提升，不再使用语句表达式）。
4. 闭包字面量作实参：实参按被调形参的 `fn(T): U` 类型传入期望类型；闭包参数未标注时逐个取期望类型的 `params[i]`，因此 `apply((x) => x + 1, 4)` 合法，不再要求写成 `(x: i32)`。
5. `for i, v in xs` 双绑定循环头：第一个模式是**下标**，类型 `usize`（与 `len()` / `enumerate()` 的下标同口径，也与 `for i in 0..v.len()` 的循环变量一致）；第二个模式是**元素**，照常支持元组解构、通配符与嵌套。它与 `for (k, v) in m.pairs()` 不是一回事：后者拆的是「元素本身是元组」，这里拆的是「下标 + 元素」。定长数组与 `Vec`/切片按索引遍历，计数器 `__iN` 的当前值即下标；惰性迭代器本身不带序号，另开一个 `int64_t` 计数器，先绑下标再推进。范围只产生一个值，不接受双绑定，报 LX0241。
6. `Map<K, V>` 可以直接作 `for` 的迭代对象，元素类型是 `pairs()` 的 `(K, V)`：`for k, v in m` 把第一个模式绑**键**（类型 `K`）、第二个绑**值**（类型 `V`）——与上一条「索引 + 元素」同一形状，Map 的「索引概念」就是键；`for (k, v) in m` 与 `for pair in m` 按 `(K, V)` 元组走（前者解构、后者拿到整对，`pair.0` 是键）。三种形状都落到 `m.pairs()` 这条既有路径，遍历顺序与显式写 `m.pairs()` 逐字节一致——由哈希桶位置决定，跨平台稳定但不是插入序（要插入序用 `m.pairs_sorted()`）。遍历期间 `m` 按一次贯穿循环体的共享借用处理：体内 `insert`/`remove`/`clear` 会重排桶数组，报 `LX0217`；遍历结束后表照常可用（`for` 不消费容器）。`Set<T>` 不走这条：它在 C 侧同为 `lx_map_T_bool`，元素是裸键不是对，仍用 `s.iter()`。

## 6.15 惰性迭代器链 `Iter<T>`（B9.2 / B9.2c）

入口方法返回 `Iter<T>`，是与源容器不同的类型：句柄里只保存迭代状态指针与 `next` 函数指针，不复制元素、不直接消费源容器。除 `Vec<T>::iter()` 外，切片（`&[T]`/`&mut [T]`）的 `iter()`、`Map<K,V>` 的 `keys()`/`values()`/`pairs()`、`Set<T>` 的 `iter()`（`keys()` 为别名）都产出同一套句柄，因此下表所有适配器与消费端对它们一律可用。

| 类别 | 写法 | 结果类型 |
|---|---|---|
| 入口 | `v.iter()` / 切片 `s.iter()` | `Iter<T>` |
| 入口 | `m.keys()` / `m.values()` / `m.pairs()` | `Iter<K>` / `Iter<V>` / `Iter<(K, V)>` |
| 入口 | `s.iter()`（`Set<T>`） | `Iter<T>` |
| 适配器 | `.map(f)`（`f: fn(T): U`） | `Iter<U>`，`U` 由闭包体反推 |
| 适配器 | `.filter(f)`（`f: fn(T): bool`） | `Iter<T>` |
| 适配器 | `.take(n)` / `.skip(n)`（`n` 为整数） | `Iter<T>`，`n` 夹紧到实际长度 |
| 适配器 | `.enumerate()` | `Iter<(usize, T)>` |
| 适配器 | `.zip(w)`（`w: Iter<U>`） | `Iter<(T, U)>`，长度取较短一侧；急切 `v.zip(w)` 的 `w` 可以是 `Vec<U>` 或切片 |
| 消费 | `.next()` | `T?`，取一个元素并推进游标 |
| 消费 | `.collect()` | `Vec<T>` |
| 消费 | `.fold(init, f)` / `.count()` | 累加值 `A` / `usize` |
| 消费 | `.for_each(f)` / `.any(f)` / `.all(f)` | `()` / `bool` |
| 消费 | `for x in it { ... }` | 逐元素绑定，内部就是 `next` 循环 |

口径与限制：

1. 适配器只登记"下一步怎么走"，不推进游标；真正推进的是消费端。因此链式调用可以直接接下去（`v.iter().map(f).filter(g).take(3)`），不需要像急切组合子那样先绑定临时向量。
2. `Iter<T>` 按共享引用读源向量，语义等同于一次共享借用：迭代器存活期间写源向量（`push`/`clear`/下标赋值）报 `LX0217`；同一语句里就地消费完不受影响。
3. 复制句柄（`let b = a`）得到同一个游标，两者共享进度；重新遍历要再次调用 `iter()`。同一个迭代器被消费两次是接着上次的位置继续。
4. 迭代器状态分配在堆上并交给 C11 的 GC 管理；链上闭包捕获的环境在句柄存活期间保持可达。
5. `Map`/`Set` 的迭代顺序由哈希桶位置决定，不保证插入序；`next` 会跳过空槽与 `remove` 留下的墓碑，因此已删除的键值不会被吐出。
6. `Map` 上没有 `iter()`：同名方法在 `Map`（键）与 `Set`（元素）上含义不同，无法只靠接收者区分，故 `iter` 只给 `Set`，`Map` 上写 `m.iter()` 报 `LX0220` 并提示改用 `keys()`/`values()`/`pairs()`。
7. 切片与 `Map`/`Set` 上的急切组合子（`map`/`filter`/`take`/`skip`/`enumerate`/`zip`）结果一律落回新的 `Vec`——切片与哈希表没有可复用的线性存储。
8. v0 不支持惰性迭代器的 `reduce`（用急切 `v.reduce(f)` 或 `fold`），也不支持字符串上的迭代器组合子（`split`/`chars`/`lines`）。

## 6.16 标量数值方法（S1）

标量类型上的内建方法，语义一律“同类型进出”：接收者与参数的静态类型必须一致，不做隐式宽度提升，违反按 `LX0211` 报错。

| 方法 | 可用类型 | 结果 | 说明 |
|---|---|---|---|
| `x.abs()` | 有符号整数、`f32`/`f64` | 同类型 | 无符号整数调用报 `LX0251`（恒非负）；窄有符号按本类型回绕，`(-128 as i8).abs()` 得 -128 |
| `x.min(y)` / `x.max(y)` | 整数、浮点 | 同类型 | `y` 必须与 `x` 同类型 |
| `x.clamp(lo, hi)` | 整数、浮点 | 同类型 | 等价 `min(max(x, lo), hi)`；`lo > hi` 得 `hi` |
| `x.pow(e)` | 整数、浮点 | 同类型 | 整数：`e` 必须是 `u32`，快速幂，溢出按 C 回绕；浮点：`e` 仍是 `u32`，`f32` 走 `powf`、`f64` 走 `pow` |
| `x.sqrt()` / `x.floor()` / `x.ceil()` | **仅浮点** | 同类型 | 平方根 / 向下取整 / 向上取整；`f32` 走 `sqrtf`/`floorf`/`ceilf`，`f64` 走 libm 双精度版 |
| `x.powf(e)` | **仅浮点** | 同类型 | 浮点幂；`e` 必须与接收者同型（`f32` 配 `f32`、`f64` 配 `f64`），`f32` 走 `powf`、`f64` 走 `pow` |
| `x.round()` / `x.trunc()` | **仅浮点** | 同类型 | 四舍五入（半值远离零，`roundf`/`round`）/ 向零截断（`truncf`/`trunc`） |
| `x.is_nan()` / `x.is_finite()` / `x.is_infinite()` | **仅浮点** | `bool` | `isnan` / `isfinite` / `isinf`；`NaN` 非有限也不是无穷，`±inf` 有限为 `false` 且无穷为 `true`，`±0` 为有限 |
| `x.sin()` / `x.cos()` / `x.tan()` | **仅浮点** | 同类型 | 正弦 / 余弦 / 正切（弧度），`sinf`/`sin`、`cosf`/`cos`、`tanf`/`tan` |
| `x.asin()` / `x.acos()` / `x.atan()` | **仅浮点** | 同类型 | 反正弦 / 反余弦 / 反正切（弧度），`asinf`/`asin`、`acosf`/`acos`、`atanf`/`atan` |
| `x.atan2(y)` | **仅浮点** | 同类型 | 两参数反正切 `atan2(x, y)`；`y` 必须与 `x` 同型（`f32` 配 `f32`、`f64` 配 `f64`），`f32` 走 `atan2f` |
| `x.log()` / `x.log2()` / `x.log10()` / `x.exp()` | **仅浮点** | 同类型 | 自然对数 / 以 2 为底 / 以 10 为底 / 自然指数，`f32` 走 `*f`；负数对数得 `NaN` |
| `x.checked_add(y)` / `checked_sub` / `checked_mul` | 全部整数 | `T?` | 溢出返回 `None`，不 panic；`y` 同类型 |
| `x.checked_div(y)` / `checked_rem(y)` | 全部整数 | `T?` | `y == 0` 或 `MIN` 与 `-1` 运算返回 `None` |
| `x.checked_neg()` | 有符号整数 | `T?` | `MIN` 返回 `None`；无符号调用报 `LX0251` |
| `x.checked_shl(n)` / `checked_shr(n)` | 全部整数 | `T?` | `n` 为 `u32`；`n >= 位宽` 返回 `None` |
| `x.wrapping_add(y)` / `wrapping_sub` / `wrapping_mul` | 全部整数 | 同类型 | 按本类型位宽模回绕（有符号按补码，经同宽无符号运算避免 C 有符号溢出 UB）；`y` 同类型 |
| `x.wrapping_neg()` | 有符号整数 | 同类型 | 补码取负，`MIN` 仍得 `MIN`；无符号调用报 `LX0251` |
| `x.wrapping_shl(n)` / `wrapping_shr(n)` | 全部整数 | 同类型 | `n` 为 `u32`，取 `n & (位宽-1)`；有符号右移算术右移 |
| `x.div_ceil(y)` | 全部整数 | 同类型 | 向上取整除法；`y == 0` panic（`div_ceil: 除数为零`），有符号结果越界 panic（`div_ceil: 结果溢出`） |
| `x.count_ones()` / `x.leading_zeros()` / `x.trailing_zeros()` | 全部整数 | `u32` | 按本类型位宽统计 1 的个数 / 前导零个数 / 尾随零个数；`x == 0` 时前导、尾随零均为位宽 |
| `x.rotate_left(n)` / `x.rotate_right(n)` | 全部整数 | 同类型 | 按本类型位宽循环左移 / 右移；`n` 必须是 `u32`，按无符号位模式旋转并取 `n & (位宽 - 1)`，位宽倍数回绕为原值 |

1. 方法对接收者只做一次求值：代码生成把接收者绑进语句表达式的临时变量，`f().abs()` 不会调用 `f` 两次。
2. 不修改接收者，也不涉及所有权/借用规则（标量都是 Copy）。
3. 浮点数学方法走 C 的 libm，`lx run`/`lx build` 自动链接 `-lm`；`--emit-c` 自行编译时需手动加 `-lm`。
4. `pow` 与 `checked_shl`/`wrapping_shl` 等的指数/移位量接受整数字面量（按期望类型推断为 `u32`）；传 `i32` 变量需先 `as u32`。
5. checked/wrapping/div_ceil/位计数全部在 `codegen` 内联展开（语句表达式绑临时变量，接收者与参数各只求值一次），不新增运行库 helper；不提供 `wrapping_div`/`wrapping_rem`。

## 6.17 字符串解析与切分（S2）

`str` 上的解析与切分方法。解析返回 `T?`，切分返回 `Vec<T>`，不隐式忽略错误。

| 方法 | 结果 | 说明 |
|---|---|---|
| `s.to_i32()` | `i32?` | 十进制整数，失败或越界得 `None` |
| `s.to_i64()` | `i64?` | 同上，范围 `INT64_MIN..INT64_MAX` |
| `s.to_f64()` | `f64?` | 走 `strtod`，接受 `1e3`/`inf`/`nan` |
| `s.to_i64_radix(radix)` | `i64?` | 任意进制（`radix: u32`，2..=36）解析；允许前导 `+`/`-`，其余口径同严格整串；不接受 `0x` 前缀/下划线/空白，越界 `None`（`core/str.lx`） |
| `s.to_u64_radix(radix)` | `u64?` | 同上，范围 `0..=u64::MAX`，不接受 `-` |
| `s.chars()` | `Vec<char>` | UTF-8 解码后的码点（每个元素是 32 位 `char`） |
| `s.lines()` | `Vec<str>` | 按 `\n` 切，行尾 `\r` 去掉 |
| `s.split(sep)` | `Vec<str>` | 非重叠切分，保留空段；`sep` 必须是 `str` |

1. 「严格整串」口径：解析允许一个前导 `+`/`-`，但必须消费到串尾；不 trim 空白、不忽略尾随字符、空串失败。这是与 `strtod`/`atoi` 的刻意差别。
2. `i64` 解析手写十进制并做双重溢出检查（`UINT64_MAX` 与 `INT64_MAX + 1`），负数按 `0 - acc` 位模式转换，因此 `"-9223372036854775808"` 能正确解析；`i32` 复用 `i64` 结果再收窄。
3. `chars()` 返回惰性 `Iter<char>`（元素是 32 位码点；坏字节（孤立续字节、截断序列）与代理区码点（U+D800..=U+DFFF）一律按 U+FFFD 替换，不做最长编码校验；`char` 因此始终是合法标量值）。`lines()` / `split(sep)` 同样返回 `Iter<str>`——三个都能直接接迭代器组合子（`s.chars().filter(f).take(3)`、`s.split(",").count()`），materialize 用 `.collect()`（`chars().collect(): Vec<char>`）。`len_chars()` 是 O(1) 字节计数，与 `chars().collect().len()` 同口径。
4. `lines()` 的末尾换行不产生额外空行（`"a\n"` → 1 段），`split` 相反会保留空段（`",a,"` → 3 段）；`split("")` 按码点边界切、首尾各补一个空段（对齐 Rust：`"abc"` → `["", "a", "b", "c", ""]`，`""` → `["", ""]`），`splitn(n, "")` 同样按码点切、剩下的整段进最后一段。
5. 所有结果都是 `Vec`：`for` 只能遍历变量，所以 `for c in s.chars()` 需先 `let cs = s.chars()`；`.len()`/`.is_empty()` 允许直接链在方法调用结果上，代码生成先把句柄落进局部变量（不能对右值取地址）。

## 6.18 内建类型的 `impl`（S3）

内建类型可以写 `impl`，用于把目前由编译器内建的方法逐步搬到 lx 标准库。

```lx
impl str {
    fn shout(&self): str {
        return self.to_upper() + "!"
    }

    fn wrap(&self, left: str, right: str): str {
        return left + self + right
    }
}

impl i32 {
    fn doubled(&self): i32 {
        return self * 2
    }
}
```

1. 目标类型白名单：`str`、`char`、`bool`、`i8`、`i16`、`i32`、`u8`、`u16`、`u32`、`i64`、`u64`、`isize`、`usize`、`f64`。窄整数在 C 侧就是真宽度（`int8_t` 等），`u64` 是 `uint64_t`，`self` 也按真宽度传（`int16_t v_self`、`uint64_t v_self`），方法体内的算术按本类型回绕。`isize`/`usize` 在 `CTy` 里是独立逻辑变体、C 侧仍落 `int64_t`，调用点按独立表键反推，`impl isize` / `impl usize` 与 `impl i64` 各登记各的，互不串台。
2. **同名覆盖**：`impl str { fn len(&self) }` 会接管所有 `s.len()` 调用，内置的 `lx_str_len` 不再参与。这条顺序在语义分析与代码生成两侧一致（用户 impl 先于内建分支），以便未来删除内建分派时行为不变。覆盖只影响本编译单元。
3. `self` 一律**按值**传递（`str` 是 16 字节可复制视图，C 里不能对右值取地址）。因此 `&self` / `&mut self` 写在内建目标上等价于 `self`，方法体里的 `self` 是值而不是引用——`self + "!"` 这类算术可以直接写。既有内建方法不受影响（它们本来就不看接收者是不是引用）。
4. C 符号是 `lx_impl_{类型名}_{方法名}`，并在函数定义之前发原型，避免和运行期 helper（`lx_str_*`、`lx_vec_*`）撞名。
5. 关联函数（没有 `self`）同样可以挂在内建类型上：`impl str { fn from_byte(b: u32): str }` 用 `str::from_byte(...)` 调用。
6. 不支持：带泛型实参的目标（`impl Vec<T>` / `impl Map<K,V>`，代码生成直接跳过）、方法自带的泛型参数（`LX0250`）、`impl` 里的方法写 `pub`（parser 报 `LX1002 期望 fn，实际是 pub`）。
7. 内建目标上的 `drop` 不会生成析构 glue（内建类型没有字段可释放）。

## 6.19 预置标准库 `core`（S4）

标准库的**算法层**用 lx 写，放在仓库根的 `core/` 下，由编译器无条件注入到每个编译单元。

1. **加载**：`crates/lx/src/module.rs` 用 `include_str!` 把 `core/*.lx` 编进 lx 二进制（`CORE_FILES`），展开入口文件后拼成 `mod core { mod NAME { … } }` 放在展开结果**最前面**。core 因此走与用户源码完全相同的语法、类型与代码生成管线，诊断路径显示为 `@core/str.lx`。
2. **无条件参与编译**：`impl` 是全局扩展（§6.18.2），不能按「本文件是否被引用」决定加不加载——否则同一个 `"abc".len()` 在不同文件里会落到不同实现。
3. **优先级**：core 先展开、用户程序后展开。同一类型上的同名方法由后注册者胜出（`sema::MethodInfo.from_core` 允许用户覆盖 core），代码生成按声明位置去重，只生成最终生效的那份。于是顺序是：用户 impl > core > 内建。
4. **保留名**：`core` 不能被用户占用（`core.lx`、`core/` 下的文件、`mod core { … }`），违反报 `LX0295`。
5. **边界**：只有「纯 lx 能表达」的算法进 core。分配 / 指针 / GC / `panic` / C 侧 UTF-8 解码留在运行期；`char` 是 32 位码点，`self as u32` 直接就是码点，core 里不再需要 `& 0xFF` 掩码；带泛型实参的 impl 目标（`impl Vec<T>`）尚未支持，`Vec` 组合子留在 codegen。
6. **与 `--split` 的关系（C14.1）**：core 的 `impl` 方法体跟用户代码一样带单元标记，整个程序里只定义一次——目标类型是内建类型（`impl str`）的落在包根单元，`impl Vec<T>` 的单态化实例落在 `*inst*` 单元，多单元链接不出现重复符号。切分器按行首形状识别 C 构造，因此把**跨行函数头**与**跨行注释**整块处理（注释里的 `=`/`;` 不参与声明判断），runtime 的 `lx_rt.h` 只放声明与类型。
7. **泛型目标 impl（S5）**：`impl Vec<T>` / `impl Map<K,V>` 的方法按接收者的具体类型实参单态化：`Vec<i32>` 上的方法生成符号 `lx_impl_Vec__i32_{方法}`，方法体里的 `T` 由 impl 的类型参数代入，`T?` 等泛型返回类型随之实例化；方法体内的类型注解（如 `let out: Vec<T> = Vec::new()`）可用 impl 带来的类型参数。声明阶段目标里的形参名（`impl Vec<T>` 的 `T`、`impl Vec<i32>` 的 `i32`）一律按类型参数处理。限制：方法不能自带泛型参数（`LX0250`）；接收者按值传（与内建类型 impl 一致）；改内容的方法（`reverse`/`sort`/`insert`/`remove`）需要元素可复制或可比较，泛型目标上表达不了这类约束，暂不提供。
8. **`char` 的 ASCII 层（S6）**：`core/char.lx` 用 `impl char` 提供 `is_ascii` / `is_ascii_digit` / `is_ascii_lowercase` / `is_ascii_uppercase` / `is_ascii_alphabetic` / `is_ascii_alphanumeric` / `is_ascii_whitespace` / `to_ascii_lower` / `to_ascii_upper` / `to_digit(radix)`。`to_digit` 对标 Rust 同名方法：结果必须小于 `radix` 才算命中，`radix == 0` 一律 `None`；`radix > 36` 这里不 panic（Rust 会），因为数字值本来 ≤ 35，结果与按 36 算一致。`char` 是 32 位码点，实现直接 `self as u32` 取值；`is_ascii_whitespace` 只认 ASCII 四个空白（空格 / `\t` / `\n` / `\r`，不含 VT/FF），Unicode 空白判定另走 `core/str.lx` 的 `core_is_ws_cp`（§6.22）。`to_upper` / `to_lower` 是 codegen 内建（查压缩区间表，见 §6.22）。

## 6.20 `expr or { … }`：值通道就地兜底

`or` 是**后缀关键字**，绑住它前面整个表达式（比 `..` 还松），右侧可以是块，也可以是单个表达式（如 `or 0`）：

```lx
let n = path.to_i32() or { 0 }
let cfg = read_config(p) or {
    println("读配置失败：" + e)
    Config::default()
}
```

1. **双基底**：`or` 可用于可恢复错误表达式（自动上抛通道）和可选值 `T?`。错误表达式成功时取成功值、失败时求值右侧兜底；`T?` 为 `Some` 时取载荷、`None` 时求值兜底。整体类型恒为成功/载荷类型 `T`。
2. **绑定**：可恢复错误表达式的兜底块隐式绑定 `e: E`（错误载荷）；可选值 `T?` 不绑定（`None` 没有载荷，块里写 `e` 报 `LX0206` 未定义名字）。兜底块未使用 `e` 时给 `W0130`，可直接用裸表达式（`or 0`）。
3. **实现**：sema 与 codegen 各自把 `OrElse` 展开成等价 `match` 再走既有路径——`match` 的代码生成一行未改，`or` 不是新控制流：

```text
match read_config(p) {
    Ok(v) => v,
    Err(e) => { println("读配置失败：" + e); Config::default() },
}
```

4. **诊断**：左侧不是可恢复错误表达式/可选值 `T?` 报 `LX0308`；兜底块类型与 `T` 不一致按 `match` 分支口径报 `LX0211`（文案「各分支类型不一致：期望 X，实际 Y」）。
5. **与自动上抛的分工**：可失败调用直接写就会向上传播（`T raise E` 函数；或外层用 `or`/`raise` 消化）；`or { }` 是「就地降级、不往上抛」，也不需要函数声明 `raise`——`fn main` 里可以直接用。

## 6.21 `expr catch (e) { … }`：panic 边界

`catch` 也是**后缀关键字**，绑住它前面整个表达式，右侧必须是块（与 `or` 同一条优先级规则）：

```lx
let cfg = load(path) catch (e) { println("崩了：" + e); Config::default() }
let n = { let t = read(path)?; parse(t)? } catch { 0 }
```

1. **语义**：左侧正常产出即取该值；左侧 panic 则由本层帧链降落垫接住，`lx_panicking` 复位后求值 `catch` 块，块值成为整体值。整体类型恒为左侧类型（左侧发散时取块类型）。
2. **绑定**：`catch (e)` 绑 `e: str`（panic 载荷文本，直接借用 GC 根 `lx_panic_msg`，不复制）；不需要载荷就写 `catch { }`，不产生绑定。`catch (_)` 等价于省略，`lx fmt` 归一成不带绑定。
3. **实现**：语句表达式里挂一个 `lx_unwind_frame` + `lx_setjmp`，只有 `catch` 分支入口复位 `lx_panicking`、记 `lx_panic_note`；结果槽在 `setjmp` 之前声明、两条路径都「先赋值再读」，不需要 `volatile`。左侧体里的 `return` / `break` / `?` 照常作用于外层函数与循环，`lx_unwind_top` 连本层一起退掉。
4. **诊断**：块类型与左侧不一致报 `LX0306`；绑定名与外层重名报 `LX0312`（不做静默遮蔽）；`catch` 后面不是块、或左侧跨 `.await` 报 `LX0305`（帧不能跨挂起点，跨了就报错、提示把 `catch` 收进 `async` 块内部）。
5. **与 `or` 的分工**：`or` 处理**类型上**的可恢复错误/`None`（值通道），`catch` 处理**运行时** panic（控制通道）。`f() or { 0 }` 接不住 `f` 里的 panic，`f() catch { 0 }` 也接不住 `f` 的自动上抛/`raise`。详见错误路径设计稿 §4.4。

## 6.22 Unicode 字符串口径（S7）

`char`、`str` 的索引与「按字符」类方法统一到 Unicode 码点口径，设计细节见《流星语言 Unicode 字符串设计 v1》。

| 位置 | 口径 |
|---|---|
| `char` | 32 位 Unicode 标量值（C 侧 `uint32_t`），`char as u32` 即码点；`u8 as char` 无损升，`char as u8` 报 `LX0235` |
| `b'x'` | 字节字面量，类型 `u8`（`'x'` 仍是 `char`） |
| `s[i]` | 第 `i` 个 UTF-8 **字节**，类型 `u8` |
| `s.chars()` | `Iter<char>`，按码点惰性切；materialize 用 `.collect()` 得 `Vec<char>`；坏字节与代理区码点替换成 U+FFFD |
| `s.lines()` | `Iter<str>`，按 `\n` 切、行尾 `\r` 去掉，末尾换行不产空行（`"a\n"` → 1 段）；materialize 用 `.collect()` |
| `s.split(sep)` | `Iter<str>`，从左到右非重叠切、保留空段、空分隔符按码点边界切（首尾各补空段）；materialize 用 `.collect()` |
| `s.len_chars()` | 码点个数（`s.len()` 仍是字节数） |
| `s.to_bytes()` | `Vec<u8>` |
| `str::from_chars(v)` | 把 `Vec<char>` 按 UTF-8 编码拼回 `str` |
| `s.to_upper()` / `s.to_lower()` | Unicode 简单大小写映射（一码点对一码点，不做 `ß`→`SS`） |
| `c.to_uppercase()` / `c.to_lowercase()` | 同上，单码点版本 |
| `c.is_uppercase()` / `c.is_lowercase()` | 「在映射表里存在反向映射」近似 Rust 的大小写属性 |
| `c.is_whitespace()` | Unicode `White_Space`（25 个码点） |
| `s.trim()` 系列 / `split_whitespace()` | 同上空白集，按码点跳、不切半个字符 |
| `s.trim_matches(f)` 系列 | `f: fn(char): bool`，按码点跳 |
| `s.split("")` / `splitn(n, "")` | 按码点边界切，首尾各补空段（对齐 Rust） |

1. **为什么 `s[i]` 是 `u8`**：`str` 的存储是 UTF-8 字节缓冲，下标按字节是唯一 O(1) 的定义；返回 `char` 会逼着运行时对非 ASCII 做解码或悄悄截断。要字符就显式 `chars()`，代价写在调用点上。
2. **大小写表**：`crates/lx/src/unicode_case_tbl.c.in` 由 UnicodeData 生成，`to_upper` / `to_lower` 各一张 `{lo, hi, delta}` 连续区间表（1383 / 1392 对映射压成 670 / 659 条），二分查表后按码点重编码；表用 `include_str!` 内嵌，未被调用时链接器整段丢弃。
3. **空白集**：`core/str.lx` 的 `core_is_ws_cp` 与 codegen 的 `lx_ws_cp` 同一份判定（11 个条件覆盖 25 个码点），`core` 覆盖内建时两边行为必须逐字节一致，由 `tests/core/unicode_str.lx` 与 `tests/shadow_std` 对拍钉住。
4. **排序与比较不用改**：UTF-8 的字节序等于码点序，`lx_str_cmp` 按字节比较的结果与按码点比较一致。
5. **破坏性变更**：`char` 从 8 位扩到 32 位、`s[i]` 从 `char` 变 `u8`、`chars()` 从 `Vec<u32>` 变 `Vec<char>`、`split("")` 从整串一段变按码点切。v0.76 之前的代码需要按上表逐处调整。

# 7. 语句

## 6.23 热重载快照模块 `lx::hot`

`lx::hot` 是开发环境热重载的通用状态编码层，源文件位于 `core/hot.lx`，但只注入为 `lx::hot`（不暴露 `core::hot`）；`lx` 与 `core` 同为保留模块根（用户定义 `lx`/`lx::…` 报 `LX0295`）。模块提供 wire 编解码与资源 ID 抽象；当前编译器通过 `#[derive(Hot)]` 自动生成结构体/枚举的字段编解码（热构建的根状态可达类型自动推导与描述符化在热重载设计稿 M2 后续落地，应用无需手写字段遍历代码）。

- **TLV 线协议**（全部小端）：值帧 `kind:u8, len:u32, payload[len]`；`object`/`seq`/`set`/`map` 的 payload 以 `count:u32` 开头，`object` 字段记录为 `name_len:u16, name_utf8, value`，`map` 记录为 `key:value`，`enum` 为 `variant_len:u16, variant_utf8, payload:value`，`option` 空载荷表示 `None`、内层值帧表示 `Some`；`kind` 常量见 `TAG_NULL`..`TAG_REF`。
- **`Encoder`**：`null`/`from_bool`/`from_i64`/`from_u64`/`from_f32`/`from_f64`/`from_str`/`from_bytes` 构造标量值；`object`/`seq`/`set`/`map` 构造容器并用 `put_*`/`push_*`/`put_entry` 填充；`none`/`some`/`variant`/`reference` 构造可选值、枚举变体与对象图引用；`to_bytes` 输出完整值帧。
- **`Decoder`**：`new(&[u8])` 校验帧边界并复制 payload；标量读取 `as_bool`/`as_i64`/`as_u64`/`as_f32`/`as_f64`/`as_str`/`as_bytes`（校验 `TAG_BYTES`，类型不符/截断 `raise HotError`）/`as_ref_id`，容器读取 `len`/`is_empty`/`field`（按字段名线性扫描并跳过未知字段，缺失返回 `None`）/`has_field`/`index`/`entry`，以及 `variant_name`/`variant_payload`、`option_some`/`option_value`；类型不符/截断/越界统一 `raise HotError`。
- **快照外壳**：`encode_snapshot(value)` 写出 `SNAPSHOT_MAGIC`（`LXHOT001`）+ `FORMAT_VERSION` + 值帧；`decode_snapshot(raw)` 校验 magic/version 并返回值帧字节。
- **外部资源**：`pub copy struct ResourceId`（`new`/`id`/`eq`）与 `ResourceRegistry`（`new`/`register(kind, name)`/`lookup`）；快照只记录资源 ID，宿主在恢复时按 ID 重新绑定窗口/PTY/LSP 等外部句柄。
- **运行库**：`lx_hot_f32_bits`/`lx_hot_f32_from_bits`/`lx_hot_f64_bits`/`lx_hot_f64_from_bits` 为内嵌 C 运行时的 `static inline` 位模式转换 helper，供 `Encoder`/`Decoder` 通过 `extern fn` 调用（随公共头进入每个 split 单元）。
- **兼容规则**：字段按 UTF-8 名字而非位置匹配，新增字段缺失时由恢复方使用默认值，未知字段由 `Decoder::field` 扫描时跳过；同名但类型不兼容由 `expect_kind`/标量读取报 `HotError`，由宿主回滚旧模块。
- **`#[derive(Hot)]` 自动编解码**：为非泛型具名 `struct`/`enum` 生成 `lx_hot_encode(&self): Encoder`、`lx_hot_decode(&Decoder): T raise HotError`、`lx_hot_to_bytes(&self): Vec<u8>`（带 `encode_snapshot` 头）与 `lx_hot_from_bytes(&[u8]): T raise HotError`，同时实现 `lx::hot::HotState`（`hot_to_snapshot` / `hot_restore`）供框架运行时泛型持有根状态；`HotState` 由 `lx::hot` 提供，依赖包内可直接 `use lx::hot::HotState`。支持 `bool`/全部整数宽度/`f32`/`f64`/`char`（编码为 `u64` 码点、缺失默认 `'\0'`）/`str`/`ResourceId`/`Option<T>`/`Vec<T>`/`Set<T>`/`Map<K,V>`、元组 `(A, B, …)` 及已派生 `Hot` 的具名类型；其中 `Vec<u8>` 特化为 `TAG_BYTES` 原生字节帧（一次复制整段字节，不逐元素展开为 `seq`）以保持快照紧凑、恢复线性；`struct` 编码为 `object`（字段名），枚举编码为 `variant`（unit 变体载荷 `null`、tuple 变体载荷 `seq`、struct 变体载荷 `object`）。解码同名字段按类型还原；缺失字段对数值/`bool` 补零、`str` 补 `""`、容器补空、`Option` 补 `None`、`ResourceId` 补 ID 0，具名字段缺失报 `HotError`；字段类型变化、非法载荷个数与未知枚举变体一律报 `HotError`。泛型、元组结构体及未支持字段类型报 `LX0311`。

## 6.24 同步原语 `core::sync`

`core/sync.lx` 提供无显式生命周期的同步并发原语，全部通过 `use core::sync::…` 引入；无显式生命周期标注，统一采用「GC 托管可共享句柄 + 作用域 Guard 自动解锁」模型（运行时实现见设计规范 §17.9）：

- **`Mutex<T>`**：`new(v: T): Mutex<T>`、`blocking lock(&self): &mut T`、`try_lock(&self): (&mut T)?`、`is_locked(&self): bool`。锁定期间 `try_lock` 返回 `None`。
- **`RwLock<T>`**：`new(v)`、`blocking read(&self): &T`、`blocking write(&self): &mut T`、`try_read(&self): (&T)?`、`try_write(&self): (&mut T)?`。只读 Guard 不可修改被保护值（`LX0204`）。
- **`Condvar`**：`new()`、`wait(g: &mut T): &mut T`、`wait_until(g, cond: fn(&T): bool): &mut T`、`wait_until_timeout(g, timeout_ms: i64, cond: fn(&T): bool): &mut T`、`notify_one()`、`notify_all()`。`wait*` 均完成「释放锁 → 睡眠 → 重新加锁」后返回同一把锁的 Guard；`wait_until` 在循环中重新检查谓词直至成立；`wait_until_timeout` 超时后仍持锁返回，调用方需再次检查谓词。
- **`Once`**：`new()`、`call_once(f: fn mut())`；内部互斥门保护，闭包 panic 时门自动解锁且 `done` 不置位，可重试。
- **`OnceLock<T>`**：`new()`、`set(v: T): bool`、`is_set(): bool`、`get(): &T`、`with_or_init<R>(init: fn(): T, access: fn(&T): R): R`。`with_or_init` 慢路径在互斥门内串行执行 `init` 并置位，保证并发下 `init` 严格只执行一次；`init` panic 时未置位（`is_set()` 为 `false`）并可重试，`access` 在锁外执行、其 panic 不回滚已写入值。
- **原子类型**：`AtomicBool`、`AtomicI8`/`AtomicI16`/`AtomicI32`/`AtomicI64`、`AtomicU8`/`AtomicU16`/`AtomicU32`/`AtomicU64`，提供 `new`/`load`/`store`/`swap`/`compare_exchange`/`fetch_add`/`fetch_sub`/`fetch_and`/`fetch_or`/`fetch_xor`/`is_lock_free`；内存序用 `MemOrder { Relaxed, Acquire, Release, AcqRel, SeqCst }`。`compare_exchange(expected, new, succ, fail)` 返回旧值（等于 `expected` 表示成功）。

**作用域 Guard 与清理**

1. `Mutex::lock`、`RwLock::read`/`write`、`Condvar::wait*` 的引用返回值被编译器标记为同步 Guard；`try_lock`/`try_read`/`try_write` 经 `match Some(g)`（含守卫分支）或 `or { ... }` 解包得到的绑定同样是 Guard。
2. `let` 绑定与 `match` 模式绑定所在作用域退出（含 `return`/`break`/`continue`/`panic` 展开与错误路径）时自动执行解锁；未取到锁（`None`）或重复解锁为空操作。
3. Guard 不能复制/移动/存储（`Vec`/结构体/数组/全局）、不能作为普通函数实参（`Condvar::wait*` 的参数移交除外）、不能被闭包或 `spawn_thread` 捕获、不能作为函数返回值或块尾值带出，统一报 `E0510`。允许 `*g` 解引用、字段访问与方法调用；只读 Guard 写入按 `LX0204`。
4. 锁和条件等待方法是 `blocking fn`：async 上下文直接调用报 `E0520`，应改走 `spawn_blocking`；`try_*` 与 `Condvar::notify_*` 不阻塞。

**内建与运行库**：语义检查与代码生成通过 `lx_sync_builtin_*` 内建完成锁/条件变量/OnceLock/原子操作与 `Condvar::wait_until_timeout` 所需的毫秒时钟；运行时内嵌 `lx_sync_obj`（pthread mutex/读写计数 + payload）、Guard header 与常驻 GC 根表，跨线程共享句柄复制安全。

## 6.25 正则表达式 `core::regex`

正则作为**编译器/核心标准库能力**提供，不引入独立 `packages/regex` 包（语法与语义细则见 `docs/design/流星语言正则表达式设计-v2.md`）。

1. **字面量**：表达式起始位置写 `/pattern/flags`，词法层用「前一个记号能否结束表达式」判定 `/` 是正则还是除法：标识符/字面量/`)`/`]`/`}`/`?` 后的 `/` 是除法，其余位置（`=`/`(`/`,`/语句开头等）开始正则。`//` 与 `/*` 始终是注释，因此不能写空正则字面量（用 `/(?:)/` 或 `Regex::compile("")`）。模式不跨行，转义 `\/` 和字符类 `[...]` 内的 `/` 不结束字面量；结束 `/` 后连续 ASCII 字母是标志，重复或未知标志报 `LX1011`。
2. **编译期校验**：解析器调用 Rust 校验器（`crates/lx/src/regex_literal.rs`）检查模式语法/标志，出错报 `LX1011` 并把模式内字节偏移映射到源码（`字面量起点 + 1 + 偏移`）；合法字面量降级为 `core::regex::regex_literal(pattern, flags)` 调用表达式，无 `raise` 效应，不需要调用方 `or`/`catch`。运行时由 `core/regex.lx` 的同语法解析器再解析（两套错误偏移/文案一致）。
3. **类型与标志**：字面量类型为 `core::regex::Regex`，sema 单名类型 `Regex` 自动解析到它（用户同名类型优先）；`i` 为 ASCII 大小写不敏感，`m` 让 `^`/`$` 匹配行首/行尾，`s` 让 `.` 包含 `\n`，`g` 只影响 `replace`（有 `g` 全部替换，无 `g` 首处）；`exec`/`test` 每次从头匹配、无 JS `lastIndex` 状态，`find_all` 总是全部匹配。
4. **模式语法 v1**：字面量、`.`、`^`/`$`、`\b`/`\B`、字符类/范围/否定类、`\d`/`\w`/`\s` 及大写反向类（均为 ASCII 定义）、交替 `|`、捕获组 `(...)`、非捕获组 `(?:...)`、量词 `* + ? {m} {m,} {m,n}` 与惰性后缀 `?`。不支持环视、反向引用、原子组/占有量词、内联标志 `(?i)`、Unicode 属性类 `\p{...}`。上限：括号嵌套 64、捕获组 64、单量词上界 1024、NFA 指令 32768（超限报错/动态返回 `RegexError`）。
5. **匹配语义与 API**：按 Unicode 码点解码（非法 UTF-8 字节按 U+FFFD 单字节推进），结果 `RegexMatch { start, end, text, groups }` 的 `start`/`end` 是 UTF-8 字节偏移且落在码点边界；`RegexGroup { matched, start, end, text }`；最左优先，Pike VM 有序线程按 pc 去重，线性时间无回溯（`(a+)+$` 不卡死）；零宽匹配 `find_all`/`replace` 按码点推进并在末尾最多记录一次，`split`/`splitn` 跳过零宽分隔符。方法：`Regex::compile(pattern)`、`Regex::compile_flags(pattern, flags)`（失败 `raise RegexError { offset, message }`，`describe()` 得 `"偏移 N: 消息"`）、`pattern()`、`flags()`、`is_global()`、`escape(text)`、`test(text)`、`exec(text): RegexMatch?`、`find_all(text)`、`find_all_limit(text, limit)`、`replace(text, replacement)`、`replace_all(text, replacement)`、`split(text)`、`splitn(text, limit)`；替换模板支持 `$0`/`$1`/`${12}`/`$$`，替换文本保留 UTF-8 字节。
6. **工具链**：`lx fmt` 将正则字面量作为 opaque literal 保留原文（不把内部 `//` 当注释、不改写转义）；Linc `syntax.lx` 将 `/pattern/flags` 整体按字面量着色，除法与注释不回归；Linc `search.lx` 迁移到 `core::regex`（逐行匹配、码点列换算、整词过滤、零宽过滤与替换行为保持）。

## 7.1 `let`

```lx
let x = 1
let name: str = "Liuxing"
let mut count = 0
let Point { x, y } = p
let _ = may_fail()
```

- 必须初始化；`mut` 表示变量可重新赋值（与 TYPE 的 Unique 无关）。
- 模式解构即部分移动，规则见 §5.1 第 3 条。
- `_` 是**显式丢弃**：右侧照常求值、副作用照常发生，但 `_` 不产生绑定、不进借用表，也不触发 §7.1 的丢弃告警。
- 语句位置裸丢弃可恢复错误表达式/可选值 `T?`（直接丢弃可能失败调用的返回值）给 `W0121`，只告警不阻断；`if`/`match`/块作语句时值类型由各分支拼出，不在告警范围。落地记录见错误路径设计稿 §7。
- 行内豁免：丢弃语句同一行末尾写 `// ok-to-drop: <原因>` 可压掉 `W0121`；原因限 `cleanup`/`error-slot-taken`/`no-channel`/`logging` 四值（非法原因报 `W0123`），判据文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍（`W0124`），`no-channel` 要求同文件有上报调用作补偿（缺了报 `W0126`），单文件豁免超过 3 处报 `W0125`。落地记录见错误路径设计稿 §7。

## 7.2 `defer` 与 `errdefer`

```lx
let f = open("data.txt")
defer f.close()
errdefer remove_partial("data.tmp")
```

1. `defer` / `errdefer` 的参数必须是调用表达式，返回类型为 `()`（若可能失败，用 `or` 就地处理，不外抛）。
2. 同一作用域内多个 `defer` 按逆序执行；多个 `errdefer` 也按逆序执行；同层先全部 `defer` 再全部 `errdefer`。
3. `defer` 在正常退出、`return`、`break`、`continue`、自动上抛/`raise`/`?` 早退与 `panic` 展开时都执行；`errdefer` 只在可恢复错误早退（自动上抛/`raise`/`?`）与 `panic` 展开时执行，正常块尾 / `return` / `break` / `continue` 不执行。
4. `panic` 按块作用域展开，逐层执行 `defer`、`errdefer` 与局部量析构；被 `catch` 接住就在那一层转成正常值（§6.21），没人接住则以退出码 101 终止（见 §13）。
5. `defer` / `errdefer` 体中不得借用返回值所依赖的对象；违反按借用冲突报错。
6. **v0 实现**：在作用域退出点求值调用表达式（变量取退出时的值）；清理发射序见 §6.10。`errdefer` 写在块外报 `LX0307`；返回值不是可失败 `T raise E`/可选值 `T?` 且块内没有可失败上抛/`?` 时告警 `W0122`。

## 7.3 赋值

```lx
count = count + 1
count += 1
```

- 赋值目标是 place（变量、字段、索引）；不是表达式，没有值。
- `&mut` 独占期内不得赋值给被借用的 place。

## 7.4 控制流

```lx
while i < 10 { i += 1 }

loop {
    if done() { break }
}

for x in 0..10 { print(x) }
for p in points { print(p.x) }
```

- `..` 为左闭右开区间，`..=` 为闭区间；区间类型为 `Range<T>` / `RangeInclusive<T>`，`for` 接受任何实现了 `IntoIterator` 的类型（数组、切片、`Vec`、区间）。
- `loop`/`while`/`for`（含作表达式的 `loop`）可写循环标签 `'name:`；`break 'name` / `continue 'name` 跳到对应具名循环，无标签时仍作用于最内层循环。标签在 `match` 臂内同样生效；未定义标签、同一嵌套循环链中重复定义活跃标签报 `LX0240`；带值 `break 'name 值` 只允许目标为 `loop` 表达式。跨层 `break`/`continue` 逐层执行中间块 `defer`、局部量 `drop`、GC 根/临时清理与 unwind 恢复，每层恰一次。字符字面量 `'x'` 与循环标签按单引号后是否紧跟闭引号消歧。
- `loop` 除非通过 `break` 退出，否则类型为 `!`。

# 8. 表达式

## 8.1 块值规则

1. 块的值 = 最后一条**未写分号**的表达式语句的值。
2. 写了分号、或最后一条是 `let`/`while`/赋值等语句时，块值为 `()`。
3. 函数体块的值必须与声明的返回类型一致；显式 `return` 优先。

```lx
fn abs(x: i32): i32 {
    if x < 0 { -x } else { x }     // if 作为块的最后表达式
}
```

## 8.2 `if` 与 `match` 作表达式

- `if` 作表达式时必须带 `else`，两分支类型必须一致；`else if` 可连续书写。
- `if` 作语句（无 `else` 或类型为 `()`）时不产生值。
- 代码生成把 `if` 值降级为 GNU 语句表达式：先声明同型临时变量，两个分支各自给块尾赋值，整体以该变量为值；`else if` 递归嵌套。
- `match` 是表达式，各臂类型一致，枚举必须穷尽。
- 分支体可以是单个表达式，也可以写块 `{ … }`；块尾未写分号的表达式是臂值（v0.18 代码生成已支持），块内可先 `let` 再给值。

## 8.3 调用与方法

- `f(a, b)`：调用函数值；实参按值传递（Copy/Share 复制，其余移动）。
- `v.push(x)`：等价于 `push(&mut v, x)`；`s.area()` 等价于 `area(s)`（按 `self` 形式决定借用）。
- `self` 形参三态：`self`（按值，Move）、`&self`（共享）、`&mut self`（独占）。
- 没有 `self` 的方法用 `Type::func(args)` 调用（关联函数）：`Point::new(1, 2)`、`Pair::new(1, 2)`。`impl Pair<T>` 的关联函数从实参推断 `T`（`Pair__i32_new`）；`p.new(...)` 这种写法报 LX0246。

## 8.4 索引与切片

```lx
let a = [1, 2, 3, 4, 5]
let first = a[0]
let mid = &a[1..4]        // &[i32]
let all = &a[..]          // &[i32]
let head = &a[..=2]       // &[i32]，含下标 2
let mut v: Vec<i32> = Vec::new()
v.push(1)
let tail = &v[1..]        // &[i32]
let mut m: Map<i32, i32> = Map::new()
m.insert(1, 10)
let one = m[1]            // i32：按值拷出，键不存在则 panic
```

- 索引越界 panic；切片区间越界 panic（`lo > hi` 或 `hi > len`）。
- 切片是 `{ void *data, int64_t len }` 胖指针；`&v[..]` 不复制元素，指向原缓冲区。
- `T` 可为标量、struct、enum、数组元素或 `Vec` 元素。
- 切片支持 `s[i]`（返回元素左值）、`s.len()`、`s.is_empty()`、`for x in s`。
- `&mut [T]` 专有方法：`s.fill(x)`（写满，要求元素可复制）、`s.swap(i, j)`（交换两个元素，带越界检查）。
- 持有 `&v[..]` / `&mut v[..]` 期间对 `v` 调用 `push` 或直接写 `v[i]` 报 LX0217（扩容会让切片悬空）。
- `&mut [T]` 已支持：`let s = &mut a[..]` 后可 `s[i] = x`、作为 `&mut [T]` 形参传递、从函数返回；切片再切片同样可用。
- `Map<K, V>` 也支持下标：`m[k]` 的下标是**键**（类型须是 K，键类型不符报 LX0211），取出来的是**值**（类型 V，按值拷出，与 `Vec` 下标同口径）。键不存在时 panic——走语言的 panic 通道（会照常跑 `defer`/`drop`，`catch` 落地后可接住），消息里指向 `get`（要 `(&V)?`）与 `get_or`（要默认值）两条正路。v1 只支持读：`m[k] = v` 报 LX0203，写入用 `insert`，就地改用 `get_or_insert` / `get_mut`。
- `Map`/`Set` 的键类型资格：整数 / `char` / `bool` / `str` / 浮点直接可用；
  具名的 `copy struct` / `copy enum`（含泛型具体实例与元组结构体）要同时满足三条——**Copy**（`copy struct` / `copy enum`：
  键按值存进表、插入序账本里再存一份，带 `drop` 会双重析构；泛型声明可写 `copy struct Pair<T>`，但具体类型实参须逐个可复制）、
  **Eq**（相等语义，`==` 对结构体本就要求它）、**Hash**（`impl Hash for T { fn hash(&self, seed: u64): u64 }`）。
  缺哪条报 `LX0313`；泛型参数尚未具体化（如 `Pair<T>`）报 `LX0313`。
  泛型类型支持**具体实例**作键（手写 `impl<T: Eq> Eq for Pair<T>` / `#[derive(Eq, Hash)]` 均可），trait 满足判定按具体实例 impl 键与泛型 impl 参数界限共同核验；
  元组结构体支持 `#[derive(Eq, Hash)]` 与位置构造 `Pair(a, b)`（字段在 C 侧映射为 `f0`/`f1`）；
  不可变借用 / 切片 / 元组不作键。
  键的哈希转调 `T_hash`、相等转调 `T_eq`（只有 `impl Ord` 时相等走 `lx_ord_<T>` 判零）。
  标量与 `str` 自带内建 `hash` 方法（`fn hash(&self, seed: u64): u64`），写 `impl Hash` 时把
  seed 往下传给字段的 `hash`；纯数据聚合也可以直接 `#[derive(Hash)]`（§3.1，声明期展开成等价的
  `impl Hash`）；浮点键按位混合（`1.5` 与 `1.0` 不同桶）。
  「相等的键必须哈希相同」是**契约**、编译器不验证，v1 也不做运行期一致性检测；违反会让 `get`
  找不到已插入的键（表坏掉但不崩）——见《Map/Set 键设计 v1》。

## 8.5 结构体与枚举构造

```lx
let p = Point { x: 1.0, y: 2.0 }
let q = Point { x, y }              // 字段名省略
let s = Shape::Circle(p, 1.5)
let o = Some(3)
```

- `copy struct` 与普通 struct 构造语法相同。
- 元组结构体（`struct Pair(i32, i32)`）用位置构造 `Pair(1, 2)`，字段访问写 `p.0`、`p.1`；泛型元组结构体从实参或期望类型推断类型实参。
- 枚举变体用 `Type::Variant`；泛型枚举的具名字段变体从期望类型或字段初值推断类型实参。

## 8.6 运算符优先级（由低到高）

| 层级 | 运算符 | 结合性 |
|---|---|---|
| 1 | `\|\|` | 左 |
| 2 | `&&` | 左 |
| 3 | `==` `!=` `<` `<=` `>` `>=` | 仅一层，不做链式比较 |
| 4 | `\|` | 左 |
| 5 | `^` | 左 |
| 6 | `&` | 左 |
| 7 | `<<` `>>` | 左 |
| 8 | `+` `-` | 左 |
| 9 | `*` `/` `%` | 左 |
| 10 | `as` | 左 |
| 11 | `-` `!` `&` `&mut` `*`（一元） | 右 |
| 12 | 调用、索引、字段、`?` | 左 |

`a < b < c` 是语法错误，必须写成 `a < b && b < c`。

# 9. 模式匹配

```ebnf
pattern      = "_"
             | literal
             | range_pattern
             | ident                       // 绑定
             | path "::" ident [ "(" patterns ")" | "{" field_pats "}" ]
             | ident [ "(" patterns ")" | "{" field_pats "}" ]   // 变体短写（大写开头，规则 5）
             | "(" patterns ")"
             | pattern "|" pattern ;       // 或模式
range_pattern = "..=" range_bound
              | range_bound "..=" range_bound ;
range_bound   = [ "-" ] INT
              | CHAR ;
patterns     = pattern { "," pattern } ;
field_pats   = ident [ ":" pattern ] { "," ident [ ":" pattern ] } ;
```

规则：

1. 枚举 `match` 必须穷尽：所有变体覆盖，或含 `_` / 绑定兜底。
2. 绑定默认按值（移动）；`&` 模式产生借用。
3. 或模式各分支必须绑定同名同类型变量。
4. 不允许不可反驳模式出现在 `let` 以外的位置以外的地方（`let` 中允许，冲突时报错）。
5. 变体短写：`match` 臂里可省略枚举名，直接写变体名——`Row`、`Text(s)`、`Rect { w, h }`，
   枚举由**被匹配值类型**给出。首字母大写才按变体解析（小写与 `_` 开头仍是绑定）。
   解析是纯类型驱动的：被匹配值不是枚举、或该枚举没有这个变体，报 `LX0209`；
   不做「全局变体名唯一匹配」那类猜测，也没有隐式的名字引入。短写与全名可混用。
   构造位置（`let k = Row`、`f(Row)`）不在范围内，仍要求全名。
6. 范围模式：闭区间 `lo..=hi` 匹配 `lo <= 值 <= hi`，半开区间 `lo..hi` 匹配
   `lo <= 值 < hi`，开上界 `lo..` 匹配 `值 >= lo`，无下界 `..hi` 匹配 `值 < hi`、`..=hi`
   匹配 `值 <= hi`。仅支持整数类型与 `char`；边界必须是整数/字符字面量（整数可带负号、可带
   与目标类型一致的后缀），不得超出目标类型范围；闭区间下界大于上界报错，半开区间下界大于
   等于上界报错；无符号类型禁止负边界。范围模式至少需要一个边界（裸 `..` 不是模式）、只允许
   出现在 `match` 分支中（包括嵌套位置与 `|` 组合），不引入绑定，需要值时用 `as` 绑定；额外
   条件用 `if` 守卫。按源码顺序匹配，第一命中生效；标量 `match` 不做穷尽性检查。暂不支持浮点范围。
7. 泛型具名结构体模式：匹配值类型为 `S<Args>` 时，按 `S` 声明的泛型形参顺序把 `Args` 代入字段类型
   （递归替换嵌套泛型，如 `Outer<i32>` 的 `inner: Boxed<T>` 得 `Boxed<i32>`），再把替换后的字段类型
   用于字面量/绑定/借用检查；支持 `..`、嵌套模式、`match`/`let`/`if x is 模式`，跨模块写限定路径
   `m::S { ... }` 时按解析后的结构体键匹配。字段缺失、未知字段、结构体类型不符分别沿用 `LX0241`、
   `LX0208`、`LX0241`，字段类型替换后字面量模式不符报 `LX0211`。`let` 对 `&T`/`&mut T` 做元组或结构体
   解构时先解引用再读取字段（与 `match` 一致）。

示例：

```lx
match shape {
    Circle(_, r) => 3.14159 * r * r,
    Rect(a, b) => (b.x - a.x) * (b.y - a.y),
}
```

范围模式示例：

```lx
match n {
    ..=0 => "nonpositive",
    1..=4 => "small",
    5..=8 => "mid",
    _ => "big",
}
```

# 10. 模块与可见性

1. 文件即模块：`mod foo;` 依次查找 `foo.lx` 与 `foo/mod.lx`。
2. 目录根为 `main.lx`；`mod` 声明显式声明子模块。
3. 路径：`crate::a::b::Item`、`self::`、`super::`。
4. `use std::str` 引入名字，可 `as` 重命名；`pub use path;` / `pub use path as Name;` 以当前模块的公开路径单项重导出函数/struct/enum/trait/常量/类型别名（目标必须 `pub`，否则 `LX0277`；别名不泄漏原名，原定义路径仍可用且类型/符号身份一致；不做 glob）。
5. 可见性：默认私有；`pub` 可加在 item、字段、变体上；`pub(all)` 把 struct 全部字段 / enum 全部变体的具名字段
   展开成 `pub`（只允许这两个位置）；其它 `pub(...)` 形态（`pub(crate)`/`pub(super)`）不做，报 `LX0297`。
6. 顶层 `let mut` 为全局可变量，默认线程受限（DESIGN §24.5）；`const` 必须常量求值。
   **实现现状（v0.79）**：顶层 `const` 已落地，按**编译期折叠 + 按值内联**实现——`const` 不占
   存储位置、不产生常量符号，每个使用点展开折叠好的值（天然 split 安全，也不需要 GC 根）。
   初值白名单与 codegen `const_fold` 同一张：字面量、常量引用（含前向引用，按依赖不动点求值）、
   无载荷变体、一元 `-`/`!`、数值/布尔二元运算、数值 `as`、元组/定长数组（含 `[x; n]`）、
   结构体字面量、变体构造 `Enum::Variant(...)` / `Enum::Variant { … }`。调用、下标、字段访问、
   块、闭包、取地址一律 `LX0370`；类型含指针/容器/借用同样 `LX0370`（这些值需要存储与析构）。
   顶层 `let` / `let mut` 为**可寻址全局变量**（v0.81）：不新增 `static` 关键字，`let` 只读、`let mut` 可变，
   落真实静态存储，自 v0.81 起可寻址并跨函数共享——初值可为任意运行期表达式，按其实例对其他全局的
   直接引用做拓扑排序（允许前向引用；循环依赖报 `LX0373`），在普通 main / async main / 测试驱动执行
   用户代码前由 `lx_init_globals()` 初始化一次；初始化完成前访问由运行期 initialized 标志 panic 兜底。
   `&G` / `&mut G` 返回静态槽的稳定地址；`let` 全局写入、`&mut` 借用与 `&mut self` 方法报 `LX0204`；
   Vec/Map/Ptr/Future/非 Copy struct 等 Move 类型不能从全局按值移出，报 `LX0374`（只允许字段/下标/
   方法/借用访问），Copy/Share 类型可按值读。借用 `&T`、切片、`Future`、Unit/Never 等不能作静态槽，
   复用 `LX0372`（语义改为「全局变量类型非法」）。GC 在初始化开始前登记所有可能含托管指针的槽为根并
   每轮扫描；不可变全局初始化后可跨线程读，`let mut` 全局归属初始化线程，其它线程访问 panic。
   模块沿用 mangle 与 `pub` 规则；`lx test` 每个测试独立进程看到全新初始化，`--split` 下初始化函数与
   存储只定义一次。

**实现现状（C10 v1）**：第 1、2 条已落地——`mod NAME;` 依次查找同目录的 `NAME.lx`、`NAME/mod.lx`（路径相对**声明它的那个文件**），
入口文件之外的依赖自动加载；找不到报 `LX0270`，循环引用报 `LX0271`。展开在文本层完成并附带来源映射，
因此诊断仍按原文件名与行号呈现。第 3 条的 `crate::`/`self::`/`super::` 前缀未实现（限定名按最后一段解析）。
第 4 条做到解析、存在性校验与模块作用域名字绑定：`use a::b;` 校验 `b` 是否存在（否则 `LX0272`），绑定名按当前模块作用域参与名字解析（签名阶段即可用），`as` 重命名沿用既有 `use ... as` 语义。
**实现现状（v1.51）**：`pub use` 单项重导出已落地——收集并解析函数/struct/enum/trait/常量/类型别名（支持链式重导出），校验目标必须为 `pub`（否则 `LX0277`）、同模块导出名重复或与已有项冲突报 `LX0231`、未解析/循环重导出报 `LX0272`（循环诊断列出引用链）；重导出别名不泄漏原名、原定义路径仍可用，`pub use` 自身在本模块绑定短名；modnames 将重导出解析到定义处规范键后改写，前端缓存接口指纹纳入 `is_pub`（MAGIC 升至 `LXFEC011`/`LXFEZ011`），`lx doc` 输出公开重导出条目。
第 5 条的可见性未强制：`pub` 可写、被忽略（trait 已按模块作用域解析并校验 `pub` 可见性，见 §4.3 第 11 条）。命名空间扁平，模块内顶层项摊平到全局，跨模块同名会冲突（trait 自 v0.97 起除外）。

# 11. 内建项

| 名称 | 类型 | 说明 |
|---|---|---|
| `LX_PKG_VERSION` | `str`（编译期常量） | 当前包 `lx.toml` 的 `[package] version`；在展开阶段注入所属包的根模块，子模块按裸名向上查找，各依赖包各自取自己的版本；入口包可由 `-D PKG_VERSION=...` 或 `LX_DEFINE_PKG_VERSION` 覆盖（恒 `str`，依赖包不受影响，入口包 `{ pkg = "version" }` 同步）；引用了但清单未写 `version` 且没有覆盖时报 `LX0292` |
| `LX_PKG_NAME` | `str`（编译期常量） | 当前包 `lx.toml` 的 `[package] name`；入口包可由 `-D PKG_NAME=...` 或 `LX_DEFINE_PKG_NAME` 覆盖（恒 `str`，入口包 `{ pkg = "name" }` 同步）；引用了但清单未写 `name` 且没有覆盖时报 `LX0292` |
| `LX_OS` | `str`（编译期常量） | 目标操作系统 `macos` / `windows` / `linux` 等（`--target` > `LX_TARGET` > 宿主，别名归一化） |
| `LX_ARCH` | `str`（编译期常量） | 目标架构，如 `aarch64` / `x86_64` |
| `LX_TARGET` | `str`（编译期常量） | 目标 `os-arch`，如 `macos-aarch64` |
| `LX_<KEY>`（自定义） | `str` / `i64` / `bool`（编译期常量） | 由包 `lx.toml [consts] <KEY>` 声明字面量或 `env` / `git` / `date` / `pkg` 规则，并可由 `[consts.<os>]` 按目标 OS 覆盖/补充；也可由 `-D <KEY>=<VALUE>` 或环境 `LX_DEFINE_<KEY>` 全局提供/覆盖（`-D` > 环境 > `[consts.<os>]` > `[consts]`）；只在被引用时注入并求值，缺值报 `LX0292`，键名/规则非法报 `LX0278` |
| `print` | `fn(T) where T: Display` | 输出，**不换行**；多个实参按顺序拼接，不加分隔 |
| `println` | `fn(T) where T: Display` | 输出并在末尾加一个换行；无参 `println()` 只输出换行 |
| `panic` | `fn(str): !` | 终止进程，打印信息 |
| `assert` | `fn(bool, str)` | 条件不成立时 panic |
| `len` | 方法 `.len(): usize` | 数组、切片、`Vec`、`str` |
| `is_empty` | 方法 `.is_empty(): bool` | 切片、`Vec`、`str` |
| `to_string` | `fn(T) where T: Display: str` | 把值转成 `str`；模板插值使用 |

**v0 口径：** `len` 只保留方法形式 `.len()`，不再提供自由函数 `len(x)`；`print`、`println` 以**只读**方式使用实参，不移动、不消耗——`print(a)`、`println(a)` 之后 `a` 仍然可用。`a.len()` 也可以放在循环条件里。

预置类型：`T?`（`Some`/`None`；底层为内部枚举 `Option<T>`，用户代码不再写 `Option<T>`/`Option::Some`/`Option::None`）、`Range<T>`、`str`、`Vec<T>`。旧的预置 `Result<T, E>` 已移除；可恢复错误用函数签名上的 `T raise E` 表示，用户可自行定义任意错误类型或同名类型。

`T?` 等价于 `enum T? { Some(T), None }`，v0 已纳入代码生成，可直接用 `match` 解构：

```lx
match v.pop() {
    Some(x) => println(x),
    None => println(0),
}
```

| 方法 | 签名 | 说明 |
|---|---|---|
| `unwrap_or` | `fn(self, T): T` | 空时返回给定的默认值；默认值先求值 |
| `unwrap_or_else` | `fn(self, fn(): T): T` | 空时调用闭包/函数生成默认值 |
| `expect` | `fn(self, str): T` | 空时 panic，消息必须写明原因 |
| `is_some` / `is_none` | `fn(&self): bool` | 只读判断，不移动 |

**v0 不提供裸 `unwrap`**：直接调用报 LX0250，避免把“可能为空”隐式变成 panic 点；需要断言时用 `expect("原因")`。

可恢复错误用 `T raise E` 声明；错误值直接 `raise`，调用点直接写就会自动上抛，或用 `or { … }` 就地处理：

```lx
fn get(n: i32): i32 raise str {
    if n < 0 { raise "bad" }
    n + 1
}

fn plus(a: i32, b: i32): i32 raise str {
    let x = get(a)
    let y = get(b)
    x + y
}
```

旧 `Result<T, E>` / `Result::Ok` / `Result::Err` 与 `Result` 的 `?` 已硬切移除（报错并给改写建议）：成功值直接返回，错误用 `raise`；`?` 只保留给可选值 `T?`；`match`/`or` 的解构写法见错误路径设计稿 v2。

## 11.1 `Vec<T>`（v0 纳入）

`Vec<T>` 是 GC 管理的可增长数组，句柄为 Unique（只可移动）。

```lx no-run
// 设计草案：`Vec::new()` 的局部类型推断未实现，当前需 `let mut v: Vec<i32> = Vec::new()`（LX0252）

let mut v = Vec::new()
v.push(1)
v.push(2)
let n = v.len()
let first = v[0]
let last = v.pop()          // i32?
let slice = &v[..]          // &[i32]
```

| 成员 | 签名 | 说明 |
|---|---|---|
| `Vec::new` | `fn(): Vec<T>` | 空数组 |
| `Vec::filled` | `fn(usize, T): Vec<T>` | 长度 + 初值（每个元素是 `x` 的副本）；要求 `T: Copy`，不满足报 LX0249（core 提供） |
| `Vec::from_fn` | `fn(usize, fn mut(usize): T): Vec<T>` | 长度 + 下标闭包（第 `i` 个元素是 `f(i)`）；元素不必 Copy，`n == 0` 不调用闭包（core 提供） |
| `push` | `fn(&mut self, T)` | 追加；触发扩容时可能分配 |
| `pop` | `fn(&mut self): T?` | 尾部弹出 |
| `len` | `fn(&self): usize` | 元素数 |
| `[i]` | `fn(&self, usize): &T` | 越界 panic |

规则：`push`/`pop` 需要 `&mut self`，与已存在的元素借用冲突；`Vec` 扩容会搬移元素，因此持有 `&v[i]` 或 `&v[..]` 期间不得 `push`，由借用检查器按 §5.2 第 7 条拦截。元素搬移只发生在缓冲区扩容，与 GC 的非移动性无关（GC 从不移动对象）。

v0 代码生成的实际实现见 §6.8 与 §6.9：`Vec::new`、`push`、`pop`、`len`、`is_empty`、`clear`、下标、`for` 与切片 `&v[..]` / `&mut [T]` 已落地；`pop` 返回的 `T?` 可直接 `match`。

标准库（`open`/`close`/`read` 等）不在本文范围。

# 12. 数值与运算语义

1. 无符号整数默认 `u32`，有符号默认 `i32`；上下文可决定字面量类型。
2. 整数溢出在 debug 与 release 下均 panic（确定性优先）；显式环绕用 `wrapping_add` 等方法。
3. 除零 panic；整数除法向零截断；`%` 符号跟随被除数。整数 `/` 与 `%` 的除数为零时运行期 panic（`整数除法: 除数为零`），有符号 `MIN / -1` 与 `MIN % -1` 运行期 panic（`整数除法: 溢出`），均走 `lx_panic_raise`（可 `catch` 捕获，未捕获退出码 101）；整数 `%` 是 C 整数取余。浮点 `/` 与 `%` 不做除零/溢出检查：浮点 `/` 遵循 IEEE-754，浮点 `%` 走 libm 的 `fmod`（结果符号跟随被除数，与 C 的 `fmod` 同口径）。
4. 移位：右操作数必须小于位宽，否则 panic；有符号右移为算术移位。
5. 位运算仅对整数，`bool` 用 `&&`/`||`/`!`。
6. 浮点遵循 IEEE-754：`NaN != NaN`，`+0.0 == -0.0`；浮点可比较、可 `==`，但不实现 `Eq`，因此不能用在要求 `Eq` 的泛型位置。
7. 比较仅对 Copy 标量、`str`、引用、浮点、以及实现了 `Eq` 的类型（浮点参与 `==` 靠 IEEE 规则，不满足 `Eq` 约束）。
8. `str + str` 表示拼接，返回新 `str`，分配新缓冲；`str` 的 `len` 与比较均按**字节**处理，`< <= > >=` 按字节字典序。
9. `str` 的范围切片 `s[lo..hi]` 返回 `str`，不复制底层字节；`lo`/`hi` 按字节计并要求 `0 <= lo <= hi <= s.len`。
10. **统一数值提升**：算术（`+ - * / %`）、大小比较（`< <= > >=`）、相等（`== !=`）三类二元运算，两侧按同一张表取**共同类型**。规则如下：
    1. 同型不动：`i32 + i32` 还是 `i32`，`f32 + f32` 还是 `f32`；
    2. 整数与单一浮点类型混合 → 该浮点类型（`i32 + f64` 得 `f64`、`i32 + f32` 得 `f32`；整数转浮点走 C 的常规转换，`i64` 超过 2^53 会丢精度）；
    3. **`f32` 与 `f64` 混合不提升**：运算、比较、赋值、传参、返回一律报 `LX0211`（两侧的浮点精度不同），要求显式 `as`；
    4. 两侧同为整数且**同符号** → 取宽的那个（`i16 + i32` 是 `i32`，`u8 + u32` 是 `u32`）；同宽时 `isize`/`usize` 优先（同族内换名字不改 C 表示：`isize` 与 `i64` 都是 `int64_t`，`usize` 与 `u64` 都是 `uint64_t`）。

    **符号混合不提升**：`i32` 与 `u32`、`i64` 与 `u64` 一律报 `LX0211`，要求显式 `as`。C 里 `-1 < 1u` 是 false，这类静默转换是 bug 温床，宁可多写一个 `as`。

    无后缀字面量**跟随对面**类型落地：左侧是字面量就先算右侧（`1 + 2.5` 的 `1` 是 `f64`、`1 + x` 里 `x: u8` 时 `1` 是 `u8`、`1 + x` 里 `x: f32` 时 `1` 是 `f32`），否则右侧跟随左侧（`u8 + 1` 的 `1` 是 `u8`、`2.5f32 + 1` 的 `1` 是 `f32`）。字面量范围仍按整数落地类型检查（`u8 + 300` 报 `LX0304`）；浮点溢出按 IEEE-754 得 `inf`。

    结果类型就是共同类型；窄类型（`i8`/`i16`/`u8`/`u16`）的结果按自身宽度回绕，与 `as` 同口径（`200u8 + 200u8` 是 `144`，不是 `400`）。提升只发生在单个运算节点上，链式表达式按左结合逐级提升（`1 + 2 + 3.5` 是 `3 + 3.5` → `6.5`，不会把整条链回溯成浮点）。

# 13. 错误处理

1. 无 checked exception；`panic` 走帧链展开（见 §6.10 与《错误路径设计 v1》§2）。
2. 可恢复错误走 `T raise E`：错误值用 `raise e`，可失败调用默认自动上抛（编译期沿调用链传播，调用点可用 `or` 就地消化）；错误类型 `E` 可为任意类型，函数签名需声明 `raise E`。
3. `T?` 用 `match`、`or` 或 `?`（`?` 于 `T?` 返回 `None`）。
4. `panic` 按块作用域展开，逐层执行 `defer`/`errdefer` 与局部量析构，最后以退出码 101 终止进程。
5. **分配失败**：运行时先触发一次 GC 重试，仍失败则 `panic("out of memory")` 终止。v0 不把内存失败做成可恢复错误，理由见 §16。

# 14. 编译流程与入口

```text
lx check  file.lx           # 只做词法/语法/类型/借用检查
lx build  file.lx --c out.c # 生成 C 源文件
lx run    file.lx           # 生成、调用 cc 编译、运行
lx fmt / lx doc             # 后续
```

入口：`fn main()`，无参数，返回 `()`（退出码 0）或 `raise str`（成功退出码 0；错误向 stderr 打印 `error: <msg>` 并以退出码 1 结束，普通与 `async fn main` 一致）。

流水线（对应 DESIGN §21）：

```text
Source → Lexer → Parser → AST
       → Type Checker → Capture Analysis → Borrow Checker
       → Lifetime Inference → Escape Analysis
       → HIR → MIR → 优化 → C Backend
   ⇒ C 源文件 + GC 描述符 + Root Slot + Safepoint 插入 ⇒ cc
```

# 15. 与 DESIGN.md 的对应

| DESIGN 决议 | 本文落点 |
|---|---|
| 返回类型 `:`（§2.2） | §3.1 `fn_decl`、§3.3 `closure` |
| Auto 捕获（§3.1） | §6.2 捕获表 |
| Promote（§4.1） | §6.3 提升 |
| 统一 `fn(...)`（§5.1） | §4.2 |
| Call（§5.2） | §8.3 调用规则 |
| Shared Environment（§6） | §4.1 `Share` 类别与 §6.4 |
| Transitive Capture（§7） | §6.2 末行 |
| Field-level Borrowing（§8.1） | §5.2 第 5 条 |
| Single Contiguous Environment（§9.1） | §6.3 第 1 条 |
| 无捕获退化（§10） | §4.2 第 2 条、§6.5 |
| P1-01 唯一句柄（§24.1） | §4.1 Unique 类别、§6.4 |
| P1-02 `fn mut`（§24.2） | §4.2 |
| P1-03 提升即移动（§24.3） | §6.3 第 2 条 |
| P1-05 顶层可变量（§24.5） | §3.1 `global_let`、§10 第 6 条 |
| P1-06 `defer`（§24.6） | §7.2 |
| P1-09 线性返回（§24.9） | §6.4 第 3–5 条 |
| Non-moving Precise GC（§13） | §5.4、§13 第 5 条 |

# 16. 已确认决议

§16 原列六项待确认事项已按推荐值确认，记录如下。决议优先于正文中的描述性文字；实施时如遇冲突，以本表为准。

| 编号 | 决议 | 落点 |
|---|---|---|
| D-01 | 分配失败先 GC 重试一次，仍失败 `panic("out of memory")` 终止；不提供可恢复的 `OutOfMemory` | §13 第 5 条、DESIGN §24.7 |
| D-02 | `Vec<T>` 纳入 v0，句柄 Unique，`push`/`pop` 需 `&mut self`，扩容期间禁止持有元素借用 | §4.1、§11.1 |
| D-03 | 分号可选；块值取最后一条未写分号的表达式语句 | §2.5、§8.1 |
| D-04 | `if`/`match` 可作表达式；`if` 作表达式必须带 `else` 且两分支同型 | §8.2 |
| D-05 | 泛型采用单态化；v0 不做 `dyn Trait`，所有分派静态解析 | §4.3 |
| D-06 | 返回引用而参数中有多个引用时直接报错 `LX0202`，不提供生命周期标注 | §5.3 第 3 条 |

对上表的说明：

- **D-01** 改变了 DESIGN 原文“转成可捕获 `OutOfMemory`”的说法。改的理由：可捕获内存失败要求每个分配点携带错误通道，在没有 unwind 的 C 后端会污染所有内部接口；v0 用终止换实现简洁，恢复能力留到引入 unwind 或 allocator 返回码之后。
- **D-02** 的副作用是 `Vec` 必须在 `Unique` 语义下参与借用检查；扩容搬移元素与 GC 的非移动性不冲突，后者只保证对象地址稳定。
- **D-06** 是去掉生命周期标注的代价：这类签名在 Rust 里需要显式标注，Liuxing v0 选择拒绝而不是引入标注语法。需要跨多引用的场景改用 `self` 方法或返回 GC 句柄。

剩余的**设计空白**（非本条决议范围）见 `DESIGN.md` §24.8 与本文未覆盖的标准库、FFI、线程同步部分。实现进度见仓库根的 `PROGRESS.md`。

# 17. 附录 B：诊断码表

词法 `LX0xxx`、语法 `LX1xxx`、语义 `LX2xxx`。下表为 M2 已实现的语义码，新增码只能往后追加，不复用。

| 码 | 含义 | 章节 |
|---|---|---|
| LX0201 | 使用已移动的值 | §5.1 第 4 条 |
| LX0202 | 返回引用但参数中有多个引用 | §5.3 第 3 条 |
| LX0203 | 这里不是可赋值/可借用的位置 | §5.1 |
| LX0204 | 不可变变量被赋值或可变借用（缺 `let mut`） | §5.2 |
| LX0205 | `copy` 声明的字段/变体含不可复制类型 | §4.1 第 4 条 |
| LX0206 | 未定义的名字 | §4.3 |
| LX0207 | 未知类型 | §4.3 |
| LX0208 | 类型没有该字段 | §4.3 |
| LX0209 | 枚举没有该变体 | §4.3 |
| LX0210 | 参数个数不匹配 | §4.2 |
| LX0211 | 类型不匹配 | §4 |
| LX0212 | 构造时缺少字段 | §4.3 |
| LX0213 | 构造时字段不存在 | §4.3 |
| LX0214 | 借用的数据被修改 / 闭包参数类型无法推断 | §5.2、§4.2 |
| LX0215 | （保留：可变借用需要可变变量） | §5.2 |
| LX0216 | 冲突借用：`&mut` 借用存续期间读取同一位置 | §5.2 第 1、2、6 条 |
| LX0217 | 借用存续期间移动或改写同一位置 | §5.2 第 2、7 条 |
| LX0218 | （保留：`fn mut` 被复制） | §4.2 第 4 条 |
| LX0219 | （保留：私有字段访问） | §10 |
| LX0220 | 类型上没有该方法 | §4.3 第 3 条 |
| LX0221 | 运算符类型不符 | §9 |
| LX0222 | `..` 的函数式更新基值类型不是目标结构体 | §3.3 |
| LX0223 | 函数返回类型不符 | §3.4 |
| LX0224 | `?` 用于非可选值 `T?`（可恢复错误请用自动上抛/`or`） | §12 |
| LX0225 | （保留：原「裸 `dyn Trait` 只能写成 `&dyn Trait`」限制已解除，裸 `dyn Trait` 现为拥有式 trait object） | §4.3 第 10 条 |
| LX0226 | 枚举变体的函数式更新暂不支持 | §3.3 |
| LX0227 | 该类型不能用于 `for` 迭代 | §8.4 |
| LX0228 | `*` 作用于非引用 | §5.2 |
| LX0229 | 下标 / 数组重复次数不是编译期整数（或不是正整数） | §4.1、§9 |
| LX0230 | 该类型不能下标访问 | §9 |
| LX0231 | 名字重复定义（含同模块重复声明 trait、trait/impl 方法类型参数与泛型参数重名、`pub use` 导出名重复或与同模块已有项冲突） | §10、§4.3 |
| LX0232 | 函数/方法参数缺少类型 | §2 |
| LX0234 | 结构体变体必须用花括号构造 | §4.3 |
| LX0235 | 非法 `as` 转换 | §4.4 |
| LX0236 | `if` 产生值但缺 `else` | §8.2（D-04） |
| LX0238 | `Vec` 或 trait 类型实参个数不对（含给非泛型 trait 写实参） | §4.1 / §4.3 第 12 条 |
| LX0239 | 数组长度不是编译期整数（或不是正整数） | §4.1 |
| LX0240 | `break`/`continue` 不在循环内，或循环标签未定义/重复，或带值 `break` 不指向 `loop` 表达式 | §7.4 |
| LX0241 | 元组模式形状不匹配；`for i, v in` 双绑定要 2 个值而范围只给 1 个 | §8.3 |
| LX0242 | 变体模式的字段个数不对 | §8.3 |
| LX0243 | `self` 出现在方法外 | §4.3 |
| LX0244 | 该类型不是 Copy/Share，不能直接比较 | §4.4 |
| LX0245 | 调用了非函数类型 | §4.2 |
| LX0246 | 该类型上不能调用方法 | §4.3 |
| LX0247 | 类型未实现 `Display`（不能 `print`/`println`） | §4.3 第 5 条 |
| LX0248 | 保留（原计划用于 `Eq` 专用报错，实际复用 LX0244） | — |
| LX0249 | 泛型约束不满足（含泛型 trait 实参约束）/ `impl` 或约束里的 trait 未定义 | §4.3 v0 口径 / 第 12 条 |
| LX0250 | 代码生成不支持或明确拒绝的构造（裸 `unwrap`、非 Copy 的 `fill` 等） | §6.8/§18 |
| LX0251 | 代码生成无法处理该语句或表达式（复杂模式、无法推断类型等） | §18/M3.4 |
| LX0252 | 泛型 struct/enum 的实参无法从字段初值、变体载荷或期望类型推断 | §6.7/M3.6–M3.7 |
| LX0253 | `impl` 未提供 trait 声明的关联类型，或 `dyn Trait` 缺少必需的关联类型绑定（如 `dyn IntoIterator` 未写 `Item = …`） | §4.3 第 7 条 / 第 10 条 |
| LX0254 | 绑定了 trait 上不存在的关联类型 / `Self::Item` 不是当前 trait 的关联类型 | §4.3 第 7 条 |
| LX0255 | 关联类型绑定的类型（含回落默认绑定）不满足 trait 声明的界限，或 trait 泛型实参不满足参数自身约束 | §4.3 第 7 条 / 第 12 条 |
| LX0256 | `impl` 缺少 trait 要求的必需方法（无默认体） | §4.3 第 5 条 |
| LX0257 | `impl` 方法签名与 trait 声明不一致（含方法类型参数个数/约束、`async`/`blocking` 修饰不一致） | §4.3 第 5 条 / 第 13 条 / 第 14 条 |
| LX0258 | `impl` 出现 trait 未声明的方法 | §4.3 第 5 条 |
| LX0259 | trait 继承关系成环 | §4.3 第 8 条 |
| LX0261 | `impl` 缺少父 trait 的实现 | §4.3 第 8 条 |
| LX0262 | 泛型参数的多个约束都声明了同名方法或同名关联类型（或 `&dyn Trait` 的多个父 trait 声明同名方法），无法确定调用/投影目标 | §4.3 第 9 条 / 第 10 条 |
| LX0263 | `dyn Trait` 的 trait 未定义，或是不支持 trait object 的内建 trait（支持 `Display`/`Eq`/`Hash`/`Ord`/`IntoIterator`，其余内建 trait 仍报此码） | §4.3 第 10 条 |
| LX0264 | trait 不满足对象安全（接收者不是 `&self`/`&mut self`、签名含裸 `Self`、声明了泛型方法、父 trait 不满足），或 `dyn Trait` 重复绑定同名关联类型 | §4.3 第 10 条 / 第 13 条 / 第 14 条 |
| LX0301 | `async` 方法暂不支持 trait 声明中方法自身带类型参数的泛型 async 方法，以及内建类型（含 `Vec`/`Map`/`Set`）上的 async 方法（v1.54 起泛型 async fn 与泛型 impl async 方法已支持） | §16.1 / §4.3 第 14 条 |
| LX0302 | `async` 与 `blocking` 同时标记 | §17.5 / §4.3 第 14 条 |
| E0520 | async 上下文直接调用 blocking 方法（含 blocking trait 方法） | §17.5 / §4.3 第 14 条 |
| LX0260 | 不支持自由函数 `len(x)`，要求改用 `x.len()` | §11.2 |
| LX0270 | 找不到 `mod NAME;` 对应的模块文件 | §10 |
| LX0271 | 模块循环引用 / 嵌套过深 | §10 |
| LX0272 | `use` 路径无法解析（没有同名函数、类型或常量），或 `pub use` 目标未解析/形成循环重导出 | §10 |
| LX0273 | `use ... as 别名` 暂未实现 | §10 |
| LX0277 | 跨模块访问私有项，或 `pub use` 目标不是公开项 | §10、§4.3 |
| LX0304 | 整数字面量超出目标类型范围 | §4.1 第 5 条 |
| LX0305 | `catch` 缺块，或 `catch` 的左侧跨 `.await` | §6.21 |
| LX0306 | `catch` 块的值类型与左侧表达式不一致 | §6.21 |
| LX0307 | `errdefer` 用在块外 | §6.10/§7.2 |
| LX0312 | `catch (e)` 的绑定名与外层已有变量重名 | §6.21 |
| LX0311 | `#[derive(...)]` 对泛型类型或元组结构体仅支持 Eq/Hash，其余派生不支持 | §3.1 |
| LX0313 | `Map`/`Set` 的键类型不合格（缺 Copy / Eq / Hash，或不是标量） | §8.4 |
| LX0314 | `impl Hash` 的 `hash` 方法签名不对（要 `fn hash(&self, seed: u64): u64`） | §8.4 |
| LX0315 | `#[derive(Hash)]` 的字段不支持派生哈希 | §3.1 |
| LX0370 | 顶层 `const` 的初值不是编译期可求值表达式（或类型含指针/容器/借用，不能按值内联） | §10 第 6 条 |
| LX0372 | 全局变量类型非法（借用 / 切片 / Future / Unit/Never / 拥有式 trait object 等不能作静态全局存储） | §10 第 6 条 |
| LX0373 | 全局变量初始化形成循环依赖 | §10 第 6 条 |
| LX0374 | 不能从全局变量按值移出非 Copy 类型的值 | §10 第 6 条 |
| LX1011 | 正则字面量模式语法/标志错误，或正则字面量未闭合 | §2.4、§6.25 |
| LX1012 | 无返回值的函数写了 `return ()`（或带括号的 unit 字面量）；请直接写 `return` | §6.1 |
| LX0410 | `[bundle]` 配置错误：未知字段/类型不对、缺 `[package] version`、name/identifier 非法 | 24.build §24.2 |
| LX0411 | `[bundle]` 目标平台不是宿主（交叉打包） | 24.build §24.2 |
| LX0412 | 打包图标/资源不存在，或扩展名/尺寸不受支持 | 24.build §24.2 |
| LX0413 | 打包所需外部工具找不到（hdiutil/codesign/makensis/appimagetool 等） | 24.build §24.2 |
| LX0414 | 外部打包工具执行失败或产物未生成 | 24.build §24.2 |
| LX0415 | `post_build` 钩子命令无法启动或返回非零 | 24.build §24.2 |
