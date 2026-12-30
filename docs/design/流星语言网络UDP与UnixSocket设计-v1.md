# 流星语言网络 UDP 与 Unix domain socket 设计 v1

> 状态：v1 已确认（2026-12-21）；阶段 1（`UdpSocket` / `AsyncUdpSocket`）、阶段 2（`UnixStream` / `UnixListener` / `AsyncUnixStream` / `AsyncUnixListener`）、阶段 3（`UnixDatagram` / `AsyncUnixDatagram`）、阶段 4（TLS over Unix socket）、阶段 5（HTTP over Unix socket）、阶段 6（HTTP/2 over Unix socket）、阶段 7（Linux 抽象命名空间 `@name`）、阶段 8（Unix socket 凭据 `peer_credentials` / 同步与异步 `SCM_CREDENTIALS`）与阶段 9 同步/异步 `SCM_RIGHTS`（`core::file::File` 句柄传递）已落地。承接《流星语言系统接口分层设计 v2》§6.2/§6.3，
> 补全 `core::net` 传输层剩余缺口：UDP（数据报）与 Unix domain socket（本机流式 IPC）。
> 本稿先定 API 边界与取舍，§9 的待确认项经作者拍板后再落地代码与文档。

## 1. 背景与目标

已落地：`TcpStream` / `TcpListener`（同步 L1）、`AsyncTcpStream` / `AsyncTcpListener`（L2 异步）、
异步 DNS resolver、TLS 客户端、HTTP/1.1 与 HTTP/2 客户端、事件驱动 fd waiter poller、
socket 选项小项。仍缺：

- `core::net` 只有 TCP，无 UDP；
- 无 Unix domain socket（本机 IPC / 本机服务，如后端与守护进程通信）。

目标：按现有 `core::net` 风格补上两类传输，同步（L1）与异步（L2）双口径，保持：

- 错误一律 `Result<_, str>`（无 panic 便利入口），超时返回 `Err("timeout")`，取消返回 `Err("cancelled")`；
- 长生命周期句柄进 `MustClose`：提供 `close(&mut self)`（幂等）与 `drop()` 兜底；未关闭触发 `W0101`；
- 异步 socket 复用现有全局 fd waiter poller 与 waker 唤醒，不阻塞 worker 线程；
- `.await` 仍受语句级约束（不能写进 `while` / `if` 等嵌套位置），API 设计不逼迫用户在循环内 await。

## 2. 范围与非目标

**本稿范围（首批）：**

- 同步 `UdpSocket` + 异步 `AsyncUdpSocket`（bind/connect/send/recv/send_to/recv_from/close/drop）；
- 同步 `UnixStream` / `UnixListener` + 异步 `AsyncUnixStream` / `AsyncUnixListener`；
- 阶段 3：同步 `UnixDatagram` + 异步 `AsyncUnixDatagram`（`bind`/`connect`/`unbound`/`send`/`send_to`/`recv`/`recv_from`/`close`）；
- 阶段 4：TLS over Unix socket（`UnixStream`/`AsyncUnixStream` 的 TLS/mTLS 升级，新增 `UnixTlsListener`/`AsyncUnixTlsListener`）；
- 阶段 5：HTTP over Unix socket（同步/异步 HTTP/1.1 客户端显式指定 Unix socket 路径，支持普通 HTTP 与 HTTPS over Unix、连接池与重定向）；
- 阶段 6：HTTP/2 over Unix socket（`core::http2` 多路复用客户端显式指定 Unix socket 路径，h2c prior knowledge 与 TLS ALPN h2、连接池按 socket 路径隔离、重定向沿用同一 socket）；
- 阶段 7：Unix socket 抽象命名空间（Linux `@name`，解析层同时接受首字节 `\0`；同步/异步 Unix stream/listener/datagram 与 TLS/HTTP/HTTP2 over Unix 全部复用同一路径解析；非 Linux POSIX 明确返回不支持错误）；
- 阶段 8：Unix socket 凭据（`PeerCredentials { pid, uid, gid }`；Linux `SO_PEERCRED` + `SO_PASSCRED`/`SCM_CREDENTIALS` 同步与异步消息凭据，macOS 等 BSD `getpeereid` 返回 uid/gid 且 pid=0；同步/异步 socket 的 `peer_credentials` 与 `set_passcred`/`recv_with_credentials`/`recv_from_with_credentials`）；
- 阶段 9：Unix socket 同步/异步 `SCM_RIGHTS` 文件描述符传递（最小 `core::file::File`，同步 `UnixStream`/`UnixDatagram` 与异步 `AsyncUnixStream`/`AsyncUnixDatagram` 的 `send_with_fd`/`send_to_with_fd`/`recv_with_fd`/`recv_from_with_fd`）；
- 对应运行时内建、codegen 返回类型、教程、回归测试与示例。

**明确不做（留待后续）：**

- UDP 组播（`IP_ADD_MEMBERSHIP` / IPv6 multicast）与广播开关（`SO_BROADCAST`）已由后续《流星语言 UDP 组播与广播设计 v1》落地；`SO_REUSEADDR`/`SO_REUSEPORT` 已由 `SocketOptions` + `bind_with_options` 落地（TCP/UDP/TLS 同步与异步监听，Windows `reuse_port` 明确报错）；
- UDP 的 `quiesce` 概念（数据报由内核立即排队发送，无应用层缓冲/半关闭）；
- `SOCK_DGRAM` 版 Unix 数据报已在阶段 3 落地，同步/异步消息凭据见 §4.10，同步/异步 `SCM_RIGHTS` 见 §4.11；
- Unix socket 在 Windows 的 `AF_UNIX` 首版实现（见 §3.4）；
- 新增 `SocketAddr` 通用地址类型（见 §3.2，首版返回元组）。

## 3. 关键取舍

### 3.1 UDP API 覆盖面

- **方案 A（推荐）**：完整基础集——`bind` / `connect` / `send` / `send_to` / `recv` / `recv_from`。
  对齐 Rust std 的 `UdpSocket` 使用习惯：服务端用 `bind` + `recv_from`/`send_to`；
  客户端可 `connect` 设默认对端后用 `send`/`recv`，交给内核过滤非对端来源，echo 客户端代码更短。
  同步/异步方法一一对应，运行时共用一套收发原语。
- **方案 B**：只做无连接的 `bind` / `send_to` / `recv_from`。API 更小，但所有客户端每次
  收发都得带目标/来源地址，`connect` 的内核过滤能力用不上，后续补时还得再加一辈方法。

**结论：采用方案 A。** 落地可分两笔：先 `bind` + `send_to` + `recv_from`（服务端闭环），
再补 `connect` + `send` + `recv`（客户端闭环），同一个分支内完成。

### 3.2 来源地址返回形态

`recv_from` 需要同时返回数据、来源 host 与 port。

- **方案 A（推荐）**：返回元组 `(Vec<u8>, str, i32)`，依次是数据、来源数字地址字符串、来源端口。
  host 统一以数字形式返回：IPv4 点分十进制，IPv6 用 `inet_ntop` 压缩形式（不带方括号、不带 scope id）。
  与 `core::http::parse_url` 的多返回值风格一致，不引入新公开类型与文档条目。
- **方案 B**：新增 `pub struct SocketAddr { pub host: str, pub port: i32 }`，返回 `(Vec<u8>, SocketAddr)`。
  更自描述，未来可承载 IPv6 scope id / 抽象命名空间；但首版两种传输都只需要 host+port，
  新类型要进教程、reference 与 22 章重生成，且现有 `TcpStream` 的 `peer_port`/`local_port`
  并未使用地址类型，引入后风格反而分叉。

**结论：采用方案 A。** 元组第二个位置未来如果换成 `SocketAddr` 也不破坏调用方解构习惯
（`let (data, host, port) = r?` 只需要同步改签名，已在文档中标注）。

### 3.3 数据报截断策略

`recv` / `recv_from` 带 `max: usize`（调用方给缓冲区上限）。

- **方案 A（推荐）**：统一显式报错。运行时先用 65535 字节临时缓冲读出完整数据报
  （UDP 理论最大载荷 65507 字节），实际长度 `len > max` 时丢弃该数据报并返回
  `Err("UdpSocket: 数据报超过 max 字节")`；`max > 65535` 按 65535 处理，`max == 0` 返回 `Err("UdpSocket: max 必须大于 0")` 且不消费数据报。
  POSIX 与 Windows 行为一致，不会出现「一端静默截断、一端报 WSAEMSGSIZE」。
- **方案 B**：按 POSIX `recvfrom` 直接截断（Rust std 的 `recv_from` 语义），Windows 需专门把
  `WSAEMSGSIZE` 当成「截断成功」处理才能拉齐，容易写错且丢数据无声。

**结论：采用方案 A。** 数据报本身受协议上限约束，读满 65535 的成本可控；显式报错便于测试与排障。

### 3.4 Unix domain socket 的平台范围

- **方案 A（推荐）**：POSIX（macOS / Linux）完整实现；Windows 首版由运行时统一返回
  `Err("UnixSocket: 当前平台不支持")`（类型、方法、编译全部存在，测试按平台分支）。
  避免把首版工期押在 Windows `AF_UNIX` / MinGW 头文件与 Win10 版本差异上，CI 也不会因
  Windows 行为差异挂掉。
