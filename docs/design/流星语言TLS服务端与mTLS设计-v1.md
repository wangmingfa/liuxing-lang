# 流星语言 TLS 服务端与 mTLS 设计 v1

> 状态：阶段 1、阶段 2a 与扩展 TLS over Unix socket 已落地（2026-12-21）。承接《流星语言系统接口分层设计 v2》§6.3，
> 补全 `core::net` 的 TLS 服务端、双向认证（mTLS）、服务端 ALPN 选择与对端证书/ALPN 查询；
> §8 五项待确认项均已按推荐方案确认。阶段 2b（基于 `AsyncTlsListener` 的 HTTPS 服务端）
> 按原约定另立设计稿。

## 0. 结论摘要

1. **不新增 `TlsStream` / `AsyncTlsStream` 流类型**：服务端 `accept` 直接返回已有的
   `TcpStream` / `AsyncTcpStream`，在 `tls` 字段挂上服务端 TLS 会话句柄；发送、接收、超时、
   `close`/`drop`、`quiesce` 全部复用现有实现，避免两套流 API 漂移。
2. **新增两个配置值对象**：
   - `TlsServerConfig`：证书链、私钥、客户端证书校验模式与 CA 文件，`TlsListener::bind`
     按 `&TlsServerConfig` 创建监听器自己的服务端 `SSL_CTX`；
   - `TlsClientConfig`：客户端证书链与私钥，供 `connect_tls_with` / `start_tls_with` 实现
     客户端一侧的 mTLS 证书出示。
   两个配置都是纯数据（`str` / 枚举），不持有原生句柄，不需要 `close` 或 `MustClose`。
3. **新增监听器**：同步 `TlsListener`（`bind` / `accept` / `local_port` / `set_timeout` /
   `close` / `is_closed` / `drop`）与异步 `AsyncTlsListener`（`bind` / `accept` / `local_port` /
   `close` / `is_closed` / `drop`），与 `TcpListener` / `AsyncTcpListener` 一一对应。
4. **握手在 `accept` 内完成**（推荐方案 A）：同步 `accept` 阻塞完成 TCP accept + TLS 握手；
   异步 `accept().await` 在同一 future 里依次完成 TCP accept 与非阻塞握手（`WANT_READ` /
   `WANT_WRITE` 交给 fd waiter poller），取消/超时只关闭已接受的连接、不关闭监听器。
   不采用「首次 send/recv 才隐式握手」的懒握手（见 §3.2）。
5. **mTLS 两种角色都做进首批**：服务端 `TlsClientAuth::{None, Optional, Required}` 校验
   客户端证书；客户端 `TlsClientConfig` 在握手前向 `SSL` 装载客户端证书链与私钥，便于
   lx 客户端与 lx 服务端直接互测，不依赖外部 `openssl s_client`。
6. **TLS 运行时仍按需动态加载系统 OpenSSL**，不引入编译期头文件；在现有 `lx_tls_api`
   上追加服务端与双向认证需要的符号。依赖缺失沿用现有 panic 提示与安装说明。
7. **分阶段落地**：阶段 1 完成上述配置、同步/异步监听器、mTLS 双向、测试/示例/文档；
   阶段 2a 完成服务端 ALPN 选择（`TlsServerConfig::set_alpn`）与对端证书主题/ALPN 查询
   （`tls_peer_subject`/`tls_alpn_selected`，同步与异步流同接口）；阶段 2b 的 HTTPS 服务端
   另立设计稿。TLS over Unix socket 已作为扩展落地（见 §9）；STARTTLS 不在本稿范围。

## 1. 背景与现状

已落地：

- `core::net::TcpStream` / `TcpListener`（同步）与 `AsyncTcpStream` / `AsyncTcpListener`
  （异步），含 connect/accept 超时、`set_nodelay`/`set_keepalive`/`peer_port`、`close`/`drop`、
  异步 `quiesce` 两段收尾、fd waiter 事件驱动 poller；
- TLS 客户端：`TcpStream::connect_tls(host, port)` / `start_tls(host)` 与
  `AsyncTcpStream::connect_tls` / `start_tls` / `start_tls_if(host, enable)`；运行时动态加载
  OpenSSL 1.1/3.x/4.x，验证服务端证书与主机名，TLS 最低 1.2（协商 1.2/1.3），支持 SNI、
  `LX_TLS_CA_FILE`、ALPN `h2`（HTTP/2 客户端）；
- `core::http` / `core::http_async` / `core::http2` 的 `https://` 客户端。

仍缺：

- 无法作为 TLS 服务端监听/接受连接（`TcpListener::accept` 只能拿到明文 `TcpStream`）；
- 无法加载服务端证书链与私钥，无法校验客户端证书（mTLS 服务端）；
- 客户端无法出示客户端证书（mTLS 客户端）；
- 没有服务端 ALPN 协商（阶段 2）。

