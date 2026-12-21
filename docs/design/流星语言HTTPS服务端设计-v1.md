# 流星语言 HTTPS 服务端设计 v1

> 状态：已落地（2026-12-21）。承接《流星语言 TLS 服务端与 mTLS 设计 v1》阶段 2b 与
> 《流星语言系统接口分层设计 v2》§6.3，新增 `core::http_server` 异步 HTTP/1.1 服务端
> （明文 + HTTPS），复用 `core::net::{AsyncTcpListener, AsyncTlsListener, AsyncTcpStream,
> TlsServerConfig}` 与 `core::http` 的协议解析辅助。

## 0. 结论摘要

1. **新增独立模块 `core::http_server`**，不把服务端类型塞进客户端 `core::http`，避免
   `HttpRequest`（客户端请求配置）与服务端请求对象同名冲突；复用 `core::http` 的
   `valid_method` / `valid_header_name` / `has_crlf` / `decode_chunked` / `chunked_end` /
   `find_header_end` / `bytes_to_str` / 上限常量。
2. **同时支持明文与 HTTPS**：`HttpListener::bind(host, port).await` 与
   `HttpsListener::bind(&TlsServerConfig, host, port).await`；两者的 `accept().await`
   都返回 `HttpServerConn`。
3. **拉取式异步 API**：`conn.recv_request().await` / `conn.send_response(&resp).await`；
   不做回调 `serve(handler)`、不做路由/中间件；仅异步（基于 `AsyncTcpListener` /
   `AsyncTlsListener`），不做同步服务端。
4. **首版只支持 HTTP/1.1 语义**（兼容 HTTP/1.0 的默认 close 规则）：
   - `HttpsListener::bind` 若配置了 ALPN，只允许 `http/1.1`（非空时必须全部等于
     `"http/1.1"`，否则返回固定错误）；
   - 收到 HTTP/2 preface 返回 `HTTP: 当前服务端不支持 HTTP/2`；
   - HTTP/2 服务端、WebSocket、响应流式 chunked 另立后续设计。
5. **请求对象公开字段** `method`、`target`、`path`、`query`、`version`、`headers`、
   `body`，并提供 `header(name)`（ASCII 大小写不敏感）、`text()`（UTF-8 解码，非法字节
   替换 U+FFFD）、`keep_alive()`；`path`/`query` 按原始 target 切分，不做百分号解码。
6. **请求体定界支持 `Content-Length` 与 `Transfer-Encoding: chunked`**；请求头上限
   64 KiB、请求体上限 64 MiB。支持 HTTP/1.1 默认 keep-alive、HTTP/1.0 默认 close，
   `Connection: close` / `Connection: keep-alive` 覆盖；连接内顺序复用，不支持流水线
   （检测到多余字节返回 `HTTP: 不支持流水线请求`）。
7. **响应对象**：`HttpServerResponse::new(status)` / `text(status, text)` /
   `bytes(status, content_type, &[u8])` / `set_header(name, value)` /
   `set_body(content_type, &[u8])`；`send_response` 自动补 `Content-Length` 与
   `Connection`，拒绝用户自定义托管的 `Content-Length` / `Transfer-Encoding` /
   `Connection`；HEAD 不发 body；1xx/204/304 无 body；状态码范围 100..599。
8. **连接收尾遵循语言 `MustClose` 契约**：`quiesce().await` 做异步半关闭，`close()` 为
   同步幂等收尾（未 quiesce 返回 `HttpServerConn: 未完成 quiesce`），`drop` 兜底释放
   fd/TLS 句柄。`LX0215` 禁止把 `close` 写成 async，故不采用单次 `close().await`。
9. **错误前缀固定**：监听器 `HttpListener:` / `HttpsListener:`，连接
   `HttpServerConn:`，协议/请求响应校验 `HTTP:`；`tls_peer_subject()` 对明文连接返回
   `HttpServerConn: 未启用 TLS`，未提供客户端证书时沿用底层 `TLS 对端未提供证书`。
10. **首版明确不做**：HTTP/2 服务端、路由、中间件、WebSocket、响应流式 chunked
    （响应体在内存 `Vec<u8>`，自动 `Content-Length`）、同步服务端、自动错误响应
    （`recv_request` 返回 `Err` 后调用方关闭连接即可；连接已标记损坏）。

## 1. 背景与现状

已落地：