- **方案 B**：POSIX 与 Windows 同批实现 `AF_UNIX`（`AF_UNIX` 需 Win10 1803+，MinGW 对
  `sockaddr_un` 的支持需现场验证；UTF-8 路径、超长路径与清理语义都要单独测）。

**结论：采用方案 A。** Windows `AF_UNIX` 另立单项（带待认领回写看板），不阻塞本批。

### 3.5 Unix socket 路径生命周期

- **方案 A（推荐）**：`UnixListener::bind(path)` 不自动删除已存在的路径——路径已存在（含陈旧
  socket 文件）时返回 `Err`（消息带系统原因）；`close()`/`drop()` 只关闭 fd，不 `unlink` 路径。
  与 Rust std 一致，避免误删普通文件或并发 bind 竞态。陈旧 socket 文件由调用方先自行删除。
- **方案 B**：`bind` 前自动 `unlink` 旧路径，或 `drop` 时自动删路径。方便但有误删风险
  （路径可能被替换成普通文件），且与 POSIX 其余工具行为不一致。

**结论：采用方案 A。** 文档与示例演示先清理旧路径再 bind；`path` 为空或超过平台
`sockaddr_un.sun_path` 上限（macOS 104 / Linux 108 字节）在系统调用前返回
`Err("UnixSocket: 路径过长")` / `Err("UnixSocket: 路径不能为空")`。阶段 3 的
`UnixDatagram::bind` / `AsyncUnixDatagram::bind` 沿用同一路径生命周期与校验口径；
`connect` / `send_to` 同样校验路径，但不创建本地路径。

## 4. 接口签名与语义边界

### 4.1 同步 `core::net::UdpSocket`

```text
pub struct UdpSocket { fd: i64, closed: bool, connected: bool }

impl UdpSocket {
    fn bind(host: str, port: i32): Result<UdpSocket, str>
    fn connect(host: str, port: i32): Result<UdpSocket, str>
    fn local_port(&self): Result<i32, str>
    fn set_timeout(&mut self, ms: i64): Result<(), str>
    fn send(&mut self, data: &[u8]): Result<(), str>
    fn send_to(&mut self, data: &[u8], host: str, port: i32): Result<(), str>
    fn recv(&mut self, max: usize): Result<Vec<u8>, str>
    fn recv_from(&mut self, max: usize): Result<(Vec<u8>, str, i32), str>
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}
```

语义边界：

- `bind(host, port)`：`host` 支持 IP 字面量与域名（与 `TcpListener::bind` 同一套解析）；
  `host` 为空串等价通配 `0.0.0.0`（UDP 专属便利；现有 TCP bind 仍拒绝空 host）；`port = 0` 由系统分配临时端口，
  用 `local_port()` 读取；`port < 0 || port > 65535` 返回 `Err("UdpSocket: 端口超出范围")`。
- `connect(host, port)`：创建未绑定的 UDP socket 并 `connect` 到默认对端（UDP connect 不发起网络
  握手，仅设内核默认对端并绑定临时本地端口，立即可返回）；`local_port()` 可读临时端口。
- `send` / `recv`：仅对已 `connect` 的 socket 有效；未 connect 时返回
  `Err("UdpSocket: 未 connect")`。`send` 一次发给一个数据报（单个数据报上限 65507 字节，超过直接返回
  `Err("UdpSocket: 数据报超过 65507 字节")`）；`recv` 每次返回一个完整数据报，超时返回 `Err("timeout")` 且 socket 可继续使用。
- `send_to(data, host, port)`：解析 `host`（支持域名）并向 `host:port` 发一个数据报。
- `recv_from(max)`：返回 `(数据, 来源 host 数字串, 来源端口)`；截断策略见 §3.3。
- `set_timeout(ms)`：同时设置读/写超时（`SO_RCVTIMEO`/`SO_SNDTIMEO`），`0` 表示不设；
  超时返回 `Err("timeout")`，超时后 socket 仍可用（与 `TcpStream::set_timeout` 口径一致）。
- 已关闭时所有收发/选项方法返回 `Err("UdpSocket: 已关闭")`；`close` 幂等（重复 close 返回 `Ok`）；
  `drop` 在未显式 close 时兜底释放 fd；类型因有 `close()` 进入 `MustClose`，漏 close 触发 `W0101`。
- IPv6：`bind("[::1]")` 不接受方括号，直接写 `"::1"`（与现有 TCP 口径一致）；双栈行为交给系统。

### 4.2 异步 `core::net::AsyncUdpSocket`

```text
pub struct AsyncUdpSocket { fd: i64, closed: bool, connected: bool }

impl AsyncUdpSocket {
    async fn bind(host: str, port: i32): Result<AsyncUdpSocket, str>
    async fn connect(host: str, port: i32): Result<AsyncUdpSocket, str>
    fn local_port(&self): Result<i32, str>
    async fn send(&mut self, data: &[u8]): Result<(), str>
    async fn send_to(&mut self, data: &[u8], host: str, port: i32): Result<(), str>
    async fn recv(&mut self, max: usize): Result<Vec<u8>, str>
    async fn recv_from(&mut self, max: usize): Result<(Vec<u8>, str, i32), str>
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}
```

语义边界：

- `bind`/`connect` 为 async 方法（与 `AsyncTcpListener::bind`/`AsyncTcpStream::connect` 风格一致，
  域名走异步 resolver 线程池，不阻塞首次 poll）；fd 在创建后置非阻塞。
- `send_to`/`connect` 的域名解析同样走异步 resolver 线程池；IP 字面量走快路径。
- `recv_from`/`recv` 经全局 fd waiter poller 等读事件，`send`/`send_to` 遇到 `EWOULDBLOCK`
  等写事件；`with_timeout` 取消只注销 waiter 并返回 `Err("cancelled")`，不关闭 socket，
  取消先于系统调用发生，因此数据报不会被读走；之后可继续 `recv`/`recv_from`。
- **不提供 `quiesce`**：UDP 无应用层发送缓冲，也没有半关闭语义；`close` 为同步幂等收尾，
  无需前置 `quiesce`（与 `AsyncTcpListener` 相同口径）；`quiesce` 不是「没来得及做」，
  而是本类型语义上不需要。
- 类型同样进 `MustClose`（有 `close()`），未关闭触发 `W0101`；`drop` 兜底释放 fd。
- 已知语言约束：`.await` 只能出现在语句顶层，循环反复收包必须把单轮写成独立 async 函数
  或由调用方组织；本类型不引入「.await 写在 while 条件/体内」的用法。

### 4.3 同步 `UnixStream` / `UnixListener`

```text
pub struct UnixStream { fd: i64, closed: bool }
impl UnixStream {
    fn connect(path: str): Result<UnixStream, str>
    fn send(&mut self, data: &[u8]): Result<(), str>
    fn recv(&mut self, max: usize): Result<Vec<u8>, str>
    fn shutdown(&mut self): Result<(), str>
    fn set_timeout(&mut self, ms: i64): Result<(), str>
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}

pub struct UnixListener { fd: i64, closed: bool }
impl UnixListener {
    fn bind(path: str): Result<UnixListener, str>
    fn accept(&mut self): Result<UnixStream, str>
    fn set_timeout(&mut self, ms: i64): Result<(), str>
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}
```

语义边界：

- 与同步 TCP 同口径：`send` 全量写、`recv(max)` 最多读 max 字节（空 `Vec` 表示 EOF/对端关闭）、
  `shutdown` 半关闭写方向、`set_timeout` 超时返回 `Err("timeout")` 且句柄可继续用。
- `UnixListener::bind(path)` 创建并 `listen`（backlog 沿用 TCP listener 的默认值）；
  路径已存在不自动删除，直接返回 `Err`；`accept` 返回已连接的 `UnixStream`；
  `set_timeout` 让 `accept` 超时返回 `Err("timeout")` 且监听器可继续 `accept`（POSIX 先 `poll`
  预等待，与 `TcpListener` 同实现）。
- 已关闭时方法返回 `Err("UnixStream: 已关闭")` / `Err("UnixListener: 已关闭")`；`close` 幂等。
- 路径校验：空路径 `Err("UnixSocket: 路径不能为空")`；长度超平台 `sun_path` 上限
  `Err("UnixSocket: 路径过长")`；Windows 上全部方法直接 `Err("UnixSocket: 当前平台不支持")`。
- 句柄进 `MustClose`（有 `close()`），未关闭触发 `W0101`。

### 4.4 异步 `AsyncUnixStream` / `AsyncUnixListener`

```text
pub struct AsyncUnixStream { fd: i64, closed: bool, quiesced: bool }
impl AsyncUnixStream {
    async fn connect(path: str): Result<AsyncUnixStream, str>
    async fn send(&mut self, data: &[u8]): Result<(), str>
    async fn recv(&mut self, max: usize): Result<Vec<u8>, str>
    async fn quiesce(&mut self): Result<(), str>
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}

pub struct AsyncUnixListener { fd: i64, closed: bool }
impl AsyncUnixListener {
    async fn bind(path: str): Result<AsyncUnixListener, str>
    async fn accept(&mut self): Result<AsyncUnixStream, str>
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}
```