现有 TLS 会话结构 `lx_tls_sess { ssl, fd, handshaken, shut, want_h2 }` 已覆盖读写步进、
`SSL_get_error` 的 `WANT_READ`/`WANT_WRITE` 事件、超时映射、`SSL_shutdown` 与优雅释放；
现有 `TcpStream.tls` / `AsyncTcpStream.tls` 已支持「`fd` + `tls` 句柄」组合，send/recv 会自动
走 `lx_tls_write_step` / `lx_tls_read_step`，`close`/`drop` 会关闭 TLS 会话。服务端只需在
握手阶段把 `SSL_connect` 切换为 `SSL_accept` 并使用服务端 `SSL_CTX`。

## 2. 范围与非目标

**本稿范围（阶段 1，推荐首批）：**

- `TlsServerConfig`：证书链 PEM、私钥 PEM、客户端认证模式与 CA PEM 文件；
- `TlsClientConfig`：客户端证书链 PEM、私钥 PEM（用于 mTLS 客户端）；
- 同步 `TlsListener` + `AsyncTlsListener`，accept 后返回现有 `TcpStream` / `AsyncTcpStream`；
- `TcpStream` / `AsyncTcpStream` 新增 `connect_tls_with` / `start_tls_with`；
- 运行时新增服务端 `SSL_CTX` 创建与校验、`SSL_accept` 握手步进、双向证书装载；
- 集成测试、离线回归、同步/异步示例、教程 17.16 / 19.9、SPEC-CORE、参考手册同步。

**阶段 2a（已落地）：**

- `TlsServerConfig::set_alpn(protocols)`：服务端按自身优先级选择 ALPN（为 HTTPS HTTP/2 预留）；
- 对端证书主题与 ALPN 查询：`TcpStream::tls_peer_subject()` / `tls_alpn_selected()` 及异步对应。

**阶段 2b（后续，另立设计稿）：**

- 基于 `AsyncTlsListener` 的 HTTPS 服务端与请求解析。

**明确不做（留待后续或不做）：**

- STARTTLS（在已有明文连接中途升级服务端）；
- 多证书/按 SNI 选证书（一个 `TlsListener` 固定一份 `TlsServerConfig`）；
- 加密私钥口令回调、PKCS#12/PFX 文件、OCSP/CRL 在线校验；
- TLS over Unix socket；
- 在 `TlsServerConfig` 中放开 TLS 版本、密码套件、自定义验证回调（沿用最低 TLS 1.2 与 OpenSSL 默认）；
- Windows 上沿用 OpenSSL 动态库方案（与客户端相同，不在 Windows 使用 SChannel）。

## 3. 关键取舍

### 3.1 流类型：复用 `TcpStream` vs 新增 `TlsStream`

| 方案 | 做法 | 优点 | 缺点 |
| --- | --- | --- | --- |
| **A（推荐）复用现有流** | `accept` 返回 `TcpStream` / `AsyncTcpStream`，`tls` 字段挂服务端会话 | 现有 send/recv/超时/close/quiesce/MustClose 全部复用；客户端与服务端同一套流 API；改动小 | `TcpStream` 同时承载明文与 TLS，文档需说明 `connect_tls` 或 `TlsListener::accept` 才带 `tls` |
| B 新增 `TlsStream` | 单独包装 `fd + tls` 复制一套方法 | 类型上区分明文/TLS | 两套流 API 重复，`MustClose`/drop/quiesce/超时都要维护两遍，异步状态机也要多一套类型 |

**推荐 A。** 现有 `TcpStream::connect_tls` 已经采用「普通 `TcpStream` + 非零 `tls`」的
设计，服务端沿用同一约定最一致；需要类型区分的收益不足以抵消双份 API 维护成本。

### 3.2 握手时机：accept 内握手 vs 懒握手 vs 显式握手

| 方案 | 做法 | 优点 | 缺点 |
| --- | --- | --- | --- |
| **A（推荐）accept 内完成** | 同步 `accept` 阻塞握手；异步 `accept().await` 完成非阻塞握手 | 返回值即可直接 send/recv；错误在 accept 处暴露；与 Rustls/OpenSSL 服务端习惯一致 | 同步单线程 accept 会被慢客户端握手阻塞（可由 `set_timeout` 限时） |
| B 懒握手（首次 send/recv） | `accept` 只返 TCP + 未握手会话 | accept 快 | 握手错误延迟到首次 I/O；对手必须先读/写才能发现握手失败；与现有 `send: TLS 尚未完成握手` 语义冲突 |
| C 显式 `handshake()` | accept 返回未握手对象，用户再调 `handshake()` | 最灵活 | 多一步且容易漏调；首版 API 复杂度不划算 |

