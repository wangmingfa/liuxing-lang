# 流星语言 UDP 组播与广播设计 v1

> 补全 `core::net::UdpSocket` / `AsyncUdpSocket` 的广播与组播选项。基础 UDP 集见
> 《流星语言网络 UDP 与 Unix domain socket 设计 v1》。

## 1. 背景与目标

UDP 基础集（bind/connect/send/recv/send_to/recv_from/close）已落地；实际局域网/本机多播
场景还需要广播开关、IPv4/IPv6 组播组成员管理、组播回环与 TTL 配置。本稿定义这批 socket
选项的 API、校验与运行时实现，保持同步/异步两套 UDP 类型口径一致。

## 2. 方案比较

- **A. 只补 `set_broadcast` 与 IPv4 组播加入/退出**：最小，但 IPv6 组播与 TTL/回环不可配，
  很快还要补第二批，接口形态容易分叉。
- **B. 对齐 Rust std 的 UDP 选项子集（推荐）**：提供 `set_broadcast`、IPv4/IPv6 的
  `join_multicast_*` / `leave_multicast_*`、`set_multicast_loop_*`、`set_multicast_ttl_*`；
  不引入 `SocketAddr`/新类型，全部是现有 fd 上的同步方法（同步与异步 UDP 类型都可用）。
- **C. 暴露通用 `setsockopt` 内建**：灵活但把平台常量、结构体布局和裸内存暴露给语言层，
  与现有 `core::net` 的强类型封装不一致，且难以做参数校验与跨平台统一。

**结论：选 B。** 覆盖面够用（广播、IPv4/IPv6 组播加入退出、回环、TTL），API 与 Rust std
一致，运行时仍封装在双平台 C 运行时内。

## 3. 接口与语义

`UdpSocket` 与 `AsyncUdpSocket` 都提供以下方法（均为同步 `Result<(), str>`，已关闭时分别返回
`Err("UdpSocket: 已关闭")` / `Err("AsyncUdpSocket: 已关闭")`）：

| 方法 | 底层选项 | 参数与校验 |
| --- | --- | --- |
| `set_broadcast(enable: bool)` | `SO_BROADCAST` | true 允许发送广播地址数据报 |
| `join_multicast_v4(group: str, interface: str)` | `IP_ADD_MEMBERSHIP` | `group` 必须是 IPv4 字面量；`interface` 空串表示 `INADDR_ANY`，否则必须是 IPv4 字面量 |
| `leave_multicast_v4(group: str, interface: str)` | `IP_DROP_MEMBERSHIP` | 同 `join_multicast_v4` |
| `set_multicast_loop_v4(enable: bool)` | `IP_MULTICAST_LOOP` | 控制本机回环 |
| `set_multicast_ttl_v4(ttl: i32)` | `IP_MULTICAST_TTL` | TTL 必须在 `0..255`，否则 `Err("UdpSocket: 组播 TTL 必须在 0..255")`（异步前缀 `AsyncUdpSocket`） |
| `join_multicast_v6(group: str, interface_index: i32)` | `IPV6_JOIN_GROUP` | `group` 必须是 IPv6 字面量；`interface_index` 必须非负（0 表示默认接口） |
| `leave_multicast_v6(group: str, interface_index: i32)` | `IPV6_LEAVE_GROUP` | 同 `join_multicast_v6` |
| `set_multicast_loop_v6(enable: bool)` | `IPV6_MULTICAST_LOOP` | 控制 IPv6 组播回环 |
| `set_multicast_ttl_v6(ttl: i32)` | `IPV6_MULTICAST_HOPS` | TTL 必须在 `0..255`，否则同上固定错误 |

口径：

- 选项方法只做同步 `setsockopt`，不需要 `.await`；异步 socket 在 `bind(...).await` /
  `connect(...).await` 得到实例后直接调用，连接状态和 fd 与现有收发共享。
- IPv4/IPv6 地址必须是数字字面量，不走 DNS；非法地址返回
  `Err("udp_multicast: 组播地址必须是 IPv4 字面量")` /
  `Err("udp_multicast: 组播地址必须是 IPv6 字面量")`，IPv4 接口地址非法返回
  `Err("udp_multicast: 接口地址必须是 IPv4 字面量")`。
- `interface_index < 0` 返回 `Err("UdpSocket: 组播接口索引不能为负")`（异步前缀
  `AsyncUdpSocket`）。
- 系统调用失败返回运行时错误（沿用现有 `lx_net_err` / `lx_net_err_win` 的
  `选项名 失败 (...)` 文案）。

## 4. 运行时与 codegen

新增单个内建：

| 内建 | 签名 | 说明 |
| --- | --- | --- |
| `net_udp_option_fd` | `fn(i64, i64, i64, str, str): Result<(), str>` | `(fd, opt, ival, s1, s2)`；opt：1=广播、2=join v4、3=leave v4、4=loop v4、5=ttl v4、6=join v6、7=leave v6、8=loop v6、9=ttl v6 |

运行时 `lx_net_udp_option` 分别在 Windows 与 POSIX 分支实现：

- Windows：`InetPtonA` 解析地址，`IP_MREQ`/`IPV6_MREQ`，`setsockopt((SOCKET)fd, ...)`，
  错误走 `lx_net_err_win`；`IP_MULTICAST_LOOP`/`IP_MULTICAST_TTL` 用 `unsigned char`，
  IPv6 loop/hops 用 `int`。
- POSIX：`inet_pton` 解析地址，`struct ip_mreq`/`struct ipv6_mreq`，`setsockopt((int)fd, ...)`，
  错误走 `lx_net_err`。
- IPv4 地址缓冲 64 字节、IPv6 地址缓冲 128 字节，拒绝空串/超长串；IPv6 接口索引范围
  `0..=4294967295`。
- codegen 的 `net_udp_option_fd` 发射抽成独立方法 `gen_net_udp_option_builtin`，避免扩大
  `call_inner` 栈帧（此前 debug 下 lxui framework demo 会因栈溢出失败）。

## 5. 非目标

- `SO_REUSEADDR` / `SO_REUSEPORT` 已由后续 `SocketOptions` + `bind_with_options`
  落地（`core::net` 的 TCP/UDP/TLS 同步与异步监听；Windows 上 `reuse_port` 明确报错）；
- 不提供 `IP_MULTICAST_IF` / `IPV6_MULTICAST_IF` 指定发送出口接口（按系统路由表默认出口）。
- 不做组播源过滤（`IP_MSFILTER` / `MCAST_JOIN_SOURCE_GROUP`）。
- 不改 Unix domain socket 剩余边界（抽象命名空间、`SOCK_DGRAM`、`SCM_RIGHTS`、Windows AF_UNIX）。

## 6. 测试、示例与文档

- 离线回归 `tests/core/net_udp_options.lx`：广播/回环/TTL 成功路径、TTL 越界、IPv4/IPv6
  非法地址、负接口索引、关闭后拒绝，同步与异步 UDP 各覆盖一遍。
- 集成测试 `crates/lx/tests/net_udp_unix.rs` 新增离线回归用例，逐行断言固定错误文案；
  IPv4 回环加入/退出允许在无组播接口的平台返回 `Err`，只要求不崩溃。
- 示例 `examples/std/net_udp_options.lx`（同步）与 `examples/async/async_udp_options.lx`（异步）。
- 教程 17.16.4 / 19.9、SPEC v1.22、系统接口分层设计 v2 §6.3、现有 UDP/Unix 设计稿的范围说明
  与 `docs/tutorial/22.reference.md` 同步。