语义边界：

- 与 `AsyncTcpStream`/`AsyncTcpListener` 完全同口径：`connect`/`send`/`recv`/`quiesce` 为 async，
  `quiesce().await` 后同步 `close()` 两段收尾（未 quiesce 就 `close` 返回
  `Err("AsyncUnixStream: 未完成 quiesce")`，`drop` 兜底释放 fd；`close` 幂等）；
  `AsyncUnixListener::accept` 取消/超时只注销 waiter、不关闭监听 fd，可继续 accept；
  接受连接设为非阻塞。
- 不提供 `recv_until` / `recv_body` / `recv_chunked` 等 HTTP 专用读取方法（Unix socket 首批不做
  HTTP 客户端集成）；需要时用 `recv` 自行拼接。
- 取消返回 `Err("cancelled")`、超时 `with_timeout` 返回 `Err("timeout")`，口径与 TCP 异步一致。

### 4.5 同步 `UnixDatagram` 与异步 `AsyncUnixDatagram`

```text
pub struct UnixDatagram { fd: i64, connected: bool, closed: bool }
impl UnixDatagram {
    fn bind(path: str): Result<UnixDatagram, str>
    fn connect(path: str): Result<UnixDatagram, str>
    fn unbound(): Result<UnixDatagram, str>
    fn send(&mut self, data: &[u8]): Result<(), str>
    fn send_to(&mut self, data: &[u8], path: str): Result<(), str>
    fn recv(&mut self, max: usize): Result<Vec<u8>, str>
    fn recv_from(&mut self, max: usize): Result<(Vec<u8>, str), str>
    fn set_timeout(&mut self, ms: i64): Result<(), str>
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}

pub struct AsyncUnixDatagram { fd: i64, connected: bool, closed: bool }
impl AsyncUnixDatagram {
    async fn bind(path: str): Result<AsyncUnixDatagram, str>
    async fn connect(path: str): Result<AsyncUnixDatagram, str>
    fn unbound(): Result<AsyncUnixDatagram, str>
    async fn send(&mut self, data: &[u8]): Result<(), str>
    async fn send_to(&mut self, data: &[u8], path: str): Result<(), str>
    async fn recv(&mut self, max: usize): Result<Vec<u8>, str>
    async fn recv_from(&mut self, max: usize): Result<(Vec<u8>, str), str>
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}
```

语义边界：

- 与 `UdpSocket`/`AsyncUdpSocket` 同口径：`bind` 绑定本地路径，`connect` 设置默认对端后
  `send`/`recv` 只与该对端通信，`unbound` 创建未绑定 socket（只做 `send_to`；对端
  `recv_from` 看到的来源路径为空串）。未 `connect` 时 `send`/`recv` 返回
  `Err("UnixDatagram: 未 connect")`（异步前缀为 `AsyncUnixDatagram`）；已关闭时返回
  `Err("UnixDatagram: 已关闭")` / `Err("AsyncUnixDatagram: 已关闭")`，`close` 幂等。
- `recv_from` 返回 `(Vec<u8>, str)`：来源路径字符串，未命名来源为空串（不新增 `SocketAddr` 类型）。
- 截断策略同 UDP：`max == 0` 返回 `Err("UnixDatagram: max 必须大于 0")`；数据报超过 `max`
  丢弃并返回 `Err("UnixDatagram: 数据报超过 max 字节")`；空数据报返回空 `Vec<u8>`。
- 路径规则同 §3.5：空路径 / 过长 / 已存在路径分别返回 `UnixSocket: 路径不能为空` /
  `UnixSocket: 路径过长` / 系统 `UnixSocket bind` 错误；`close`/`drop` 不删除 socket 文件。
- 异步构造中 `bind`/`connect` 为 async（`unbound` 为纯本地同步构造）；`send`/`send_to`/`recv`/
  `recv_from` 走 fd waiter poller 读写等待，`with_timeout` 取消只注销 waiter、不关闭 fd、
  不消费数据报，之后可继续收发；无 `quiesce`（数据报无半关闭）。同步 `set_timeout` 超时返回
  `Err("timeout")` 且句柄可继续用；异步同样不提供 `set_timeout`。
- Windows 上全部构造返回 `Err("UnixSocket: 当前平台不支持")`（与流式 socket 一致）。
- 句柄进 `MustClose`（有 `close()`），未关闭触发 `W0101`。

### 4.6 TLS over Unix socket（阶段 4）

不新增流类型：`UnixStream` / `AsyncUnixStream` 增加私有 `tls` 会话句柄字段，TLS 握手后
`send`/`recv`/`shutdown`/`quiesce`/`close`/`drop` 自动走 TLS 路径；未启用 TLS 时保持原
AF_UNIX 行为不变。服务端新增同步/异步监听器，复用 `TlsServerConfig` 与现有 TLS 内建。

```text
impl UnixStream {
    fn connect_tls(path: str, host: str): Result<UnixStream, str>
    fn connect_tls_with(path: str, host: str, config: &TlsClientConfig): Result<UnixStream, str>
    fn start_tls(&mut self, host: str): Result<(), str>
    fn start_tls_with(&mut self, host: str, config: &TlsClientConfig): Result<(), str>
    fn tls_peer_subject(&self): Result<str, str>
    fn tls_alpn_selected(&self): str
}
impl AsyncUnixStream {
    async fn connect_tls(path: str, host: str): Result<AsyncUnixStream, str>
    async fn connect_tls_with(path: str, host: str, config: &TlsClientConfig): Result<AsyncUnixStream, str>
    async fn start_tls(&mut self, host: str): Result<(), str>
    async fn start_tls_with(&mut self, host: str, config: &TlsClientConfig): Result<(), str>
    fn tls_peer_subject(&self): Result<str, str>
    fn tls_alpn_selected(&self): str
}
pub struct UnixTlsListener { fd, ctx, closed, timeout_ms }
impl UnixTlsListener {
    fn bind(config: &TlsServerConfig, path: str): Result<UnixTlsListener, str>
    fn accept(&mut self): Result<UnixStream, str>
    fn set_timeout(&mut self, ms: i64): Result<(), str>
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}
pub struct AsyncUnixTlsListener { fd, ctx, closed }
impl AsyncUnixTlsListener {
    async fn bind(config: &TlsServerConfig, path: str): Result<AsyncUnixTlsListener, str>
    async fn accept(&mut self): Result<AsyncUnixStream, str>
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}
```

语义边界：

- 路径与 TLS 配置规则完全复用：`connect_tls*` 先做 Unix 路径连接/校验，再按需加载系统
  OpenSSL 握手；`UnixTlsListener::bind` 先创建 `SSL_CTX`，再 `AF_UNIX` bind+listen，失败时
  关闭已创建的 ctx/fd；`bind` 不自动 unlink、`close`/`drop` 不删除 socket 文件。
- 握手失败：客户端关闭本次流并返回错误；服务端 `accept` 关闭本次已接受连接，监听器保持
  可用；`set_timeout` 同时约束 accept 等待与握手（与 `TlsListener` 同口径）。
- 关闭/重复升级错误：已关闭返回 `UnixStream: 已关闭`（异步前缀 `AsyncUnixStream`）；
  已启用 TLS 再升级返回 `UnixStream: 已启用 TLS`（异步同前缀）；未启用 TLS 查询对端主题
  返回 `UnixStream: 未启用 TLS`（异步同前缀）；监听器已关闭分别返回
  `UnixTlsListener: 已关闭` / `AsyncUnixTlsListener: 已关闭`。
- 异步 `connect_tls*`/`start_tls*` 的握手走非阻塞 OpenSSL + fd waiter poller；
  `AsyncUnixTlsListener::accept` 与 `AsyncTlsListener::accept` 同口径，取消/超时只清理本次
  已接受连接。`AsyncUnixStream` 仍走 `quiesce().await` 后同步 `close()` 两段收尾。
- Windows 上仍按 Unix socket 平台不支持路径处理（TLS over AF_UNIX 属 Windows AF_UNIX 后续项）。

### 4.7 HTTP over Unix socket（阶段 5）

不新增传输类型，也不新增 codegen 内建：`core::http` 与 `core::http_async` 在内部用统一的
连接包装（`HttpConn` / `AsyncHttpStream`，持有 `fd`、可选 `tls` 句柄与关闭标记）统一
TCP 与 Unix domain socket，收发复用现有 `net_*_fd` / `net_tls_*_fd` / `net_async_*` 内建。
配置为显式 Unix socket 路径（不是 URL scheme）：URL 仍按 `http://host/path` 或
`https://host/path` 解析，host 用于 `Host` 头与 `https://` 的 TLS SNI/证书校验，
连接地址改用 Unix socket 路径（语义同 curl `--unix-socket`）。