**推荐 A。** 同步 `TlsListener::set_timeout(ms)` 同时约束 TCP accept 等待和新接受连接的握手
超时（握手前把超时设到已接受 fd 上；返回后的流仍可用 `set_timeout` 自行调整）；异步用
`with_timeout(deadline, listener.accept()).await` 控制，取消时关闭已接受的 TCP fd 与 TLS
会话、监听器保持可用，可继续 accept。

### 3.3 配置对象形态

| 方案 | 做法 | 评价 |
| --- | --- | --- |
| **A（推荐）值对象 + 配置方法** | `TlsServerConfig::new(cert, key)`，`set_client_auth(mode, ca_file)`；`bind(&config, host, port)` 读取配置创建 `SSL_CTX` | 配置可复用/多次 bind；不持有原生资源，无需 close；后续加 `set_alpn` 不破坏签名 |
| B `bind` 平铺参数 | `bind(cert, key, ca, mode, host, port)` | 参数继续增长后难读，每加一项都破坏签名 |
| C 配置持有 `SSL_CTX` 句柄 | `TlsServerConfig` 持原生句柄，bind 转移所有权 | 生命周期/关闭/`MustClose` 复杂，且一个配置无法安全服务多个监听器 |

**推荐 A。** `TlsServerConfig` / `TlsClientConfig` 都是纯数据；`TlsListener::bind` 按配置
创建独立服务端 `SSL_CTX`，接受连接时从该 `SSL_CTX` 创建 `SSL` 会话；`SSL_new` 会增加
`SSL_CTX` 引用计数，监听器关闭后已接受连接仍可正常收尾。

### 3.4 mTLS 范围：只做服务端校验 vs 客户端出示一起做

| 方案 | 范围 | 评价 |
| --- | --- | --- |
| **A（推荐）双向都做进首批** | 服务端 `TlsClientAuth` + `TlsClientConfig` 客户端证书 | lx 客户端与 lx 服务端可闭环互测；示例可运行；不需要依赖外部 openssl CLI |
| B 首批只做服务端校验 | 只加载 CA 校验客户端证书 | 测试只能靠外部 `openssl s_client` 或 Rust 测试辅助，mTLS 示例不可运行 |

**推荐 A。** 客户端证书装载只是在现有握手前对 `SSL` 调
`SSL_use_certificate_chain_file` / `SSL_use_PrivateKey_file` / `SSL_check_private_key`，
运行时增量小，换来完整的 mTLS 闭环。

### 3.5 错误口径

沿用现有约定：错误一律 `Result<_, str>`；超时精确返回 `Err("timeout")`；取消返回
`Err("cancelled")`；不把证书校验失败降级为跳过校验。

| 场景 | 错误文案 |
| --- | --- |
| `TlsServerConfig::new` 空证书/私钥路径 | `TLS 服务端证书路径为空` / `TLS 服务端私钥路径为空` |
| `set_client_auth` 非 `None` 但 CA 为空 | `TLS 服务端 CA 路径为空` |
| `bind` 证书无法读取/解析 | `TLS 服务端证书加载失败: <OpenSSL 细节>` |
| `bind` 私钥无法读取/解析 | `TLS 服务端私钥加载失败: <OpenSSL 细节>` |
| `bind` 私钥与证书不匹配 | `TLS 服务端私钥与证书不匹配` |
| `bind` CA 文件加载失败 | `TLS 服务端 CA 加载失败: <OpenSSL 细节>` |
| `bind` 端口非法（不在 `0..=65535`）或地址非法 | 沿用 `TcpListener::bind` 的错误口径 |
| 服务端握手失败（证书校验失败） | `TLS 客户端证书校验失败: <原因>` |
| 服务端要求客户端证书但未提供 | `TLS 客户端未提供证书` |
| 其他握手失败 | `TLS 握手失败: <OpenSSL 细节>` |
| 客户端 mTLS 证书/私钥加载失败 | `TLS 客户端证书加载失败: ...` / `TLS 客户端私钥加载失败: ...` / `TLS 客户端私钥与证书不匹配` |
| 握手超时 | `timeout` |
| OpenSSL 缺失 | 沿用现有 `lx_tls_missing_panic` panic 与各平台安装说明（与 TLS 客户端一致） |
| 已关闭监听器调用 | `TlsListener: 已关闭` / `AsyncTlsListener: 已关闭` |
| 已关闭流调用 | 沿用 `TcpStream` / `AsyncTcpStream` 现有的 `已关闭` 错误 |

同步 `TlsListener::accept` 握手失败时关闭已接受的 TCP fd 与 TLS 会话并返回 `Err(...)`，
监听器保持可用，可继续 accept 后续连接。异步 `AsyncTlsListener::accept` 同理；取消/超时
时只清理本次已接受的连接，不影响监听器。

## 4. API 设计（推荐方案）

### 4.1 配置值对象