- `core::net` 同步/异步 TCP、UDP、Unix socket、TLS 客户端与 TLS 服务端（mTLS）；
- TLS 服务端阶段 2a：`TlsServerConfig::set_alpn(Vec<str>)` 服务端 ALPN 选择，
  `TcpStream` / `AsyncTcpStream` 的 `tls_peer_subject()` / `tls_alpn_selected()`；
- `core::http` 同步 HTTP/1.1 客户端、`core::http_async` 异步客户端、`core::http2`
  HTTP/2 客户端（含 HTTPS、TLS 客户端证书、重定向、连接池）；
- `core::http` 已有的请求/响应解析辅助（`valid_method`、`valid_header_name`、
  `has_crlf`、`decode_chunked`、`chunked_end`、`find_header_end`、`bytes_to_str`）。

仍缺：

- 无法在 lx 中编写 HTTP/HTTPS 服务端（只能作为客户端或手工用 `AsyncTcpStream` 拼协议）；
- 没有把 TLS 服务端与 HTTP/1.1 解析/响应拼装组合起来的上层 API；
- `TlsServerConfig` 无法读取已配置的 ALPN 列表，上层 HTTPS 监听器不能校验只允许
  `http/1.1`。

## 2. 范围与非目标

**本稿范围：**

- `core/http_server.lx`：`HttpListener`、`HttpsListener`、`HttpServerConn`、
  `HttpServerRequest`、`HttpServerResponse`；
- 明文 HTTP/1.1 与 TLS 上的 HTTPS/1.1（ALPN 只允许 `http/1.1`）；
- keep-alive 顺序请求、`Content-Length` / `Transfer-Encoding: chunked` 请求体、
  HEAD/1xx/204/304 无响应体规则、自动 `Content-Length` / `Connection`；
- mTLS 对端证书查询（`HttpServerConn::tls_peer_subject()`）；
- `core/http.lx` 的 `bytes_to_str` 改为 `pub`（供服务端响应/请求文本解码复用）；
- `core/net.lx` 的 `TlsServerConfig::alpn_protocols()` 只读副本方法；
- 示例、离线回归、集成测试、教程/SPEC/参考手册同步。

**非目标（留待后续）：**

- HTTP/2 服务端（多路复用、HPACK、流控、服务器推送）；
- 同步 HTTP 服务端（`TcpListener` + 阻塞解析）；
- 回调式 `serve(handler)`、路由表、中间件、WebSocket；
- 响应流式发送（`Transfer-Encoding: chunked` 响应、流式文件发送）；
- 请求百分号解码、multipart 表单解析、压缩请求体、HTTP/1.0 chunked；
- 自动生成 400/413/431 等错误响应（返回固定 `Err`，由调用方决定是否记录/关闭）。

## 3. 关键取舍

### 3.1 模块名：`core::http_server` vs 塞进 `core::http`

**选 `core::http_server`**。`core::http` 已有客户端 `HttpRequest`（请求配置）与
`HttpResponse`；服务端需要新的 `HttpServerRequest` / `HttpServerResponse` / 连接/监听器，
放进同一文件会同时膨胀客户端编译单元并与客户端类型名高度相似。独立模块同时让
`CORE_NET` 文档子集按需加载，避免所有网络文档块都拼服务端源码。

### 3.2 拉取式 API vs 回调 `serve(handler)`

**选拉取式**（`accept().await` → `recv_request().await` → `send_response().await`）。
语言当前禁止 `.await` 出现在 `while` / `if` / `match` 等嵌套位置（E0408），回调式
`serve(handler)` 需要运行期内部循环与调用 lx 闭包，运行时/FFI 成本高且难以取消；
拉取式与现有 `AsyncTcpListener` / `AsyncTcpStream` 风格一致，调用方在 async 函数里
按顺序展开请求处理即可（见 §4.3 的多行与 await 规则）。

> 语言限制说明：由于 `.await` 不能写在 `while` 循环体内，当前用户代码需要在 async
> 函数里逐条展开 `recv_request().await` / `accept().await`，或由上层后续提供非 await
> 的运行时 accept-loop。该限制属于现有语言/执行器口径，不是 `http_server` API 特有。

### 3.3 连接关闭：`close().await` vs `quiesce().await` + 同步 `close()`

设计初稿提出单次 `close().await`，但语言 `MustClose` 契约（SPEC §6.1、`LX0215`）
要求 `close` 必须是同步方法，才能放进 `defer` 与作用域退出清理。**落地采用与
`AsyncTcpStream` 一致的两段式**：

```text
let qr = conn.quiesce().await
qr?
let cr = conn.close()
cr?
```