```text
impl core::http::HttpRequest {
    fn set_unix_socket(&mut self, path: str): Result<(), str>
    fn clear_unix_socket(&mut self)
}
impl core::http {
    fn get_unix(socket_path: str, url: str): Result<HttpResponse, str>
    fn post_bytes_unix(socket_path: str, url: str, content_type: str, body: &[u8]): Result<HttpResponse, str>
    fn post_unix(socket_path: str, url: str, content_type: str, body: str): Result<HttpResponse, str>
}
impl core::http_async {
    async fn request_unix(socket_path: str, method: str, url: str, headers: &Vec<(str, str)>, content_type: str, body: &[u8], has_body: bool, max_redirects: i64): Result<core::http::HttpResponse, str>
    async fn get_unix(socket_path: str, url: str): Result<core::http::HttpResponse, str>
    async fn post_bytes_unix(socket_path: str, url: str, content_type: str, body: &[u8]): Result<core::http::HttpResponse, str>
    async fn post_unix(socket_path: str, url: str, content_type: str, body: str): Result<core::http::HttpResponse, str>
}
```

语义边界：

- 空 socket 路径在发起连接前返回 `HTTP: Unix socket 路径不能为空`；`set_unix_socket("")`
  同样报错，需要清除配置用 `clear_unix_socket()`；URL 校验、重定向次数（0..10）与
  `request` / `set_follow_redirects` 同口径（校验发生在连接前）。
- 普通 `http://` 走 `UnixStream::connect` / `AsyncUnixStream::connect`；`https://` 走
  `UnixStream::connect_tls(path, host)` / `AsyncUnixStream::connect_tls(path, host)`，
  TLS 依赖检测、SNI、证书链与主机名校验沿用现有 HTTP/TLS 口径；连接失败、路径不存在或
  Windows 平台不支持时透传 `UnixSocket:` 错误。
- 连接池（同步 kind 0、异步 kind 1）键在 Unix 模式下使用「`\u{1}` + socket 路径 +
  `\u{1}` + URL host」且端口置 0，与 TCP 池及其他 socket 路径隔离；默认 keep-alive、
  `LX_HTTP_IDLE_MS` 空闲回收与 `close_all()` 行为不变。
- 重定向沿用同一 Unix socket 路径（与 sync `HttpRequest` 配置一致），新一跳的 URL host
  重新用于 `Host` 头与 `https://` TLS SNI；303 与 301/302 非 GET/HEAD 改 GET 清 body、
  307/308 保留方法与 body 的规则同现有 HTTP 客户端。
- 本阶段覆盖同步/异步 HTTP/1.1 客户端；HTTP/2 多路复用在阶段 6 补齐（见 §4.8）；
  Windows 随 AF_UNIX 平台边界一起返回不支持。

### 4.8 HTTP/2 over Unix socket（阶段 6）

`core::http2` 复用同一套 HTTP/2 帧状态机与连接池，在连接层增加 Unix socket 路径：
新增内建 `net_async_h2_request_unix(unix_path, host, port, tls, authority, method, path, headers, body)`，
C 运行时 `lx_h2_conn` 记录 `unix_path` 并以 `(unix_path, host, port, tls)` 作为连接池键，
非空时跳过 DNS 与 TCP 建连，改用 `lx_net_unix_connect` 建连并把 fd 设为非阻塞后进入现有 h2c / TLS ALPN h2 流程；
`https://` 的 SNI 与证书校验仍使用 URL host，`unix_path` 为空时走原 `net_async_h2_request` 路径（既有行为不变）。

```text
impl core::http2 {
    async fn request_unix(socket_path: str, method: str, url: str, headers: &Vec<(str, str)>, content_type: str, body: &[u8], has_body: bool, max_redirects: i64): Result<core::http::HttpResponse, str>
    async fn get_unix(socket_path: str, url: str): Result<core::http::HttpResponse, str>
    async fn post_bytes_unix(socket_path: str, url: str, content_type: str, body: &[u8]): Result<core::http::HttpResponse, str>
    async fn post_unix(socket_path: str, url: str, content_type: str, body: str): Result<core::http::HttpResponse, str>
}
```

语义边界：

- 空 socket 路径在发起连接前返回 `HTTP/2: Unix socket 路径不能为空`；重定向次数仍为 0..10（`HTTP/2: 重定向次数必须在 0..10`）；
- URL 仍为 `http://` / `https://`，host 用于 `:authority` 与 TLS SNI/证书校验；连接地址改用 Unix socket；
- 连接池按 socket 路径 + host + port + tls 隔离，重定向沿用同一 socket；`close()`/`close_all()` 与空闲回收行为不变；
- 连接失败/路径不存在/Windows 平台不支持时透传 `UnixSocket:` 错误；TLS 依赖缺失沿用现有 panic 提示。

### 4.9 Unix socket 抽象命名空间（阶段 7，Linux）

Linux 抽象命名空间没有文件系统路径，使用 `sockaddr_un.sun_path` 首字节 `\0` 加名称字节。
公开 API 统一用字符串前缀 `@` 表示：`UnixListener::bind("@name")`、`UnixStream::connect("@name")`、
`UnixDatagram::bind/connect/send_to("@name")` 以及异步版本、TLS/HTTP/HTTP2 over Unix 的 socket 路径
参数都直接写 `@name`。运行时解析规则：

- `path[0] == '@'`（或原始字符串首字节为 `\0`）：`sun_path[0] = '\0'`，其后拷贝 `path[1..]`，
  `addrlen = offsetof(struct sockaddr_un, sun_path) + 1 + (path.len - 1)`；
- 普通文件系统路径保持 `sun_path[0..] = path`，`addrlen = offsetof + path.len + 1`；
- `@` 后为空返回 `Err("UnixSocket: 抽象名称不能为空")`；名称长度上限为 `sizeof(sun_path) - 1`
  （Linux 107 字节），超限返回 `Err("UnixSocket: 路径过长")`；
- 非 Linux POSIX（macOS 等）对有效抽象路径返回 `Err("UnixSocket: 当前平台不支持抽象命名空间")`；
  空名/超长仍先按上述规则校验；Windows 继续按 §3.4 统一返回 `Err("UnixSocket: 当前平台不支持")`；
- 抽象 socket 不创建文件系统项，`close`/`drop` 无需清理；重复 `bind` 返回系统 `EADDRINUSE` 对应错误；
- `recv_from` / `AsyncUnixDatagram::recv_from` 收到的抽象对端路径统一以 `@name` 返回（未命名/未绑定仍为空串）。

验证：`tests/core/net_unix_abstract.lx`（空名/超长离线断言）、`crates/lx/tests/net_udp_unix.rs`
的 `unix_abstract_namespace_roundtrip`（Linux 同步/异步 stream、listener、datagram 真实回环与 peer
回传）、`unix_abstract_unsupported_on_non_linux`（macOS 等明确不支持错误）与
`examples/std/unix_abstract.lx`。

### 4.10 Unix socket 凭据（阶段 8）

公开类型与 API（`core::net`）：

```text
pub struct PeerCredentials {
    pub pid: i32,   // Linux SO_PEERCRED/SCM_CREDENTIALS 返回真实 pid；macOS 等 BSD getpeereid 固定 0（平台不提供）
    pub uid: i64,
    pub gid: i64,
}
impl UnixStream {
    fn peer_credentials(&self): Result<PeerCredentials, str>
    fn set_passcred(&mut self, enabled: bool): Result<(), str>
    fn recv_with_credentials(&mut self, max: usize): Result<(Vec<u8>, PeerCredentials), str>
}
impl AsyncUnixStream {
    fn peer_credentials(&self): Result<PeerCredentials, str>  // 同步查询，无需 await
    fn set_passcred(&mut self, enabled: bool): Result<(), str>
    async fn recv_with_credentials(&mut self, max: usize): Result<(Vec<u8>, PeerCredentials), str>
}
impl UnixDatagram {
    fn peer_credentials(&self): Result<PeerCredentials, str>
    fn set_passcred(&mut self, enabled: bool): Result<(), str>
    fn recv_with_credentials(&mut self, max: usize): Result<(Vec<u8>, PeerCredentials), str>
    fn recv_from_with_credentials(&mut self, max: usize): Result<(Vec<u8>, str, PeerCredentials), str>
}
impl AsyncUnixDatagram {
    fn peer_credentials(&self): Result<PeerCredentials, str>  // 同步查询，无需 await
    fn set_passcred(&mut self, enabled: bool): Result<(), str>
    async fn recv_with_credentials(&mut self, max: usize): Result<(Vec<u8>, PeerCredentials), str>
    async fn recv_from_with_credentials(&mut self, max: usize): Result<(Vec<u8>, str, PeerCredentials), str>
}
```

语义边界：

- `peer_credentials()`：Linux 用 `getsockopt(SO_PEERCRED)` 返回 pid/uid/gid；macOS 等 BSD 用
  `getpeereid()` 返回 uid/gid 且 `pid = 0`；未连接 datagram 由系统返回对应 Err；已关闭返回
  `<类型>: 已关闭`；Windows 返回 `UnixSocket: 当前平台不支持`。异步类型同样提供该查询（不阻塞、无需 await）。
- `set_passcred(enabled)`：Linux 设置/清除 `SO_PASSCRED`；非 Linux POSIX 返回
  `Err("UnixSocket: 当前平台不支持 SCM_CREDENTIALS")`；Windows 返回 `UnixSocket: 当前平台不支持`。