```text
pub enum TlsClientAuth {
    None,      // 不请求客户端证书
    Optional,  // 请求客户端证书；提供了则必须通过 CA 校验，不提供也放行
    Required,  // 必须提供客户端证书并通过 CA 校验，否则握手失败
}

pub struct TlsServerConfig {
    cert_file: str,
    key_file: str,
    client_auth: TlsClientAuth,
    ca_file: str,
}

impl TlsServerConfig {
    // 纯数据构造；只检查路径非空，文件存在性与内容在 bind 时校验
    fn new(cert_file: str, key_file: str): Result<TlsServerConfig, str>
    // 设置客户端证书校验模式；mode != None 时 ca_file 必填（单个 PEM 文件，可含多级 CA）
    fn set_client_auth(&mut self, mode: TlsClientAuth, ca_file: str): Result<(), str>
}

pub struct TlsClientConfig {
    cert_file: str,
    key_file: str,
}

impl TlsClientConfig {
    fn new(cert_file: str, key_file: str): Result<TlsClientConfig, str>
}
```

### 4.2 监听器与流

```text
pub struct TlsListener { fd: i64, ctx: i64, closed: bool }

impl TlsListener {
    // 校验配置 → 创建服务端 SSL_CTX → bind+listen；host/port 口径与 TcpListener::bind 一致
    fn bind(config: &TlsServerConfig, host: str, port: i32): Result<TlsListener, str>
    // 阻塞 accept + 完成 TLS 握手；返回带服务端 TLS 会话的 TcpStream
    fn accept(&mut self): Result<TcpStream, str>
    fn local_port(&self): Result<i32, str>
    // accept 等待超时 + 新接受连接的握手超时（毫秒；0 不设超时）
    fn set_timeout(&mut self, ms: i64): Result<(), str>
    // 幂等关闭监听 fd 与服务端 SSL_CTX；不关闭已接受连接
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}

pub struct AsyncTlsListener { fd: i64, ctx: i64, closed: bool }

impl AsyncTlsListener {
    async fn bind(config: &TlsServerConfig, host: str, port: i32): Result<AsyncTlsListener, str>
    // 异步 TCP accept + 非阻塞 TLS 握手；取消/超时清理本次连接，不关闭监听器
    async fn accept(&mut self): Result<AsyncTcpStream, str>
    fn local_port(&self): Result<i32, str>
    fn close(&mut self): Result<(), str>
    fn is_closed(&self): bool
    fn drop()
}

impl TcpStream {
    // 现有 connect_tls / start_tls 不变
    fn connect_tls_with(host: str, port: i32, config: &TlsClientConfig): Result<TcpStream, str>
    fn start_tls_with(&mut self, host: str, config: &TlsClientConfig): Result<(), str>
}

impl AsyncTcpStream {
    async fn connect_tls_with(host: str, port: i32, config: &TlsClientConfig): Result<AsyncTcpStream, str>
    async fn start_tls_with(&mut self, host: str, config: &TlsClientConfig): Result<(), str>
}
```

`TlsListener` / `AsyncTlsListener` 实现 `close()` 与 `drop()`，接入 `MustClose` 漏关告警
`W0101`。`TcpStream` / `AsyncTcpStream` 的 `close`/`drop`/`quiesce` 已会释放 `tls` 会话，
无需新类型。

### 4.3 同步服务端示例

```text
use core::net::TlsListener
use core::net::TlsServerConfig
use core::net::TlsClientAuth
use core::net::TcpStream

fn clientFn(port: i32): Result<i64, str> {
    let mut c = TcpStream::connect_tls("localhost", port)?
    defer c.close()
    let msg = "ping".to_bytes()
    c.send(&msg[..])?
    let got = c.recv(64)?
    Result::Ok(got.len() as i64)
}

fn startClient(port: i32): JoinHandle<Result<i64, str>> {
    spawn_thread { clientFn(port) }
}

fn main(): Result<(), str> {
    let mut cfg = TlsServerConfig::new("server.crt", "server.key")?
    // 不要求客户端证书时省略；mTLS 服务端改为：
    // cfg.set_client_auth(TlsClientAuth::Required, "client-ca.crt")?
    let mut listener = TlsListener::bind(&cfg, "127.0.0.1", 0)?
    defer listener.close()
    let port = listener.local_port()?
    let t = startClient(port)
    let mut conn = listener.accept()?
    defer conn.close()
    let req = conn.recv(64)?
    println("server got " + to_string(req.len() as i64) + " bytes")
    let pong = "pong".to_bytes()
    conn.send(&pong[..])?
    let res = t.await
    let _ = res?
    Result::Ok(())
}
```

mTLS 服务端校验 + 客户端出示（同步）：