- `quiesce().await`：异步半关闭写方向，幂等；已关闭返回 `HttpServerConn: 已关闭`；
- `close()`：同步幂等关闭；未完成 `quiesce` 返回 `HttpServerConn: 未完成 quiesce`
  且不释放 fd（`drop` 兜底释放）；
- `defer conn.close()` 可保证异常路径不泄漏 OS 资源（正常路径仍建议显式两段收尾）。

### 3.4 HTTP/2 与 ALPN

**首版 HTTPS 服务端只允许 `http/1.1`**。`TlsServerConfig` 未配置 ALPN（空列表）时
握手不协商 ALPN，普通 HTTP/1.1 客户端仍可正常访问；一旦配置了 ALPN，`HttpsListener::bind`
在调用 `AsyncTlsListener::bind` 之前校验列表，任何非 `"http/1.1"` 项（如 `h2`）返回
`HttpsListener: ALPN 仅支持 http/1.1`。这样 `core::http2` 客户端（只提供 `h2`）连接
该监听器会因协商不到 `h2` 而在客户端失败，不会误把 HTTP/2 帧发给 HTTP/1.1 解析器。
收到直接发来的 HTTP/2 preface（`PRI * HTTP/2.0\r\n\r\n`）返回
`HTTP: 当前服务端不支持 HTTP/2`。

### 3.5 请求/响应解析复用 `core::http`

复用客户端已经验证过的辅助函数，保证两端对头名、chunked 块扩展/ trailer、行尾注入
（`has_crlf`）的判定口径一致；仅新增服务端特有的请求行解析、定界校验与响应头拼装。
`bytes_to_str` 改为 `pub` 避免复制 UTF-8 解码逻辑（非法字节替换 U+FFFD 口径不变）。

## 4. API 设计

### 4.1 监听器

```text
use core::http_server::HttpListener
use core::http_server::HttpsListener
use core::net::TlsServerConfig

// 明文监听
let br = HttpListener::bind("127.0.0.1", 8080).await
let mut listener = br?
defer listener.close()
let port = listener.local_port()?
let ar = listener.accept().await
let mut conn = ar?

// HTTPS 监听（ALPN 配置只允许 http/1.1）
let c0 = TlsServerConfig::new("server.crt", "server.key")?
let mut cfg = c0
let mut ps: Vec<str> = Vec::new()
ps.push("http/1.1")
cfg.set_alpn(ps)?
let br2 = HttpsListener::bind(&cfg, "127.0.0.1", 0).await
let mut tls_listener = br2?
let tport = tls_listener.local_port()?
```

| 类型 | 方法 | 说明 |
| --- | --- | --- |
| `HttpListener` | `bind(host, port): async Result<HttpListener, str>` | 绑定并监听；port=0 由系统分配临时端口 |
| `HttpListener` | `accept(): async Result<HttpServerConn, str>` | 等待新连接；已关闭返回 `HttpListener: 已关闭` |
| `HttpListener` | `local_port(): Result<i32, str>` / `close(): Result<(), str>` / `is_closed(): bool` | 与 `AsyncTcpListener` 同名同义 |
| `HttpsListener` | `bind(&TlsServerConfig, host, port): async Result<HttpsListener, str>` | 校验 ALPN 只允许 `http/1.1` 后创建 TLS 监听器 |
| `HttpsListener` | `accept(): async Result<HttpServerConn, str>` | 完成 TCP accept 与 TLS 握手，失败只清理本次连接 |
| `HttpsListener` | `local_port()` / `close()` / `is_closed()` | 同上，错误前缀 `HttpsListener:` |

`bind` 的错误统一加监听器前缀（如 `HttpListener: ...`、`HttpsListener: ...`）；
`AsyncTlsListener` 的证书/私钥/CA 加载失败等底层文案保留在后面。

### 4.2 请求对象 `HttpServerRequest`

| 成员 | 说明 |
| --- | --- |
| `pub method: str` | 请求方法（如 `GET`/`POST`/`HEAD`） |
| `pub target: str` | 请求行原始 target（如 `/a?x=1`） |
| `pub path: str` | `?` 之前的原始路径；无 `?` 时为整个 target |
| `pub query: str` | `?` 之后的原始查询串；无 `?` 时为空串 |
| `pub version: str` | `HTTP/1.1` 或 `HTTP/1.0` |
| `pub headers: Vec<(str, str)>` | 头名/值（值已 trim），保留原始大小写与顺序 |
| `pub body: Vec<u8>` | 已解定界的请求体字节（chunked 已解码） |
| `header(name): Option<str>` | ASCII 大小写不敏感，返回第一个匹配头 |
| `text(): str` | 请求体按 UTF-8 解码，非法字节替换 U+FFFD |
| `keep_alive(): bool` | 本连接在该请求后是否保持 keep-alive |