- `recv_with_credentials(max)` / `recv_from_with_credentials(max)`：用 `recvmsg` 接收数据与控制消息，
  解析 `SOL_SOCKET`/`SCM_CREDENTIALS` 的 `struct ucred`；需先 `set_passcred(true)`，否则返回
  `Err("UnixSocket: 未收到凭据")`（Linux 启用后内核自动附带发送方凭据，无需发送端显式构造 cmsg）。
  异步版本在同语义上进入 fd waiter poller：Linux 以非阻塞 `recvmsg(MSG_DONTWAIT)` 在可读后发起，
  取消只注销 waiter、不消费数据、不关闭 fd；关闭状态分别返回 `AsyncUnixStream: 已关闭` /
  `AsyncUnixDatagram: 已关闭`，未 connect 的 `AsyncUnixDatagram` 返回 `AsyncUnixDatagram: 未 connect`。
  TLS 流不支持凭据接收：同步返回 `UnixStream: TLS 流不支持 recv_with_credentials`，异步返回
  `AsyncUnixStream: TLS 流不支持 recv_with_credentials`。
  stream 端读到 EOF 时返回 `Ok((空 Vec, 零凭据))`；datagram 零字节数据报是合法消息且仍要求凭据。
  `UnixDatagram::recv_with_credentials` 要求已 `connect`（否则 `UnixDatagram: 未 connect`）；
  `recv_from_with_credentials` 同时返回来源路径（抽象对端同样以 `@name` 返回，未命名空串）。
  `max <= 0` 先于平台检查返回 `UnixSocket: max 必须大于 0` / `UnixDatagram: max 必须大于 0`；
  datagram 超过 `max` 返回 `UnixDatagram: 数据报超过 max 字节`；控制消息截断返回
  `Err("UnixSocket: 凭据控制消息被截断")`；Linux `recv_with_credentials` 的 `max` 上限 64 MiB
  （`UnixSocket: max 超过 64 MiB 上限`）。
- 范围：本阶段落地同步与异步 SCM_CREDENTIALS 消息凭据，以及同步/异步 `peer_credentials`；
  `SCM_RIGHTS` fd 传递见 §4.11（基于 `core::file::File`，遵守系统接口分层 v2 “不提供裸 fd 公共 API”约束）。

验证：`tests/core/net_unix_credentials.lx`（离线校验同步/异步逐行断言）、`crates/lx/tests/net_udp_unix.rs`
的 `unix_credentials_linux_roundtrip`（Linux 同步 stream/datagram 真实回环）、
`unix_async_credentials_linux_roundtrip`（Linux 异步 stream/datagram 真实回环）、
`unix_credentials_non_linux_unsupported`（macOS 等 getpeereid 与不支持错误）、
`unix_credentials_example_runs`/`unix_async_credentials_example_runs` 与
`examples/std/unix_credentials.lx`/`examples/async/async_unix_credentials.lx`。

### 4.11 Unix socket 传递文件描述符（阶段 9，同步与异步）

公开 API（`core::net`，使用 `core::file::File` 句柄，不暴露裸 fd）：

```text
impl UnixStream {
    fn send_with_fd(&mut self, data: &[u8], fd: &File): Result<(), str>
    fn recv_with_fd(&mut self, max: usize): Result<(Vec<u8>, File), str>
}
impl UnixDatagram {
    fn send_with_fd(&mut self, data: &[u8], fd: &File): Result<(), str>
    fn send_to_with_fd(&mut self, data: &[u8], path: str, fd: &File): Result<(), str>
    fn recv_with_fd(&mut self, max: usize): Result<(Vec<u8>, File), str>
    fn recv_from_with_fd(&mut self, max: usize): Result<(Vec<u8>, str, File), str>
}
impl AsyncUnixStream {
    async fn send_with_fd(&mut self, data: &[u8], fd: &File): Result<(), str>
    async fn recv_with_fd(&mut self, max: usize): Result<(Vec<u8>, File), str>
}
impl AsyncUnixDatagram {
    async fn send_with_fd(&mut self, data: &[u8], fd: &File): Result<(), str>
    async fn send_to_with_fd(&mut self, data: &[u8], path: str, fd: &File): Result<(), str>
    async fn recv_with_fd(&mut self, max: usize): Result<(Vec<u8>, File), str>
    async fn recv_from_with_fd(&mut self, max: usize): Result<(Vec<u8>, str, File), str>
}
```

语义边界：

- 发送端保留 `File` 所有权（内核复制描述符给接收端）；接收端得到新 `File`，独立 `close()`。
- 附带数据不能为空：`Err("UnixSocket: 发送文件描述符时数据不能为空")`；已关闭 `File` 返回
  `Err("UnixSocket: 文件描述符已关闭")`。stream 首次 `sendmsg` 携带 `SCM_RIGHTS` 控制消息，剩余数据
  循环 `send` 补齐；datagram 单次 `sendmsg` 发送完整数据报（`send_to_with_fd` 复用
  `lx_net_unix_path`，支持 Linux 抽象命名空间）。
- 接收端 `recvmsg` 解析 `SOL_SOCKET`/`SCM_RIGHTS`：未收到 fd 返回 `Err("UnixSocket: 未收到文件描述符")`，
  控制消息截断返回 `Err("UnixSocket: 文件描述符控制消息被截断")`，一次收到多个 fd 返回
  `Err("UnixSocket: 一次只能接收一个文件描述符")` 并关闭多余 fd；datagram 超过 `max` 先关闭随包 fd
  再返回 `Err("UnixDatagram: 数据报超过 max 字节")`。
- 状态/TLS 守卫：`UnixStream: 已关闭`、`UnixDatagram: 已关闭`、`UnixDatagram: 未 connect`，
  `UnixStream: TLS 流不支持 send_with_fd` / `UnixStream: TLS 流不支持 recv_with_fd`；异步对应
  `AsyncUnixStream: 已关闭`、`AsyncUnixDatagram: 已关闭`、`AsyncUnixDatagram: 未 connect` 与
  `AsyncUnixStream: TLS 流不支持 send_with_fd` / `AsyncUnixStream: TLS 流不支持 recv_with_fd`。
- 异步运行时复用 fd waiter poller：stream 首包 `sendmsg` 携带 cmsg 并记录 `off/fd_sent`，写等待后
  继续 `send` 补齐；datagram 单次 `sendmsg`；接收在 fd 可读后调用非阻塞 `recvmsg(MSG_DONTWAIT)`。
  取消只注销 waiter，未发起写系统调用前不消费数据/fd；流式部分写后取消不能回滚（同普通异步 send）。
- Windows：首版统一返回 `Err("UnixSocket: 当前平台不支持")`。
- 范围：本阶段落地同步与异步版本（stream + datagram）。

验证：`tests/core/file_fd.lx`（`File` 最小集离线回归）与 `crates/lx/tests/net_udp_unix.rs`
的 `unix_scm_rights_sync_roundtrip_and_errors` / `unix_scm_rights_async_roundtrip_and_errors`
（POSIX 真实 datagram/stream 回环与错误路径）、`examples/std/unix_scm_rights.lx` /
`examples/async/async_unix_scm_rights.lx`。

## 5. 运行时与 codegen 实现方案

### 5.1 新增内建（`core::net` 包装）

同步：

| 内建 | 返回类型 | 说明 |
| --- | --- | --- |
| `net_udp_bind_fd(host, port)` | `Result<i64, str>` | 解析 host、建 `SOCK_DGRAM`、bind，返回 fd |
| `net_udp_connect_fd(host, port)` | `Result<i64, str>` | 解析 host、建 `SOCK_DGRAM` 并 connect |
| `net_udp_send_fd(fd, data)` | `Result<(), str>` | 已 connect socket 发一个数据报 |
| `net_udp_send_to_fd(fd, data, host, port)` | `Result<(), str>` | 向目标发一个数据报（解析 host） |
| `net_udp_recv_fd(fd, max)` | `Result<Vec<u8>, str>` | 收一个数据报（已 connect；截断按 §3.3） |
| `net_udp_recv_from_fd(fd, max)` | `Result<(Vec<u8>, str, i32), str>` | 收一个数据报并返回来源地址 |
| `net_unix_connect_fd(path)` | `Result<i64, str>` | `AF_UNIX`/`SOCK_STREAM` connect |
| `net_unix_listen_fd(path)` | `Result<i64, str>` | `AF_UNIX`/`SOCK_STREAM` socket+bind+listen |
| `net_unix_accept_fd(fd)` | `Result<i64, str>` | 接受连接（带 timeout 的 poll/select 预等待，口径同 `net_accept_fd`） |
| `net_unix_dgram_bind_fd(path, nonblock)` | `Result<i64, str>` | `AF_UNIX`/`SOCK_DGRAM` socket+bind（`nonblock=1` 供异步构造复用） |
| `net_unix_dgram_connect_fd(path, nonblock)` | `Result<i64, str>` | `AF_UNIX`/`SOCK_DGRAM` socket+connect |
| `net_unix_dgram_unbound_fd(nonblock)` | `Result<i64, str>` | 未绑定 `SOCK_DGRAM` socket |
| `net_unix_dgram_send_fd(fd, data)` | `Result<(), str>` | 已 connect 发一个数据报（单次 `send`，不拆包） |
| `net_unix_dgram_send_to_fd(fd, data, path)` | `Result<(), str>` | 向目标路径发一个数据报 |
| `net_unix_dgram_recv_fd(fd, max)` | `Result<Vec<u8>, str>` | 收一个数据报（已 connect；截断按 §4.5） |
| `net_unix_dgram_recv_from_fd(fd, max)` | `Result<(Vec<u8>, str), str>` | 收一个数据报并返回来源路径（未命名为空串） |