```text
use core::net::TcpStream
use core::net::TlsClientAuth
use core::net::TlsClientConfig
use core::net::TlsListener
use core::net::TlsServerConfig

fn clientFn(port: i32, cert_file: str, key_file: str): Result<i64, str> {
    let ccfg = TlsClientConfig::new(cert_file, key_file)?
    let mut c = TcpStream::connect_tls_with("localhost", port, &ccfg)?
    defer c.close()
    let msg = "hello".to_bytes()
    c.send(&msg[..])?
    Result::Ok(5)
}

fn main(): Result<(), str> {
    let mut scfg = TlsServerConfig::new("server.crt", "server.key")?
    scfg.set_client_auth(TlsClientAuth::Required, "client-ca.crt")?
    let mut listener = TlsListener::bind(&scfg, "127.0.0.1", 0)?
    defer listener.close()
    let port = listener.local_port()?
    let t = spawn_thread { clientFn(port, "client.crt", "client.key") }
    let mut conn = listener.accept()?
    defer conn.close()
    let data = conn.recv(64)?
    println("server got " + to_string(data.len() as i64) + " bytes")
    let res = t.await
    let _ = res?
    Result::Ok(())
}
```

### 4.4 异步服务端示例

```text
fn clientFn(port: i32, cert_file: str, key_file: str): Result<i64, str> {
    let ccfg = TlsClientConfig::new(cert_file, key_file)?
    let mut c = TcpStream::connect_tls_with("localhost", port, &ccfg)?
    defer c.close()
    let msg = "ping".to_bytes()
    c.send(&msg[..])?
    Result::Ok(1)
}

async fn main(): Result<(), str> {
    let mut cfg = TlsServerConfig::new("server.crt", "server.key")?
    cfg.set_client_auth(TlsClientAuth::Required, "client-ca.crt")?
    let b = AsyncTlsListener::bind(&cfg, "127.0.0.1", 0).await
    let mut listener = b?
    defer listener.close()
    let port = listener.local_port()?

    // spawn_thread 闭包不捕获非 share 的 &TlsClientConfig，改为在线程内按路径构造配置
    let t = spawn_thread { clientFn(port, "client.crt", "client.key") }

    let a = listener.accept().await
    let mut conn = a?
    defer conn.close()
    let rr = conn.recv(64).await
    let req = rr?
    println("server got " + to_string(req.len() as i64) + " bytes")
    let pong = "pong".to_bytes()
    let sr = conn.send(&pong[..]).await
    sr?
    let res = t.await
    let _ = res?
    Result::Ok(())
}
```

（`.await` 必须位于语句位置：先 `let x = op().await`，再对结果 `?` 或 `match`；
`spawn_thread` 闭包不能捕获非 `share` 的配置引用或 async fn 局部变量。）

## 5. 运行时设计

### 5.1 动态符号扩展

在 `lx_tls_api` 追加（仍通过 `dlsym` / `GetProcAddress` 解析，缺失则按现有 `lx_tls_ensure`
失败路径处理）：

- `TLS_server_method`
- `SSL_CTX_use_certificate_chain_file`（若无则回退 `SSL_CTX_use_certificate_file`）
- `SSL_CTX_use_PrivateKey_file`
- `SSL_CTX_check_private_key`
- `SSL_accept`
- `SSL_use_certificate_chain_file`（客户端 mTLS，回退 `SSL_use_certificate_file`）
- `SSL_use_PrivateKey_file`
- `SSL_check_private_key`

`SSL_CTX_set_verify`、`SSL_CTX_load_verify_locations`、`SSL_CTX_ctrl`、`SSL_new`、
`SSL_free`、`SSL_set_fd`、`SSL_get_error`、`SSL_get_verify_result`、`X509_verify_cert_error_string`、
`ERR_*` 已存在，直接复用。

### 5.2 服务端 `SSL_CTX`

新增运行时配置句柄：

```c
typedef struct lx_tls_sctx {
    void *ctx;          /* SSL_CTX* */
    int32_t client_auth; /* 0=None, 1=Optional, 2=Required */
} lx_tls_sctx;
```

创建流程（`lx_tls_sctx_new`）：

1. `lx_tls_ensure()`；缺失依赖走现有 panic 提示。
2. `SSL_CTX_new(TLS_server_method())`；`SSL_CTX_ctrl(ctx, 123, 0x0303, NULL)` 设最低 TLS 1.2。
3. `SSL_CTX_use_certificate_chain_file(ctx, cert_path)`；失败 → 证书加载失败并释放 ctx。
4. `SSL_CTX_use_PrivateKey_file(ctx, key_path, 1 /*SSL_FILETYPE_PEM*/)`；失败 → 私钥加载失败。
5. `SSL_CTX_check_private_key(ctx)`；失败 → `TLS 服务端私钥与证书不匹配`。
6. `client_auth != None`：
   - `SSL_CTX_load_verify_locations(ctx, ca_path, NULL)`；失败 → CA 加载失败；
   - `SSL_CTX_set_verify(ctx, mode == Required ? 3 /*PEER|FAIL_IF_NO_PEER_CERT*/ : 1 /*PEER*/, NULL)`。
   - `Optional` 模式还要允许「客户端完全不发证书」：OpenSSL `SSL_VERIFY_PEER` 单独使用时，
     服务端请求证书但不强制；客户端无证书时握手继续。
