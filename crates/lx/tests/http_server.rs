// HTTP/HTTPS 服务端集成测试：明文 keep-alive、POST/Content-Length、chunked、HEAD/204/HTTP1.0、
// 协议错误文案、HTTPS 客户端互通、mTLS 对端证书、ALPN 限制。
// 复用 core/http_server 与系统 OpenSSL 动态加载运行时；无 OpenSSL 环境按现有 TLS 测试口径跳过。
#![allow(non_snake_case)]

mod support;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct RawResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl RawResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

struct RawClient {
    stream: TcpStream,
    buf: Vec<u8>,
}

impl RawClient {
    fn connect(port: u16) -> RawClient {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(stream) => {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(10)))
                        .unwrap();
                    return RawClient {
                        stream,
                        buf: Vec::new(),
                    };
                }
                Err(_) => {
                    assert!(Instant::now() < deadline, "连接服务端口 {port} 超时");
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
    }

    fn send(&mut self, data: &[u8]) {
        self.stream.write_all(data).unwrap();
    }

    fn fill_until(&mut self, needle: &[u8]) {
        while find_subslice(&self.buf, needle).is_none() {
            let mut tmp = [0u8; 4096];
            let n = self.stream.read(&mut tmp).unwrap_or_else(|e| {
                panic!(
                    "读取响应失败: {e}; 已缓冲 {:?}",
                    String::from_utf8_lossy(&self.buf)
                )
            });
            assert!(
                n > 0,
                "在找到分隔符前连接关闭；已缓冲 {:?}",
                String::from_utf8_lossy(&self.buf)
            );
            self.buf.extend_from_slice(&tmp[..n]);
        }
    }

    fn take_exact(&mut self, n: usize) -> Vec<u8> {
        while self.buf.len() < n {
            let mut tmp = [0u8; 4096];
            let got = self
                .stream
                .read(&mut tmp)
                .unwrap_or_else(|e| panic!("读取响应体失败: {e}"));
            assert!(got > 0, "读取响应体时连接提前关闭");
            self.buf.extend_from_slice(&tmp[..got]);
        }
        self.buf.drain(..n).collect()
    }

    fn read_response(&mut self, is_head: bool) -> RawResponse {
        self.fill_until(b"\r\n\r\n");
        let head_end = find_subslice(&self.buf, b"\r\n\r\n").unwrap();
        let head = String::from_utf8(self.buf[..head_end].to_vec()).unwrap();
        self.buf.drain(..head_end + 4);
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or("");
        let parts: Vec<&str> = status_line.split_whitespace().collect();
        assert!(
            parts.len() >= 2 && parts[0] == "HTTP/1.1",
            "状态行非法: {status_line:?}"
        );
        let status: u16 = parts[1].parse().unwrap();
        let mut headers = Vec::new();
        for line in lines {
            let (k, v) = line.split_once(':').expect("响应头缺少冒号");
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
        let mut resp = RawResponse {
            status,
            headers,
            body: Vec::new(),
        };
        let no_body_status = status < 200 || status == 204 || status == 304;
        if !is_head && !no_body_status {
            if let Some(cl) = resp.header("content-length") {
                let n: usize = cl.parse().unwrap();
                resp.body = self.take_exact(n);
            }
        }
        resp
    }

    fn assert_eof(&mut self) {
        if !self.buf.is_empty() {
            panic!(
                "期望连接关闭但还有未读字节: {:?}",
                String::from_utf8_lossy(&self.buf)
            );
        }
        let mut b = [0u8; 1];
        let n = self.stream.read(&mut b).unwrap_or(0);
        assert_eq!(n, 0, "期望服务端半关闭后读到 EOF");
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

fn lx_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn setup_certs(dir: &Path) {
    use support::tls_certs::*;
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("ca.pem"), CA_PEM).unwrap();
    std::fs::write(dir.join("srv.pem"), SRV_CERT_PEM).unwrap();
    std::fs::write(dir.join("srv.key"), SRV_KEY_PEM).unwrap();
}

fn spawn_script(dir: &Path, name: &str, src: &str, envs: &[(&str, &str)]) -> Child {
    let path = dir.join(name);
    std::fs::write(&path, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.args(["run", path.to_str().unwrap()]);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.spawn().expect("启动 lx")
}

fn wait_output(mut child: Child) -> (String, String, bool) {
    let status = child.wait().expect("等待 lx 子进程");
    let mut out = String::new();
    let mut err = String::new();
    if let Some(mut s) = child.stdout.take() {
        let _ = s.read_to_string(&mut out);
    }
    if let Some(mut s) = child.stderr.take() {
        let _ = s.read_to_string(&mut err);
    }
    (out.replace("\r\n", "\n"), err, status.success())
}

fn assert_tls_or_skip(err: &str) -> bool {
    if err.contains("TLS 依赖缺失") {
        eprintln!(
            "跳过：本机无 OpenSSL 运行时（{}）",
            err.lines().next().unwrap_or("")
        );
        return true;
    }
    false
}

#[test]
fn http_server_keepalive_requests_responses() {
    let dir = std::env::temp_dir().join(format!("lx-http-srv-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let port = free_port();
    let script = format!(
        r#"use core::http_server::HttpListener
use core::http_server::HttpServerConn
use core::http_server::HttpServerRequest
use core::http_server::HttpServerResponse

fn buildResponse(req: &HttpServerRequest): HttpServerResponse {{
    let mut resp = HttpServerResponse::text(200, "ok")
    if req.path == "/hello" {{
        resp = HttpServerResponse::text(200, "hi lx")
    }} else if req.path == "/echo" {{
        resp = HttpServerResponse::bytes(201, "application/octet-stream", &req.body[..])
    }} else if req.path == "/chunk" {{
        resp = HttpServerResponse::text(200, req.text())
    }} else if req.path == "/head" {{
        resp = HttpServerResponse::text(200, "headbody")
    }} else if req.path == "/no-content" {{
        resp = HttpServerResponse::new(204)
    }} else if req.path == "/close" {{
        resp = HttpServerResponse::text(404, "bye")
    }}
    return resp
}}

fn logReq(req: &HttpServerRequest) {{
    let mut line = "req " + req.method + " " + req.target + " keep=" + to_string(req.keep_alive())
    if req.method == "POST" {{
        line = line + " body=" + req.text()
    }}
    match req.header("x-test") {{
        Option::Some(hv) => {{ line = line + " xtest=" + hv }},
        Option::None => {{}},
    }}
    println(line)
}}

async fn runFirst(conn: &mut HttpServerConn): Result<(), str> {{
    let rr1 = conn.recv_request().await
    let rv1 = rr1?
    let req1: HttpServerRequest = match rv1 {{
        Option::Some(x1) => x1,
        Option::None => {{
            println("unexpected-none")
            return Result::Ok(())
        }},
    }}
    logReq(&req1)
    let resp1 = buildResponse(&req1)
    let sr1 = conn.send_response(&resp1).await
    sr1?

    let rr2 = conn.recv_request().await
    let rv2 = rr2?
    let req2: HttpServerRequest = match rv2 {{
        Option::Some(x2) => x2,
        Option::None => {{
            println("unexpected-none")
            return Result::Ok(())
        }},
    }}
    logReq(&req2)
    let resp2 = buildResponse(&req2)
    let sr2 = conn.send_response(&resp2).await
    sr2?

    let rr3 = conn.recv_request().await
    let rv3 = rr3?
    let req3: HttpServerRequest = match rv3 {{
        Option::Some(x3) => x3,
        Option::None => {{
            println("unexpected-none")
            return Result::Ok(())
        }},
    }}
    logReq(&req3)
    let resp3 = buildResponse(&req3)
    let sr3 = conn.send_response(&resp3).await
    sr3?

    let rr4 = conn.recv_request().await
    let rv4 = rr4?
    let req4: HttpServerRequest = match rv4 {{
        Option::Some(x4) => x4,
        Option::None => {{
            println("unexpected-none")
            return Result::Ok(())
        }},
    }}
    logReq(&req4)
    let resp4 = buildResponse(&req4)
    let sr4 = conn.send_response(&resp4).await
    sr4?

    let rr5 = conn.recv_request().await
    let rv5 = rr5?
    let req5: HttpServerRequest = match rv5 {{
        Option::Some(x5) => x5,
        Option::None => {{
            println("unexpected-none")
            return Result::Ok(())
        }},
    }}
    logReq(&req5)
    let resp5 = buildResponse(&req5)
    let sr5 = conn.send_response(&resp5).await
    sr5?

    let rr6 = conn.recv_request().await
    let rv6 = rr6?
    let req6: HttpServerRequest = match rv6 {{
        Option::Some(x6) => x6,
        Option::None => {{
            println("unexpected-none")
            return Result::Ok(())
        }},
    }}
    logReq(&req6)
    let resp6 = buildResponse(&req6)
    let sr6 = conn.send_response(&resp6).await
    sr6?

    let rr7 = conn.recv_request().await
    let rv7 = rr7?
    match rv7 {{
        Option::Some(x7) => println("unexpected-after-close"),
        Option::None => println("recv-none"),
    }}
    let qr = conn.quiesce().await
    qr?
    let cr = conn.close()
    cr?
    Result::Ok(())
}}

async fn runHttp10(conn: &mut HttpServerConn): Result<(), str> {{
    let rr = conn.recv_request().await
    let rv = rr?
    let req: HttpServerRequest = match rv {{
        Option::Some(x) => x,
        Option::None => {{
            println("unexpected-http10")
            return Result::Ok(())
        }},
    }}
    println("http10 " + req.method + " " + req.target + " keep=" + to_string(req.keep_alive()))
    let resp = HttpServerResponse::text(200, "ten")
    let sr = conn.send_response(&resp).await
    sr?
    let rr2 = conn.recv_request().await
    let rv2 = rr2?
    match rv2 {{
        Option::Some(x2) => println("unexpected-http10-after-close"),
        Option::None => println("http10-none"),
    }}
    let qr = conn.quiesce().await
    qr?
    let cr = conn.close()
    cr?
    Result::Ok(())
}}

async fn serve(): Result<(), str> {{
    let br = HttpListener::bind("127.0.0.1", {port}).await
    let mut listener = br?
    defer listener.close()
    let ar1 = listener.accept().await
    let mut c1 = ar1?
    defer c1.close()
    let h1 = runFirst(&mut c1).await
    h1?
    let ar2 = listener.accept().await
    let mut c2 = ar2?
    defer c2.close()
    let h2 = runHttp10(&mut c2).await
    h2?
    let cr = listener.close()
    cr?
    Result::Ok(())
}}

async fn main(): Result<(), str> {{
    let r = serve().await
    r
}}
"#
    );
    let child = spawn_script(&dir, "http_plain.lx", &script, &[]);
    let mut c = RawClient::connect(port);

    // 1. GET + 大小写不敏感头查询
    c.send(b"GET /hello?name=lx HTTP/1.1\r\nHost: localhost\r\nX-Test: ok\r\n\r\n");
    let r1 = c.read_response(false);
    assert_eq!(r1.status, 200);
    assert_eq!(r1.header("connection"), Some("keep-alive"));
    assert_eq!(r1.header("content-length"), Some("5"));
    assert_eq!(r1.body, b"hi lx");

    // 2. POST + Content-Length（头名小写也接受）
    c.send(b"POST /echo HTTP/1.1\r\nHost: localhost\r\ncontent-length: 11\r\n\r\nhello world");
    let r2 = c.read_response(false);
    assert_eq!(r2.status, 201);
    assert_eq!(r2.body, b"hello world");
    assert_eq!(r2.header("connection"), Some("keep-alive"));

    // 3. POST + chunked，分多次写并带块扩展
    c.send(b"POST /chunk HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n");
    std::thread::sleep(Duration::from_millis(30));
    c.send(b"4;ext=1\r\nWiki\r\n");
    std::thread::sleep(Duration::from_millis(30));
    c.send(b"5\r\npedia\r\n0\r\nX-Trailer: t\r\n\r\n");
    let r3 = c.read_response(false);
    assert_eq!(r3.status, 200);
    assert_eq!(r3.body, b"Wikipedia");
    assert_eq!(r3.header("connection"), Some("keep-alive"));

    // 4. HEAD：有 Content-Length 但没有 body
    c.send(b"HEAD /head HTTP/1.1\r\nHost: localhost\r\n\r\n");
    let r4 = c.read_response(true);
    assert_eq!(r4.status, 200);
    assert_eq!(r4.header("content-length"), Some("8"));
    assert_eq!(r4.header("connection"), Some("keep-alive"));

    // 5. 204：无 Content-Length、无 body，连接仍可复用
    c.send(b"GET /no-content HTTP/1.1\r\nHost: localhost\r\n\r\n");
    let r5 = c.read_response(false);
    assert_eq!(r5.status, 204);
    assert!(r5.header("content-length").is_none());
    assert_eq!(r5.header("connection"), Some("keep-alive"));

    // 6. Connection: close：响应后服务端返回 recv_request => None
    c.send(b"GET /close HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    let r6 = c.read_response(false);
    assert_eq!(r6.status, 404);
    assert_eq!(r6.header("connection"), Some("close"));
    assert_eq!(r6.body, b"bye");
    c.assert_eof();

    // 7. HTTP/1.0 默认 close
    let mut c2 = RawClient::connect(port);
    c2.send(b"GET /ten HTTP/1.0\r\nHost: localhost\r\n\r\n");
    let r7 = c2.read_response(false);
    assert_eq!(r7.status, 200);
    assert_eq!(r7.header("connection"), Some("close"));
    assert_eq!(r7.body, b"ten");
    c2.assert_eof();

    let (out, err, ok) = wait_output(child);
    assert!(ok, "服务端脚本失败；stdout:\n{out}\nstderr:\n{err}");
    assert!(err.is_empty(), "不应有诊断输出: {err}");
    for expect in [
        "req GET /hello?name=lx keep=true xtest=ok",
        "req POST /echo keep=true body=hello world",
        "req POST /chunk keep=true body=Wikipedia",
        "req HEAD /head keep=true",
        "req GET /no-content keep=true",
        "req GET /close keep=false",
        "recv-none",
        "http10 GET /ten keep=false",
        "http10-none",
    ] {
        assert!(out.contains(expect), "缺少输出 {expect:?}；stdout:\n{out}");
    }
}

#[test]
fn http_server_protocol_errors() {
    let dir = std::env::temp_dir().join(format!("lx-http-srv-err-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let port = free_port();
    let script = format!(
        r#"use core::http_server::HttpListener
use core::http_server::HttpServerConn

async fn handleErr(listener: &mut HttpListener): Result<(), str> {{
    let ar = listener.accept().await
    let mut conn = ar?
    defer conn.close()
    let rr = conn.recv_request().await
    match rr {{
        Result::Ok(Option::Some(req)) => println("ok " + req.target),
        Result::Ok(Option::None) => println("eof"),
        Result::Err(e) => println("err " + e),
    }}
    let qr = conn.quiesce().await
    qr?
    let cr = conn.close()
    cr?
    Result::Ok(())
}}

async fn serve(): Result<(), str> {{
    let br = HttpListener::bind("127.0.0.1", {port}).await
    let mut listener = br?
    defer listener.close()
    let h1 = handleErr(&mut listener).await
    h1?
    let h2 = handleErr(&mut listener).await
    h2?
    let h3 = handleErr(&mut listener).await
    h3?
    let h4 = handleErr(&mut listener).await
    h4?
    let h5 = handleErr(&mut listener).await
    h5?
    let cr = listener.close()
    cr?
    Result::Ok(())
}}

async fn main(): Result<(), str> {{
    let r = serve().await
    r
}}
"#
    );
    let child = spawn_script(&dir, "http_errors.lx", &script, &[]);
    // 第 1 个连接：HTTP/2 preface
    {
        let mut c = RawClient::connect(port);
        c.send(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
        drop(c);
    }
    // 第 2 个连接：非法请求行
    {
        let mut c = RawClient::connect(port);
        c.send(b"BADLINE\r\n\r\n");
        drop(c);
    }
    // 第 3 个连接：CL 与 TE 同时出现
    {
        let mut c = RawClient::connect(port);
        c.send(b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n");
        drop(c);
    }
    // 第 4 个连接：非法头名称
    {
        let mut c = RawClient::connect(port);
        c.send(b"GET / HTTP/1.1\r\nHost: x\r\nBad Header: v\r\n\r\n");
        drop(c);
    }
    // 第 5 个连接：请求头超过 64 KiB
    {
        let mut c = RawClient::connect(port);
        let mut big = b"GET / HTTP/1.1\r\nX-Big: ".to_vec();
        big.extend(std::iter::repeat(b'a').take(70_000));
        big.extend_from_slice(b"\r\n\r\n");
        // 服务端可能提前报错关闭，写端忽略 BrokenPipe
        let _ = c.stream.write_all(&big);
        drop(c);
    }
    let (out, err, ok) = wait_output(child);
    assert!(ok, "错误处理脚本失败；stdout:\n{out}\nstderr:\n{err}");
    for expect in [
        "err HTTP: 当前服务端不支持 HTTP/2",
        "err HTTP: 请求行非法",
        "err HTTP: 同时包含 Content-Length 和 Transfer-Encoding",
        "err HTTP: 请求头名称非法",
        "err HTTP: 请求头超过 64 KiB 上限",
    ] {
        assert!(
            out.contains(expect),
            "缺少错误文案 {expect:?}；stdout:\n{out}"
        );
    }
}

#[test]
fn https_server_client_get_and_mtls_peer_subject() {
    let dir = std::env::temp_dir().join(format!("lx-https-srv-{}", std::process::id()));
    setup_certs(&dir);
    let ca = lx_path(&dir.join("ca.pem"));
    let cert = lx_path(&dir.join("srv.pem"));
    let key = lx_path(&dir.join("srv.key"));
    let port = free_port();
    let port2 = free_port();
    let script = format!(
        r#"use core::http::get
use core::http_server::HttpsListener
use core::http_server::HttpServerRequest
use core::http_server::HttpServerResponse
use core::net::TcpStream
use core::net::TlsClientAuth
use core::net::TlsClientConfig
use core::net::TlsServerConfig

fn clientGet(port: i32): Result<i64, str> {{
    let url = "https://localhost:" + to_string(port as i64) + "/secure?q=1"
    let r = get(url)
    let resp = r?
    println("client status " + to_string(resp.status))
    println("client body " + resp.text())
    Result::Ok(resp.body.len() as i64)
}}

fn startGet(port: i32): JoinHandle<Result<i64, str>> {{
    spawn_thread {{ clientGet(port) }}
}}

fn clientMtls(port: i32, cert_file: str, key_file: str): Result<i64, str> {{
    let ccfg = TlsClientConfig::new(cert_file, key_file)?
    let cr = TcpStream::connect_tls_with("localhost", port, &ccfg)
    let mut c = cr?
    defer c.close()
    let req = "GET /mtls HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n".to_bytes()
    c.send(&req[..])?
    let got = c.recv(4096)?
    let txt = core::http::bytes_to_str(&got[..])
    println("mtls client saw " + to_string(txt.contains("mutual ok")))
    Result::Ok(got.len() as i64)
}}

fn startMtls(port: i32, cert_file: str, key_file: str): JoinHandle<Result<i64, str>> {{
    spawn_thread {{ clientMtls(port, cert_file, key_file) }}
}}

async fn serve(): Result<(), str> {{
    // 第一段：非 mTLS，core::http 同步客户端 GET 走 HTTPS
    let mut cfg1 = TlsServerConfig::new("{cert}", "{key}")?
    let mut protos: Vec<str> = Vec::new()
    protos.push("http/1.1")
    cfg1.set_alpn(protos)?
    let br1 = HttpsListener::bind(&cfg1, "127.0.0.1", {port}).await
    let mut l1 = br1?
    defer l1.close()
    let t1 = startGet({port})
    let ar1 = l1.accept().await
    let mut c1 = ar1?
    defer c1.close()
    let rr1 = c1.recv_request().await
    let rv1 = rr1?
    let req1: HttpServerRequest = match rv1 {{
        Option::Some(x1) => x1,
        Option::None => {{
            println("unexpected-get")
            return Result::Ok(())
        }},
    }}
    println("https req " + req1.method + " " + req1.path + "?" + req1.query + " alpn='" + c1.tls_alpn_selected() + "'")
    let resp1 = HttpServerResponse::text(200, "secure ok")
    let sr1 = c1.send_response(&resp1).await
    sr1?
    let qr1 = c1.quiesce().await
    qr1?
    let cr1 = c1.close()
    cr1?
    let tr1 = t1.await
    let n1 = tr1?
    println("client bytes " + to_string(n1))
    let lclose = l1.close()
    lclose?

    // 第二段：mTLS（服务端要求客户端证书），查询对端证书主题
    let port2 = {port2}
    let mut cfg2 = TlsServerConfig::new("{cert}", "{key}")?
    cfg2.set_client_auth(TlsClientAuth::Required, "{ca}")?
    let br2 = HttpsListener::bind(&cfg2, "127.0.0.1", port2).await
    let mut l2 = br2?
    defer l2.close()
    let t2 = startMtls(port2, "{cert}", "{key}")
    let ar2 = l2.accept().await
    let mut c2 = ar2?
    defer c2.close()
    let rr2 = c2.recv_request().await
    let rv2 = rr2?
    let req2: HttpServerRequest = match rv2 {{
        Option::Some(x2) => x2,
        Option::None => {{
            println("unexpected-mtls")
            return Result::Ok(())
        }},
    }}
    println("mtls req " + req2.method + " " + req2.target)
    let sub = c2.tls_peer_subject()
    match sub {{
        Result::Ok(sv) => println("peer subject " + sv),
        Result::Err(se) => println("peer err " + se),
    }}
    let resp2 = HttpServerResponse::text(200, "mutual ok")
    let sr2 = c2.send_response(&resp2).await
    sr2?
    let qr2 = c2.quiesce().await
    qr2?
    let cr2 = c2.close()
    cr2?
    let tr2 = t2.await
    let n2 = tr2?
    println("mtls client bytes " + to_string(n2))
    let lc2 = l2.close()
    lc2?
    Result::Ok(())
}}

async fn main(): Result<(), str> {{
    let r = serve().await
    r
}}
"#
    );
    let child = spawn_script(
        &dir,
        "https_roundtrip.lx",
        &script,
        &[("LX_TLS_CA_FILE", ca.as_str())],
    );
    let (out, err, ok) = wait_output(child);
    if assert_tls_or_skip(&err) {
        return;
    }
    assert!(ok, "HTTPS 脚本失败；stdout:\n{out}\nstderr:\n{err}");
    assert!(err.is_empty(), "不应有诊断输出: {err}");
    for expect in [
        "https req GET /secure?q=1 alpn=''",
        "client status 200",
        "client body secure ok",
        "client bytes 9",
        "mtls req GET /mtls",
        "peer subject /CN=localhost",
        "mtls client saw true",
    ] {
        assert!(out.contains(expect), "缺少输出 {expect:?}；stdout:\n{out}");
    }
}

#[test]
fn https_listener_rejects_non_http1_alpn() {
    let script = r#"use core::http_server::HttpListener
use core::http_server::HttpsListener
use core::net::TlsServerConfig

async fn main(): Result<(), str> {
    let c1 = TlsServerConfig::new("dummy.pem", "dummy.key")?
    let mut cfg1 = c1
    let mut ps1: Vec<str> = Vec::new()
    ps1.push("h2")
    cfg1.set_alpn(ps1)?
    let br1 = HttpsListener::bind(&cfg1, "127.0.0.1", 0).await
    match br1 {
        Result::Ok(_) => println("bound?"),
        Result::Err(e1) => println("bind1 " + e1),
    }
    let c2 = TlsServerConfig::new("dummy.pem", "dummy.key")?
    let mut cfg2 = c2
    let mut ps2: Vec<str> = Vec::new()
    ps2.push("http/1.1")
    ps2.push("h2")
    cfg2.set_alpn(ps2)?
    let br2 = HttpsListener::bind(&cfg2, "127.0.0.1", 0).await
    match br2 {
        Result::Ok(_) => println("bound?"),
        Result::Err(e2) => println("bind2 " + e2),
    }
    let c3 = TlsServerConfig::new("dummy.pem", "dummy.key")?
    let mut cfg3 = c3
    let mut ps3: Vec<str> = Vec::new()
    ps3.push("")
    match cfg3.set_alpn(ps3) {
        Result::Ok(_) => println("cfg3 ok?"),
        Result::Err(e3) => println("cfg3 " + e3),
    }
    let br4 = HttpListener::bind("127.0.0.1", -1).await
    match br4 {
        Result::Ok(_) => println("http bound?"),
        Result::Err(e4) => println("http bind " + e4),
    }
    Result::Ok(())
}
"#;
    let dir = std::env::temp_dir().join(format!("lx-https-alpn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let child = spawn_script(&dir, "https_alpn.lx", script, &[]);
    let (out, err, ok) = wait_output(child);
    assert!(ok, "ALPN 校验脚本失败；stdout:\n{out}\nstderr:\n{err}");
    assert!(
        out.contains("bind1 HttpsListener: ALPN 仅支持 http/1.1"),
        "stdout:\n{out}"
    );
    assert!(
        out.contains("bind2 HttpsListener: ALPN 仅支持 http/1.1"),
        "stdout:\n{out}"
    );
    assert!(out.contains("cfg3 TLS ALPN 协议不能为空"), "stdout:\n{out}");
    assert!(out.contains("http bind HttpListener:"), "stdout:\n{out}");
}
/// 离线回归 `tests/core/http_server.lx`：响应头校验、ALPN 限制与非法端口文案。
#[test]
fn http_server_offline_core_case() {
    let entry = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core/http_server.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        stdout.contains("hdr1 HTTP: 不允许自定义托管响应头 Content-Length"),
        "stdout:\n{stdout}"
    );
    assert!(
        stdout.contains("hdr2 HTTP: 响应头名称非法"),
        "stdout:\n{stdout}"
    );
    assert!(
        stdout.contains("hdr3 HTTP: 响应头值包含非法换行"),
        "stdout:\n{stdout}"
    );
    assert!(stdout.contains("hdr4 ok"), "stdout:\n{stdout}");
    assert!(stdout.contains("set_body ok"), "stdout:\n{stdout}");
    assert!(stdout.contains("alpn[0]=h2"), "stdout:\n{stdout}");
    assert!(
        stdout.contains("https HttpsListener: ALPN 仅支持 http/1.1"),
        "stdout:\n{stdout}"
    );
    assert!(stdout.contains("http HttpListener:"), "stdout:\n{stdout}");
}