异步：

| 内建 | 返回类型 | 说明 |
| --- | --- | --- |
| `net_async_udp_bind(host, port)` | `Future<Result<i64, str>>` | 异步解析 + bind，fd 设非阻塞 |
| `net_async_udp_connect(host, port)` | `Future<Result<i64, str>>` | 异步解析 + connect，fd 设非阻塞 |
| `net_async_udp_send(fd, data)` | `Future<Result<(), str>>` | 写事件等待 + send，取消可重试 |
| `net_async_udp_send_to(fd, data, host, port)` | `Future<Result<(), str>>` | 解析目标（异步 resolver/IP 快路径）+ 写事件等待 + sendto |
| `net_async_udp_recv(fd, max)` | `Future<Result<Vec<u8>, str>>` | 读事件等待 + recv |
| `net_async_udp_recv_from(fd, max)` | `Future<Result<(Vec<u8>, str, i32), str>>` | 读事件等待 + recvfrom，返回来源地址 |
| `net_async_unix_connect(path)` | `Future<Result<i64, str>>` | 非阻塞 `AF_UNIX` connect（等写事件，处理 `EINPROGRESS`） |
| `net_async_unix_accept(fd)` | `Future<Result<i64, str>>` | 读事件等待 + accept，接受连接设非阻塞 |
| `net_async_unix_dgram_send(fd, data)` | `Future<Result<(), str>>` | 写事件等待 + 单次 `send`，取消可重试 |
| `net_async_unix_dgram_send_to(fd, data, path)` | `Future<Result<(), str>>` | 写事件等待 + 单次 `sendto`，取消可重试 |
| `net_async_unix_dgram_recv(fd, max)` | `Future<Result<Vec<u8>, str>>` | 读事件等待 + 单次 `recv`，取消不消费数据报 |
| `net_async_unix_dgram_recv_from(fd, max)` | `Future<Result<(Vec<u8>, str), str>>` | 读事件等待 + 单次 `recvfrom`，返回来源路径 |
| `net_unix_peer_credentials(fd)` | `Result<(i32, i64, i64), str>` | 查询对端凭据（Linux `SO_PEERCRED`；BSD `getpeereid`，pid=0） |
| `net_unix_set_passcred_fd(fd, on)` | `Result<(), str>` | Linux 设置/清除 `SO_PASSCRED`；非 Linux 明确不支持 |
| `net_unix_recv_cred_fd(fd, max)` | `Result<(Vec<u8>, i32, i64, i64), str>` | stream 接收数据并解析 `SCM_CREDENTIALS` |
| `net_unix_dgram_recv_cred_fd(fd, max, with_from)` | `Result<(Vec<u8>, str, i32, i64, i64), str>` | datagram 接收数据报、来源路径与 `SCM_CREDENTIALS` |
| `net_unix_send_with_fd(fd, data, pass_fd)` | `Result<(), str>` | stream `sendmsg` 附带 `SCM_RIGHTS`（空数据/已关闭 fd 拒绝） |
| `net_unix_recv_with_fd(fd, max)` | `Result<(Vec<u8>, i64), str>` | stream `recvmsg` 收数据与新 fd |
| `net_unix_dgram_send_with_fd(fd, data, pass_fd)` | `Result<(), str>` | datagram 已 connect `sendmsg` 附带 `SCM_RIGHTS` |
| `net_unix_dgram_send_to_with_fd(fd, data, pass_fd, path)` | `Result<(), str>` | datagram 向目标路径 `sendmsg` 附带 `SCM_RIGHTS` |
| `net_unix_dgram_recv_with_fd(fd, max, with_from)` | `Result<(Vec<u8>, str, i64), str>` | datagram `recvmsg` 收数据报、来源路径与新 fd |
| `net_async_unix_recv_cred(fd, max)` | `Future<Result<(Vec<u8>, i32, i64, i64), str>>` | 异步读等待 + 非阻塞 `recvmsg`，解析 stream `SCM_CREDENTIALS`（取消不消费数据） |
| `net_async_unix_dgram_recv_cred(fd, max, with_from)` | `Future<Result<(Vec<u8>, str, i32, i64, i64), str>>` | 异步读等待 + 非阻塞 `recvmsg`，解析 datagram 来源路径与 `SCM_CREDENTIALS` |
| `net_async_unix_send_with_fd(fd, data, pass_fd)` | `Future<Result<(), str>>` | 异步写等待 + `sendmsg` 附带 `SCM_RIGHTS`（stream 首包含 cmsg，剩余 `send` 补齐） |
| `net_async_unix_recv_with_fd(fd, max)` | `Future<Result<(Vec<u8>, i64), str>>` | 异步读等待 + 非阻塞 `recvmsg` 收数据与新 fd |
| `net_async_unix_dgram_send_with_fd(fd, data, pass_fd)` | `Future<Result<(), str>>` | 异步写等待 + datagram `sendmsg` 附带 `SCM_RIGHTS` |
| `net_async_unix_dgram_send_to_with_fd(fd, data, pass_fd, path)` | `Future<Result<(), str>>` | 异步写等待 + datagram 向目标路径 `sendmsg` 附带 `SCM_RIGHTS` |
| `net_async_unix_dgram_recv_with_fd(fd, max, with_from)` | `Future<Result<(Vec<u8>, str, i64), str>>` | 异步读等待 + 非阻塞 `recvmsg` 收数据报、来源路径与新 fd |

收发与流式读写复用现有 `net_send_fd`/`net_recv_fd`/`net_shutdown_fd`/`net_close_fd`/
`net_set_timeout_fd`/`net_local_port_fd`；异步 `send`/`recv`/`quiesce` 复用现有
`net_async_send_all`/`net_async_recv`/`net_shutdown_fd`（这些原语按 fd 工作，不区分 TCP/Unix）。

### 5.2 运行时实现要点

- **POSIX**：
  - UDP：`socket(AF_INET/AF_INET6, SOCK_DGRAM, 0)`，`bind`/`connect`/`send`/`sendto`/`recv`/`recvfrom`；
    解析 host 时沿用现有 `struct addrinfo` 帮助函数；来源地址用 `inet_ntop` 格式化（`AF_INET` 点分、
    `AF_INET6` 压缩形式）；
  - UDP 收发超时：复用 `accept` 的做法，`SO_RCVTIMEO`/`SO_SNDTIMEO` 后 `poll` 预等待，超时统一
    `Err("timeout")`；同步 `recvfrom` 用 65535 临时缓冲判定截断（§3.3）；
  - Unix：`struct sockaddr_un`，检查路径长度（`sizeof(sun_path)` 含结尾 NUL，太长的报
    `UnixSocket: 路径过长`），`SOCK_STREAM`；`bind` 不设置 `unlink` 语义；路径解析统一走
    `lx_net_unix_path(path, &su, &sulen, msg)`，同时产出精确 `addrlen` 并处理 Linux `@name`
    抽象命名空间（§4.9），同步 `bind`/`connect`/`sendto` 与异步 connect / send_to 共用；凭据运行时
    `lx_net_unix_peer_credentials`/`lx_net_unix_set_passcred`/`lx_net_unix_recv_cred`/
    `lx_net_unix_dgram_recv_cred` 在 Linux 编译 `_GNU_SOURCE` 取 `struct ucred`/`SCM_CREDENTIALS`，
    BSD 走 `getpeereid`，非 Linux SCM 消息凭据明确不支持（§4.10）；异步凭据复用同一套
    `lx_anet_unix_recv_cred_env/poll/cancel` 与 `lx_anet_unix_dgram_recv_cred_env/poll/cancel`，
    `poll` 在 fd 可读后调用非阻塞 `recvmsg`；
  - `SCM_RIGHTS` 运行时：`lx_net_unix_take_fd` 统一解析并校验 cmsg 中的 fd（截断/多 fd/缺失），
    `lx_net_unix_send_with_fd`/`lx_net_unix_recv_with_fd` 处理 stream，`lx_net_unix_dgram_send_with_fd`/
    `lx_net_unix_dgram_recv_with_fd` 处理 datagram（复用 `lx_net_unix_path` 与来源路径格式化）。
    异步 `SCM_RIGHTS` 复用同一 `lx_net_unix_take_fd`，新增 `lx_anet_unix_{send,recv,dgram_send,dgram_recv}_fd_env/poll/cancel`
    与固定布局结果结构 `lx_anet_res_vec_fd`/`lx_anet_res_tup2_fd`；`poll` 内 cmsg 控制缓冲区声明在
    循环外（避免 `msg_control` 指向已结束作用域的栈变量）。codegen 侧新增
    `gen_net_unix_fd_async_builtin` 与 `async_unix_fd_ret_ty`，把新分支从
    `gen_net_unix_dgram_async_builtin`/`peek_ty` 拆出，避免扩大递归栈帧（守住 1MB worker 栈）。
  - Windows：UDP 走 Winsock 同名 API（`sendto`/`recvfrom`、`WSASocket` 兼容），超时用
    `select` 预等待 + `WSAETIMEDOUT`/`WSAEWOULDBLOCK` 映射；Unix 系列统一走平台 stub
    返回 `"UnixSocket: 当前平台不支持"`（§3.4）。