7. `client_auth == None`：`SSL_CTX_set_verify(ctx, 0, NULL)`。

监听器持有 `lx_tls_sctx *`；`accept` 时新建 `lx_tls_sess { ssl = SSL_new(ctx), fd, handshaken = 0, server = 1 }`。
`SSL_new` 会持有 ctx 引用计数；监听器 `close`/`drop` 释放自己的 `SSL_CTX` 引用，已接受会话
的 `SSL_free` 安全。监听器给每个连接 `SSL_set_fd` 后调用 `SSL_accept` 步进：

- 复用现有 `lx_tls_handshake_step`，按 `s->server` 在 `SSL_connect` / `SSL_accept` 间切换；
- 返回 `WANT_READ` / `WANT_WRITE` 映射为现有 `out_evt = 1/2`，同步路径由
  `lx_fdw_block(fd, evt)` 等待，异步路径注册 fd waiter；
- 完成时 `handshaken = 1`，返回 TcpStream/AsyncTcpStream 的 `tls` 句柄；
- 失败时按 §3.5 映射错误：`SSL_get_verify_result` 非 0 → `TLS 客户端证书校验失败: ...`；
  `Required` 且客户端未提供证书（OpenSSL 错误栈含 `peer did not return a certificate` /
  verify result `X509_V_ERR_...`）→ `TLS 客户端未提供证书`；其余 → `TLS 握手失败: ...`；
  需要超时时返回 `timeout`。

同步 `lx_tls_accept_block(conf, fd, timeout_ms, &out_handle, &msg)`：

1. 新建 `lx_tls_sess`；若监听器设了 timeout，把 `SO_RCVTIMEO`/`SO_SNDTIMEO` 设到已接受 fd；
2. 循环 `lx_tls_handshake_step`，`WANT_READ/WANT_WRITE` 交给 `lx_fdw_block(fd, evt)`；
3. 失败释放会话并返回错误（调用方负责关闭 fd）；成功返回 `out_handle`。
4. 返回后把 fd 的超时保留给流使用；用户可再用 `TcpStream::set_timeout` 调整。

异步 `AsyncTlsListener::accept` 的 future 分两阶段：

1. **TCP accept 阶段**：复用现有 `lx_anet_accept_env/poll` 的非阻塞 accept 与 fd waiter；
   取消只注销 waiter，不关闭监听 fd；
2. **TLS 握手阶段**：拿到已接受 fd 后创建服务端会话，置非阻塞；循环
   `lx_tls_handshake_step`，`WANT_READ/WANT_WRITE` 用 `lx_fdw_register(fd, evt, waker)` 挂起；
   取消时 `lx_fdw_cancel` + `lx_tls_session_free` + 关闭本次已接受 fd，不触碰监听器；
3. 成功写回 `lx_anet_res_i64`（Ok=fd 与 tls 句柄，按现有 `AsyncTcpStream` 构造方式
   返回 `Result`，或新增专用结果结构承载 `(fd, tls)`——实现时按现有 `async_net_future_expr`
   内建返回约定选定，不新增语言可见元组）。

### 5.3 客户端 mTLS

在现有 `lx_tls_session_open_ex(fd, host, want_h2)` 增加 `cert_path` / `key_path` 参数（旧入口
传空串保持行为）：

1. `SSL_new(ctx)` 后、`SSL_set_fd` 前（或后）对 `ssl` 调用：
   - `SSL_use_certificate_chain_file(ssl, cert)`；失败 → `TLS 客户端证书加载失败: ...`
   - `SSL_use_PrivateKey_file(ssl, key, PEM)`；失败 → `TLS 客户端私钥加载失败: ...`
   - `SSL_check_private_key(ssl)`；失败 → `TLS 客户端私钥与证书不匹配`
2. 其余 SNI、主机名/IP 校验、ALPN 与现有客户端一致；mTLS 客户端仍需正常校验服务端证书。

### 5.4 内建与 sema

新增底层内建（名称实现时可按 `net_*` 现有风格微调，语义如下）：

- `net_tls_ctx_new(cert, key, client_auth, ca) -> Result<i64, str>`：创建并返回 `lx_tls_sctx` 句柄；
- `net_tls_ctx_close(ctx) -> Result<(), str>`：释放 ctx（幂等）；
- `net_tls_listen_fd(ctx, host, port) -> Result<i64, str>`：在 ctx 上 bind+listen（可复用 `net_listen_fd` 的地址解析/校验）；
- `net_tls_accept_fd(ctx, listen_fd, timeout_ms) -> Result<i64, str>`：同步 accept + 握手；
  返回打包句柄或通过出参返回 `(fd, tls)`；若返回结果需要双值，用 `Result<(i64, i64), str>`；