### 4.3 连接对象 `HttpServerConn`

```text
let rr = conn.recv_request().await
let rv = rr?
let req: HttpServerRequest = match rv {
    Option::Some(x) => x,
    Option::None => {
        // 对端正常断开，或上一条响应声明了 Connection: close
        let qr = conn.quiesce().await
        qr?
        let cr = conn.close()
        cr?
        return Result::Ok(())
    },
}
let mut resp = HttpServerResponse::text(200, "ok")
let hr = resp.set_header("X-Demo", "yes")
hr?
let sr = conn.send_response(&resp).await
sr?
```

| 方法 | 返回 | 语义 |
| --- | --- | --- |
| `recv_request().await` | `Result<Option<HttpServerRequest>, str>` | `Ok(None)` = 对端正常断开或上一条响应要求关闭；读到请求后置“待响应”状态 |
| `send_response(&resp).await` | `Result<(), str>` | 自动补 `Content-Length`/`Connection`；必须对应一条已读请求，否则 `HttpServerConn: 当前没有待响应的请求` |
| `quiesce().await` | `Result<(), str>` | 异步半关闭写方向并标记完成；幂等 |
| `close()` | `Result<(), str>` | 同步幂等关闭；未 quiesce 返回 `HttpServerConn: 未完成 quiesce` |
| `local_port()` / `peer_port()` | `Result<i32, str>` | 本地/对端端口；已关闭返回 `HttpServerConn: 已关闭` |
| `is_closed(): bool` | — | 是否已调用 `close()` |
| `tls_alpn_selected(): str` | — | 本次 TLS 协商选中的 ALPN；明文或未选中为 `""` |
| `tls_peer_subject(): Result<str, str>` | — | 明文连接返回 `HttpServerConn: 未启用 TLS`；启用 TLS 但无对端证书时沿用底层错误 `TLS 对端未提供证书`；mTLS 返回如 `/CN=localhost` |

**状态机与顺序规则：**

- 一条连接内必须“读一条请求 → 发一条响应”交替；上一条请求未响应时再次
  `recv_request` 返回 `HttpServerConn: 上一个请求尚未发送响应`。
- `recv_request` 解析/读取失败后连接标记损坏，后续 `recv_request` 返回
  `HttpServerConn: 连接已损坏`；调用方应直接 `quiesce` + `close`。
- 发送响应时若 `Connection: close`（请求头要求，或 HTTP/1.0 无 keep-alive），
  响应头带 `Connection: close`，随后 `recv_request()` 直接返回 `Ok(None)`。
- `drop` 兜底释放 fd/TLS 句柄；`close()` 成功后再 `drop` 不重复释放。

### 4.4 响应对象 `HttpServerResponse`

```text
// 文本响应（自动带 Content-Type: text/plain; charset=utf-8）
let r1 = HttpServerResponse::text(200, "hello")

// 字节响应（指定 Content-Type；空串则不自动添加）
let data = "abc".to_bytes()
let r2 = HttpServerResponse::bytes(201, "application/octet-stream", &data[..])

// 自定义头 + 替换 body（content_type 为空则不改 Content-Type）
let mut r3 = HttpServerResponse::new(404)
let hr = r3.set_header("X-Trace", "t1")
hr?
let body = "not found".to_bytes()
r3.set_body("text/plain; charset=utf-8", &body[..])
```

| 方法 | 说明 |
| --- | --- |
| `new(status): HttpServerResponse` | 空头空体 |
| `text(status, text): HttpServerResponse` | 设置 `Content-Type: text/plain; charset=utf-8` 与 UTF-8 body |
| `bytes(status, content_type, &[u8]): HttpServerResponse` | content_type 非空时添加 `Content-Type`，复制字节 body |
| `set_header(name, value): Result<(), str>` | 追加响应头；拒绝非法头名/含 CR/LF 的值/托管头 `Content-Length`、`Transfer-Encoding`、`Connection` |
| `set_body(content_type, &[u8])` | 替换 body；content_type 非空时新增或覆盖 `Content-Type` |

**`send_response` 自动规则：**