- **异步**：
  - UDP 的 `bind`/`connect` 建好 fd 后设非阻塞（POSIX `fcntl(O_NONBLOCK)`、Windows `ioctlsocket`）；
    `send`/`send_to`/`recv`/`recv_from` 走现有 fd waiter poller 的写/读等待；取消钩子注销 waiter，
    返回 `Err("cancelled")`，不关闭 fd、不消费数据报（系统调用只在 waiter 命中且未取消后发起）；
  - `send_to` 目标域名解析复用现有异步 resolver 线程池（与 `AsyncTcpStream::connect` 同套），
    IP 字面量走 `AI_NUMERICHOST` 快路径；
  - `AsyncUnixStream`/`AsyncUnixListener` 直接复用 fd waiter poller 与 waker 唤醒，
    `connect` 处理 `EINPROGRESS` 等写事件并读 `SO_ERROR` 确认结果。
- **codegen**：
  - 在 `builtin_ret_ty` 注册上述类型（含 `Result<(Vec<u8>, str, i32), str>` 的元组返回实例化）；
  - 在 `gen_builtin` 发射对应 C 调用的包装（返回 lx 的 `Result` / `Result<Tuple>` 结构）；
  - 异步内建加入 `is_async_builtin` 清单与 Future 构造路径，取消钩子沿用现有 net fd waiter 的注销逻辑；
  - `core/net.lx` 是编译期嵌入的，改完需 `touch crates/lx/src/module.rs && cargo build -p lx`。
- Unix datagram 的同步/异步内建发射逻辑分别抽成 `gen_net_unix_dgram_sync_builtin` /
  `gen_net_unix_dgram_async_builtin` 独立方法，避免在 `call_inner` 内堆叠分支扩大栈帧；
  Unix 凭据分支随同步 Unix/datagram 内建一起由 `gen_net_unix_dgram_sync_builtin` 分派，
  同时把 `net_connect_fd`/`net_listen_fd` 抽成 `gen_net_connect_listen_builtin`，为新增
  分支留出 `call_inner` 的 1MB 工作线程栈余量（`framework_demo` 冷编译回归）。

## 6. 代码示例（已落地，完整可运行版本见教程与 examples）

> 多行规则：lx 语句无需分号；`.await` 必须写成 `let r = op().await` 这样的独立语句，
> 不能放进 `while`/`if` 条件或 `match` 分支体内；`?` 放在 await 之后的下一行使用；
> 示例中每个 `let` 一行，`lx fmt` 会统一缩进与空行。

同步 UDP echo（服务端 + 客户端）：

```text
fn main(): Result<(), str> {
    let b = core::net::UdpSocket::bind("127.0.0.1", 0)
    let mut server = b?
    defer server.close()
    let port = server.local_port()?

    let c = core::net::UdpSocket::connect("127.0.0.1", port)
    let mut client = c?
    defer client.close()

    let ping = "ping".to_bytes()
    let sr = client.send(&ping[..])
    sr?

    let r = server.recv_from(1024)
    let (data, host, from_port) = r?
    println(host + ":" + to_string(from_port as i64) + " len=" + to_string(data.len() as i64))

    let pong = "pong".to_bytes()
    let rr = server.send_to(&pong[..], host, from_port)
    rr?

    let cr = client.recv(64)
    let got = cr?
    println("client got " + to_string(got.len() as i64))
    Result::Ok(())
}
```

异步 UDP 收一个数据报（发送方放同步线程，避免在 `.await` 中嵌套阻塞调用）：

```text
async fn main(): Result<(), str> {
    let b = core::net::AsyncUdpSocket::bind("127.0.0.1", 0).await
    let mut server = b?
    defer server.close()
    let port = server.local_port()?

    let t = spawn_thread {
        let c = core::net::UdpSocket::connect("127.0.0.1", port)
        let mut c2 = c?
        let msg = "ping".to_bytes()
        let sr = c2.send(&msg[..])
        let _ = sr
        let cl = c2.close()
        let _ = cl
        1
    }

    let r = server.recv_from(1024).await
    let (data, host, from_port) = r?
    println("from " + host + ":" + to_string(from_port as i64))
    let reply = "pong".to_bytes()
    let s = server.send_to(&reply[..], host, from_port).await
    s?
    let _ = t.await
    Result::Ok(())
}
```

同步 Unix socket 回环：

```text
fn main(): Result<(), str> {
    let path = "/tmp/lx_unix_demo.sock"
    // 先请调用方清理陈旧 socket 文件
    let b = core::net::UnixListener::bind(path)
    let mut listener = b?
    defer listener.close()

    let t = spawn_thread {
        let c = core::net::UnixStream::connect(path)
        let mut s = c?
        let msg = "ping".to_bytes()
        let sr = s.send(&msg[..])
        let _ = sr
        Result::Ok(1)
    }

    let a = listener.accept()
    let mut conn = a?
    defer conn.close()
    let r = conn.recv(64)
    let data = r?
    println("got " + to_string(data.len() as i64))
    let _ = t.await
    Result::Ok(())
}
```

异步 Unix socket 收发 + 两段收尾：

```text
async fn main(): Result<(), str> {
    let path = "/tmp/lx_unix_async_demo.sock"
    let b = core::net::AsyncUnixListener::bind(path).await
    let mut listener = b?
    defer listener.close()

    let t = spawn_thread {
        let c = core::net::UnixStream::connect(path)
        let mut s = c?
        let msg = "ping".to_bytes()
        let sr = s.send(&msg[..])
        let _ = sr
        let cl = s.close()
        let _ = cl
        1
    }

    let a = listener.accept().await
    let mut conn = a?
    defer conn.close()
    let r = conn.recv(64).await
    let data = r?
    println("got " + to_string(data.len() as i64))
    let q = conn.quiesce().await
    q?
    let cl = conn.close()
    cl?
    let _ = t.await
    Result::Ok(())
}
```

（示例中的线程返回值与 `t.await` 细节以现有 `spawn_thread`/`JoinHandle` 用法为准，
落地时以实际可编译版本写入教程与 examples。）

## 7. 测试、示例与文档

- **集成测试** `crates/lx/tests/net_udp_unix.rs`：
  1. 同步 UDP 回环：`bind(port 0)` → `local_port` → 客户端 `connect/send` → 服务端
     `recv_from` 得到来源 host/port → `send_to` 回复 → 客户端 `recv` 收到；
  2. 同步 UDP 超时与可重试：`set_timeout(50)` 空 socket `recv` 返回 `Err("timeout")`，随后发数据仍能收到；
  3. UDP `recv(max)` 截断：发 16 字节、`recv(4)` 返回 `Err`（消息含 `超过 max`），`recv(64)` 正常；
  4. 异步 UDP：`AsyncUdpSocket::bind(...).await` + 同步线程发送 → `recv_from.await` 收包 →
     `send_to.await` 回复；`with_timeout` 取消 `recv_from.await` 后 socket 仍可用；
  5. 同步 Unix socket 回环：`UnixListener::bind` + 线程 `UnixStream::connect` + 收发/`shutdown`；
     重复 bind 同路径返回 `Err`；`accept` `set_timeout(50)` 超时后仍可继续 accept；
     超长路径/空路径返回对应 `Err`；
  6. 异步 Unix socket：`AsyncUnixListener::bind.await` + `accept.await` + `recv.await` +
     `quiesce.await` + `close`；`with_timeout` 取消 `accept.await` 后监听器仍可继续 accept；
  7. 同步 Unix datagram：`bind` + `unbound` 的 `send_to`/`recv_from`（来源为空串）、双绑定 socket
     路径回传、截断/超时/重复 bind、`connect` 后 `send`/`recv`、关闭后拒绝与文件保留；
  8. 异步 Unix datagram：`bind.await` + `send_to.await`/`recv_from.await`、`with_timeout` 取消后
     仍可继续收包、`connect.await` + `send.await`、未 connect/关闭后拒绝、重复 bind；
  9. Windows：Unix 系列（含 datagram 构造）返回 `Err("UnixSocket: 当前平台不支持")`
     （`#[cfg(windows)]` 分支断言）；
  10. Linux 抽象命名空间（阶段 7）：同步/异步 stream/listener/datagram 的 `@name` 真实回环、
      抽象 peer 路径以 `@name` 返回、重复 bind 报错、空名/超长离线断言、非 Linux 明确不支持错误。
  11. Unix socket 凭据（阶段 8）：`tests/core/net_unix_credentials.lx` 离线断言、Linux
      `unix_credentials_linux_roundtrip`（`SO_PEERCRED` + 同步 stream/datagram SCM_CREDENTIALS、未启用
      SO_PASSCRED 无凭据错误、max=0 校验）、`unix_async_credentials_linux_roundtrip`（异步
      stream/datagram SCM_CREDENTIALS、取消与 max=0）、非 Linux `unix_credentials_non_linux_unsupported`
      （getpeereid uid/gid、pid=0、同步/异步 SCM_CREDENTIALS 明确不支持）与示例运行测试。