- `net_tls_accept_cancel...`/`net_async_tls_accept(listen_fd, ctx) -> Future<Result<...>>`：
  异步 accept + 握手，复用 fd waiter；取消只清理本次接受连接；
- 客户端：`net_tls_start_fd_with(fd, host, cert, key) -> Result<i64, str>` 与异步
  `net_async_tls_connect_with(fd, host, enable, cert, key)`。

`sema` 为新增内建登记签名并加入 `is_suspend_origin` 与 `async_net_future_expr` 分发；
`codegen::peek_ty` 同步返回类型。`TlsServerConfig` / `TlsClientConfig` / `TlsListener` /
`AsyncTlsListener` 在 `core/net.lx` 用纯 lx 包装，接入 `MustClose` 与 `drop` 分析。

## 6. 语义边界与安全性

- 最低 TLS 1.2（与客户端一致）；不默认关闭证书校验；mTLS 的 CA 只信任配置指定的 CA 文件。
- `TlsServerConfig` 只读取 PEM 路径，文件不存在/不可读/格式错误都在 `bind` 时返回 `Err`，
  不 panic（OpenSSL 缺失除外，沿用客户端依赖检测口径）。
- 服务端私钥不落日志、不出现在错误文案里；错误细节来自 OpenSSL 错误串。
- `TlsListener::accept` 同步握手最多阻塞当前线程 `set_timeout` 指定的时长；调用方若在单线程
  accept 循环里服务多客户端，应由每连接工作线程/异步监听器承担，文档明确提示。
- 异步 `accept` 取消/超时不泄漏 fd 与 `SSL`；监听器 fd 与 ctx 不被取消影响，可继续 accept。
- 已接受流与监听器生命周期解耦：监听器 `close`/`drop` 后，已返回的 `TcpStream` 继续可用，
  直到自身 `close`/`drop` 释放 `SSL` 与 fd。
- 客户端 mTLS 不改变现有 `connect_tls`/`start_tls` 行为；新方法只是多装载客户端证书。
- Windows 动态库名沿用现有 `lx_tls_open_ssl_lib` 列表，运行时新增符号解析失败时按现有错误口径
  给出初始化失败。

## 7. 落地拆分与验证

### 阶段 1：TLS 服务端基础 + mTLS 双向（已完成，2026-12-21）

**改动面：**

- `crates/lx/src/codegen.rs`：`lx_tls_api` 新符号、`lx_tls_sctx`、`lx_tls_handshake_step`
  服务端分支、同步/异步 accept 运行时、客户端会话证书装载、内建与 type inference/dispatch；
- `crates/lx/src/sema.rs`：新增内建签名与异步挂起源；
- `core/net.lx`：`TlsClientAuth`、`TlsServerConfig`、`TlsClientConfig`、`TlsListener`、
  `AsyncTlsListener`、`TcpStream`/`AsyncTcpStream` 的 `*_with` 方法；
- 集成测试 `crates/lx/tests/tls_server.rs`：证书/私钥/客户端证书测试 PEM 内嵌，覆盖：
  - 同步 TLS 回环（自签证书 + localhost 校验）；
  - 同步 mTLS：`Required` 且有效客户端证书成功；无客户端证书失败；错误 CA 签发客户端证书失败；
    `Optional` 无客户端证书成功、带有效证书成功；
  - 异步 TLS 回环 + 异步 accept 超时取消后监听器继续 accept；
  - 配置错误：证书/私钥路径不存在、私钥不匹配、CA 加载失败、空路径；
  - 已关闭监听器接受返回固定错误；监听器关闭后已接受连接仍可收发；
  - OpenSSL 缺失环境按现有测试策略跳过/断言 panic 提示。
- 离线回归 `tests/core/net_tls_server.lx`（配置空路径/关闭错误/类型检查，不触网）；
- 示例 `examples/std/tls_server.lx`、`examples/async/async_tls_server.lx`；
- 文档：系统接口分层设计 v2 §6.3 落地段落、SPEC-CORE 版本记录、教程 17.16 / 19.9 新小节、
  参考手册重新生成。

**门禁：** 六条门禁全绿；新增测试在无 OpenSSL 环境按现有 TLS 测试跳过口径处理；Windows
侧仅依赖动态库符号，本机 macOS 验证，Windows CI 覆盖。

### 阶段 2a：ALPN 服务端选择与对端信息（已落地）