- 状态码必须在 `100..599`，否则 `HTTP: 响应状态码必须在 100..599`；
- 非 1xx/204/304 自动补 `Content-Length: <body.len()>`；1xx/204/304 不补；
- 自动补 `Connection: keep-alive` 或 `Connection: close`（按请求的 keep-alive 判定）；
- 状态行固定 `HTTP/1.1 <code> <reason>`（常见状态码有英文 reason，其余用 `Status`）；
- 请求方法为 `HEAD`，或状态为 1xx/204/304 时不发送 body（HEAD 仍保留
  `Content-Length` 表示对应 GET 的实体长度）；
- 响应头写入前再次校验头名/值（防御 `bytes()` 的 `content_type` 中含 CR/LF 等）。

**请求/响应多行与 await 规则：**

- `.await` 只能出现在 async 函数体顶层语句位置：
  `let x = conn.recv_request().await` 后另起 `match`，不要写
  `match conn.recv_request().await { ... }` 或把 `.await` 放进 `if`/`while`/`match`；
- `match` 臂里若需要早退，用块臂 `=> { return ... }`；
- async 函数内多个 `match` 尽量用不同的 `Option::Some(x1)` / `Result::Err(e1)` 绑定名
  （避免 codegen 重复成员限制）；
- 普通 `&mut` 局部变量调用 `async fn f(&mut T)` 时传 `&mut conn` 可多次调用；把
  `&mut` 形参直接转发给另一个 async 函数会移动引用，需在调用方内联或重新组织。

## 5. 协议解析与定界规则

### 5.1 请求头

- 上限 `HTTP_MAX_HEAD = 65536` 字节（含终止空行）；超过返回
  `HTTP: 请求头超过 64 KiB 上限`；对端在头结束前断开返回 `HTTP: 请求头不完整`；
- 请求行必须恰好 3 段：方法、target、版本；方法复用 `valid_method`，版本仅接受
  `HTTP/1.1` / `HTTP/1.0`，其余返回 `HTTP: 不支持的 HTTP 版本`；
- HTTP/2 preface / `HTTP/2.0` 请求行返回 `HTTP: 当前服务端不支持 HTTP/2`；
- 头行必须有冒号且名称符合 `valid_header_name`、值不能含 `\r`/`\n`，空头行报
  `HTTP: 请求头包含空行`；错误文案分别 `HTTP: 请求行非法`、`HTTP: 请求方法非法`、
  `HTTP: 请求头格式非法`、`HTTP: 请求头名称非法`、`HTTP: 请求头值包含非法换行`。

### 5.2 请求体定界

- 同时出现 `Content-Length` 与 `Transfer-Encoding`：
  `HTTP: 同时包含 Content-Length 和 Transfer-Encoding`；
- `Content-Length`：非整/负值报 `HTTP: Content-Length 非法` / `HTTP: Content-Length 为负`；
  重复且不一致报 `HTTP: Content-Length 重复且不一致`；超过 64 MiB 报
  `HTTP: 请求体超过 64 MiB 上限`；读不够即 EOF 报 `HTTP: 请求体不完整`；
- `Transfer-Encoding`：仅支持单值 `chunked`（去空白、大小写不敏感），其余报
  `HTTP: 不支持的 Transfer-Encoding`；HTTP/1.0 上使用 chunked 报
  `HTTP: HTTP/1.0 不支持 Transfer-Encoding: chunked`；
- chunked 支持块扩展（`;ext=1`）与 trailer，解码复用 `decode_chunked`；格式错误报
  `HTTP: chunked 请求体格式错误`，未读完即 EOF 报 `HTTP: chunked 请求体不完整`；
- 请求体之后若同一连接出现额外字节（流水线请求），返回
  `HTTP: 不支持流水线请求` 并标记连接损坏；不承诺并发 pipeline。

### 5.3 keep-alive

- HTTP/1.1 默认 `keep_alive = true`；HTTP/1.0 默认 `false`；
- `Connection` 头按逗号分隔 token 做 ASCII 大小写不敏感匹配：含 `close` 则关闭，
  HTTP/1.0 含 `keep-alive` 则保持；
- 响应头总是显式写 `Connection: keep-alive` 或 `Connection: close`，便于 HTTP/1.0
  客户端与中间代理判断。

### 5.4 内部读取策略

请求头用 `AsyncTcpStream::recv_until("\r\n\r\n", HTTP_MAX_HEAD)` 一次读满；请求体复用
`recv_body(prefix, mode_len, HTTP_MAX_BODY)` 一次异步等待完成：

- 无体 → `prefix = 头后剩余字节`，`mode_len = 0`；
- `Content-Length` → `mode_len = clen`，runtime 精确读满；
- chunked → `mode_len = -2`，runtime 读到终止块与 trailer 为止。