- **TLS over Unix socket（阶段 4）**：`crates/lx/tests/tls_server.rs` 新增同步 TLS/mTLS 回环
  （对端主题、ALPN、重复升级、监听器关闭/路径保留）、异步监听器与 `AsyncUnixStream` 的
  `connect_tls`/`start_tls`/`connect_tls_with`/`start_tls_with`、取消超时与离线路径校验
  `tests/core/tls_unix.lx`；示例 `examples/std/unix_tls.lx`、`examples/async/async_unix_tls.lx`；
  复用现有 `net_tls_*` / `net_async_tls_*` 内建，不新增 codegen 内建。
- **HTTP over Unix socket（阶段 5）**：`crates/lx/tests/http_unix.rs` 用 Rust `UnixListener`
  启动两个同 host URL 的测试服务端，覆盖同步/异步 GET、POST、302 重定向、连接池复用（每路径
  1 条连接）与按 socket 路径隔离；`crates/lx/tests/tls_server.rs` 增加同步/异步
  `https://localhost` over Unix（`UnixTlsListener` + `http::get_unix` / `http_async::get_unix`）；
  离线回归 `tests/core/http_unix.lx`；示例 `examples/std/http_unix.lx`、
  `examples/async/async_http_unix.lx`。
- **HTTP/2 over Unix socket（阶段 6）**：`crates/lx/tests/http2.rs` 的 Python HTTP/2 测试服务端增加 AF_UNIX 模式，
  覆盖 h2c、TLS ALPN h2、连接池复用与按 socket 路径隔离、`max_redirects` 跟随与不跟随；离线回归
  `tests/core/http2_unix.lx`；示例 `examples/async/async_http2_unix.lx`。
- **阶段 7 抽象命名空间**：`tests/core/net_unix_abstract.lx`（空名/超长逐行断言）、
  `crates/lx/tests/net_udp_unix.rs` 的 `unix_abstract_namespace_roundtrip`（Linux 回环）、
  `unix_abstract_unsupported_on_non_linux`（macOS 等平台不支持错误）与 `examples/std/unix_abstract.lx`。
- **阶段 8 凭据**：`tests/core/net_unix_credentials.lx`、`crates/lx/tests/net_udp_unix.rs` 的
  `unix_credentials_offline_paths`/`unix_credentials_linux_roundtrip`/`unix_async_credentials_linux_roundtrip`/
  `unix_credentials_non_linux_unsupported`/`unix_credentials_example_runs`/`unix_async_credentials_example_runs`
  与 `examples/std/unix_credentials.lx`/`examples/async/async_unix_credentials.lx`。
- **阶段 9 同步/异步 SCM_RIGHTS**：`tests/core/file_fd.lx`、`crates/lx/tests/net_udp_unix.rs` 的
  `unix_scm_rights_sync_roundtrip_and_errors` / `unix_scm_rights_async_roundtrip_and_errors` 与
  `examples/std/unix_scm_rights.lx` / `examples/async/async_unix_scm_rights.lx`。
- **回归** `tests/core/net_udp_unix.lx`：UDP 本地回环与参数错误离线断言（跨平台可跑）；
  Unix 只断言不存在路径/超长路径/空路径报错，真实回环放 Rust 集成测试按平台执行。
  `tests/core/net_unix_dgram.lx`：Unix datagram 空路径/超长路径/未 connect/关闭后拒绝/
  `recv_from(0)` 的离线逐行断言（`unix_dgram_offline_paths`）；`tests/core/net_udp_options.lx` 覆盖 UDP 选项。
- **示例**：`examples/std/net_udp.lx`、`examples/std/unix_socket.lx`、`examples/std/net_unix_dgram.lx`、
  `examples/async/async_udp.lx`、`examples/async/async_unix_socket.lx`、`examples/async/async_unix_dgram.lx`、`examples/async/async_unix_credentials.lx`、`examples/async/async_unix_scm_rights.lx`（按 examples 目录规范，
  顶部注释写明演示内容与运行方式；Unix socket 示例在 Windows 上会返回平台不支持错误，需在注释标注）。
- **文档**：教程 `17.resources.md` 增 17.16.4（UDP）与 17.16.5（Unix socket）；
  `19.concurrency.md` 19.9 增异步 UDP/Unix socket 小节与边界；
  `docs/design/流星语言系统接口分层设计-v2.md` §6.3 登记落地状态与剩余边界（TLS 服务端/mTLS、
  UDP 组播、Windows AF_UNIX 等）；`docs/design/SPEC-CORE.md` 升 v1.31；
  `docs/tutorial/22.reference.md` 用 `lx reference` 重生成；README 状态表/示例列表同步；
  `.agents/TASKS.md` 归档并回写新的待认领项（如 Windows AF_UNIX、UDP 组播/广播）。

## 8. 分阶段落地与验收

- **阶段 9（同步 SCM_RIGHTS + File 最小集）**：内建 + 同步 `UnixStream`/`UnixDatagram` 包装 + 测试 +
  示例 + 文档同步；异步版本另列阶段 9b；六条门禁全绿。
- **阶段 1（UDP 同步 + 异步）**：内建 + `UdpSocket`/`AsyncUdpSocket` + 集成测试 1–4 + 示例 +
  教程/参考手册/设计 §6.3 同步；六条门禁全绿。
- **阶段 2（Unix socket POSIX + Windows stub）**：内建 + `Unix*`/`AsyncUnix*` + 测试 5–7 +
  示例 + 文档同步；六条门禁全绿。
- **阶段 3（Unix datagram POSIX + Windows stub）**：内建 + `UnixDatagram`/`AsyncUnixDatagram` +
  测试 7–9 + 示例 + 文档同步；六条门禁全绿。
- **阶段 4（TLS over Unix socket）**：`UnixStream`/`AsyncUnixStream` TLS/mTLS 升级 +
  `UnixTlsListener`/`AsyncUnixTlsListener` + 测试 + 示例 + 文档同步；六条门禁全绿。
- **阶段 5（HTTP over Unix socket）**：`core::http` / `core::http_async` Unix socket 传输
  （`set_unix_socket`/`clear_unix_socket`、`request_unix` 及 `*_unix` 便捷函数）+ 连接池 /
  重定向 / HTTPS over Unix + 测试 + 示例 + 文档同步；六条门禁全绿。
- **阶段 6（HTTP/2 over Unix socket）**：`net_async_h2_request_unix` + C 运行时连接池按 Unix socket 路径隔离 +
  `core::http2::request_unix`/`get_unix`/`post_bytes_unix`/`post_unix` + h2c/TLS ALPN/重定向 + 测试 + 示例 + 文档同步；六条门禁全绿。
- **阶段 7（Unix socket 抽象命名空间）**：`lx_net_unix_path` 统一产出精确 `addrlen` 并解析 Linux
  `@name`/首字节 `\0`；同步/异步 codegen 与 `lx_anet_unix_connect_begin`、`lx_anet_unix_dgram_send_to_poll`、
  同步/异步 `recv_from` 对端路径统一；`tests/core/net_unix_abstract.lx` + Linux/非 Linux 集成测试 +
  示例 + 教程/设计/SPEC/22.reference；六条门禁全绿。
- **阶段 8（Unix socket 凭据）**：新增 `PeerCredentials` 与同步/异步 `peer_credentials`/`set_passcred`/
  `recv_with_credentials`/`recv_from_with_credentials`；Linux `SO_PEERCRED`/`SO_PASSCRED` 同步与异步消息凭据、
  macOS `getpeereid`；`tests/core/net_unix_credentials.lx` + Linux/非 Linux 同步与异步集成测试 + 示例 +
  教程/设计/SPEC/22.reference；六条门禁全绿。
- 各阶段独立提交并合 main；验收沿用设计 v2 §6.2/§6.3：错误一律 `Result`、超时 `Err("timeout")`、
  取消 `Err("cancelled")` 且不关句柄、`close` 幂等、`MustClose`（W0101）生效、
  异步等待不阻塞 worker 线程。

## 9. 待确认项（请拍板）

以下均给出推荐项，确认后按推荐落地：

1. **UDP 覆盖面**：推荐方案 A（含 `connect/send/recv` 与 `send_to/recv_from`）；
   若想缩范围可只做方案 B（无连接收发）。
2. **`recv_from` 返回形态**：推荐方案 A（元组 `(Vec<u8>, str, i32)`）；若希望未来统一地址类型，
   可选方案 B 新增 `SocketAddr`。
3. **数据报超 `max`**：推荐方案 A（统一返回 `Err("UdpSocket: 数据报超过 max 字节")`）；
   可选方案 B（静默截断，贴近 C/Rust std）。
4. **Unix socket 平台范围**：推荐方案 A（POSIX 实现 + Windows stub 返回平台不支持错误，
   Windows `AF_UNIX` 另立待认领）；可选方案 B（Windows 同批实现 `AF_UNIX`）。
5. **Unix 路径清理**：推荐方案 A（不自动 `unlink`，路径已存在报错）；可选方案 B（自动清理陈旧路径）。