- `TlsServerConfig::set_alpn(protocols: Vec<str>)`：空列表返回 `Err("TLS ALPN 协议列表为空")`、
  空协议返回 `Err("TLS ALPN 协议不能为空")`、单协议超 255 字节返回 `Err("TLS ALPN 协议过长")`；
  校验通过后保存并在 `bind` 时逐项登记到 `SSL_CTX_set_alpn_select_cb` 回调，服务端按配置顺序
  选第一个客户端也支持的协议；未配置或客户端未提供 ALPN 时不选 ALPN（非 fatal，连接继续）；
- `TcpStream` / `AsyncTcpStream` 增加 `tls_peer_subject() -> Result<str, str>`（`X509_NAME_oneline`
  形式，如 `/CN=localhost`；未握手/无证书/已关闭/未启用 TLS 返回固定中文 `Err`）与
  `tls_alpn_selected() -> str`（未选中、已关闭或未启用 TLS 返回空串）；运行时新增
  `net_tls_ctx_add_alpn` / `net_tls_peer_subject` / `net_tls_alpn_selected`，并动态解析
  `SSL_CTX_set_alpn_select_cb`、`SSL_get1_peer_certificate`（回退 `SSL_get_peer_certificate`）、
  `X509_get_subject_name`、`X509_NAME_oneline`、`X509_free`、`CRYPTO_free`；
- 同步/异步示例、离线回归、集成测试（ALPN 校验错误、双向证书主题查询、HTTP/2 客户端协商 h2、
  异步流查询、非 TLS 流报错）与教程/SPEC/参考手册同步。

### 阶段 2b：HTTPS 服务端（另立设计稿）

- 基于 `AsyncTlsListener`：解析 HTTP/1.1 请求、按需协商 `h2`；
- 教程与示例扩展到 HTTPS 服务，参考手册同步。

## 8. 已确认项（全部按推荐方案落地）

1. **流类型复用**：已确认采用「`accept` 返回带服务端 TLS 会话的 `TcpStream` / `AsyncTcpStream`」，
   不新增 `TlsStream` / `AsyncTlsStream`。
2. **监听器命名与配置形态**：已确认 `TlsServerConfig` / `TlsClientConfig` 值对象 +
   `TlsListener::bind(&config, host, port)` 与 `connect_tls_with(host, port, &config)`。
3. **首批范围**：已确认 mTLS 客户端证书支持（`TlsClientConfig` + `connect_tls_with` / `start_tls_with`）
   与 TLS 服务端同批落地。
4. **握手时机**：已确认在 `TlsListener::accept` / `AsyncTlsListener::accept().await` 内完成握手；
   同步 `set_timeout` 同时限制 accept 等待与新连接握手超时。
5. **ALPN 与对端信息**：已确认放到阶段 2（首批不做服务端 ALPN），先收口证书/私钥/mTLS 主线。

## 9. 扩展：TLS over Unix socket（2026-12-21 落地）

阶段 1/2a 的 TLS 运行时按 fd 工作（`net_tls_start_fd`、`net_tls_accept_fd`、
`net_async_tls_connect*`、`net_async_tls_accept_fd`），因此可直接复用到 `AF_UNIX` 流式 socket，
无需新增内建或 OpenSSL 符号：

- **流复用**：`UnixStream` / `AsyncUnixStream` 增加私有 `tls` 字段；`connect_tls` /
  `connect_tls_with` / `start_tls` / `start_tls_with` 完成握手后，`send`/`recv`/`shutdown`/
  `quiesce`/`close`/`drop` 复用现有 TLS 路径；`tls_peer_subject` / `tls_alpn_selected` 同口径。
- **服务端监听器**：新增 `UnixTlsListener`（同步 `bind`/`accept`/`set_timeout`/`close`/
  `is_closed`/`drop`）与 `AsyncUnixTlsListener`（async `bind`/`accept` + 同步 `close`/
  `is_closed`/`drop`），分别对应 `TlsListener` / `AsyncTlsListener`，配置仍用
  `TlsServerConfig`（mTLS、ALPN 全部可用）；`set_timeout` 同时约束 accept 等待与握手。
- **语义**：路径规则与 Unix socket 一致（空/过长/已存在返回固定 `UnixSocket:*` 错误，
  `bind` 不自动 unlink、`close`/`drop` 不删 socket 文件）；已关闭/已启用 TLS/未启用 TLS 错误
  前缀为 `UnixStream:` / `AsyncUnixStream:` / `UnixTlsListener:` / `AsyncUnixTlsListener:`；
  握手失败关闭本次连接，监听器保持可用；异步取消/超时只清理本次已接受连接。
- **验证**：`crates/lx/tests/tls_server.rs` 覆盖同步/异步 TLS 与 mTLS 回环、对端信息、重复
  升级/已关闭错误、超时取消、路径保留与离线路径校验 `tests/core/tls_unix.lx`；示例
  `examples/std/unix_tls.lx`、`examples/async/async_unix_tls.lx`；教程 17.16.9 / 19.9、
  SPEC v1.24 与 22.reference 同步。