头后同批多读到的字节作为 `prefix` 传入；若超出当前请求体定界（流水线）则判错。
这样无需在 lx 侧写带 `.await` 的 `while` 循环，也避免自建缓冲丢字节。

## 6. 错误口径汇总

| 场景 | 文案 |
| --- | --- |
| ALPN 非 http/1.1 | `HttpsListener: ALPN 仅支持 http/1.1` |
| HTTP/2 preface | `HTTP: 当前服务端不支持 HTTP/2` |
| 请求行/方法/版本非法 | `HTTP: 请求行非法` / `HTTP: 请求方法非法` / `HTTP: 不支持的 HTTP 版本` |
| 请求头超限/不完整/非法 | `HTTP: 请求头超过 64 KiB 上限` / `HTTP: 请求头不完整` / `HTTP: 请求头名称非法` 等 |
| CL/TE 冲突或非法 | `HTTP: 同时包含 Content-Length 和 Transfer-Encoding` 等 |
| 请求体超限/不完整/chunked 错误 | `HTTP: 请求体超过 64 MiB 上限` / `HTTP: 请求体不完整` / `HTTP: chunked 请求体格式错误` 等 |
| 流水线 | `HTTP: 不支持流水线请求` |
| 响应状态码越界 | `HTTP: 响应状态码必须在 100..599` |
| 响应托管头/非法头 | `HTTP: 不允许自定义托管响应头 <name>` / `HTTP: 响应头名称非法` / `HTTP: 响应头值包含非法换行` |
| 连接已关闭/损坏/顺序错 | `HttpServerConn: 已关闭` / `HttpServerConn: 连接已损坏` / `HttpServerConn: 上一个请求尚未发送响应` / `HttpServerConn: 当前没有待响应的请求` |
| 连接未 quiesce 就 close | `HttpServerConn: 未完成 quiesce` |
| 明文连接查对端证书 | `HttpServerConn: 未启用 TLS` |
| 监听器错误 | `HttpListener: ...` / `HttpsListener: ...` |

## 7. 落地拆分与验证

- 核心实现：`core/http_server.lx`；注册到 `crates/lx/src/module.rs` 的 `CORE_FILES` 与
  `CORE_NET`；`core/http.lx` 公开 `bytes_to_str`；`core/net.lx` 增加
  `TlsServerConfig::alpn_protocols()`；
- 集成测试：`crates/lx/tests/http_server.rs` 覆盖：
  1. 明文 keep-alive 连续 6 条请求（GET/HEAD/POST Content-Length/分片 chunked/204/
     Connection: close）与 HTTP/1.0 默认 close；
  2. 协议错误文案（HTTP/2 preface、非法请求行、CL+TE、非法头名、头超 64 KiB）；
  3. HTTPS 与 `core::http` 客户端互通、mTLS Required + `tls_peer_subject()`；
  4. `HttpsListener::bind` 拒绝非 `http/1.1` ALPN 与 `HttpListener`/`TlsServerConfig`
     离线错误；
- 离线回归：`tests/core/http_server.lx`（响应构造/托管头校验/ALPN 限制/非法端口）；
- 示例：`examples/async/http_server.lx`（无参可跑环回演示）、
  `examples/async/https_server.lx`（无参离线配置校验；带证书与可选 client-ca 演示 HTTPS/mTLS）；
- 文档：本设计稿、`docs/design/SPEC-CORE.md`（版本与 API 记录）、
  `docs/design/流星语言系统接口分层设计-v2.md` §6.3、教程 `17.resources.md` /
  `19.concurrency.md`、`docs/tutorial/22.reference.md`（`lx reference` 重生成）、
  `.agents/TASKS.md` 归档。

## 8. 已确认项 / 与初稿的偏差

- 用户已确认初稿方案（独立模块、明文+HTTPS、拉取式异步 API、仅 HTTP/1.1、自动托管头、
  请求/响应对象与错误前缀）。
- 落地时按语言 `MustClose` 契约（`LX0215`）把连接关闭改为
  `quiesce().await` + 同步 `close()` 两段式，与 `AsyncTcpStream` 及设计 v2 §2 表一致；
  不提供 async `close`。
- 语言当前 E0408 禁止 `.await` 进入 `while`/`if`/`match`，所以示例与测试在 async
  函数内展开有限次请求/连接；APIs 本身不限制长期运行，后续语言放宽 await 或增加
  运行时 accept-loop 后可直接写循环。