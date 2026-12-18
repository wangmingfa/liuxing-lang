// 同步网络首批集成测试：core::net::TcpStream + core::http + 入口 Result/async main。
// 全部走真实 `lx run`，测试用本地 std::net 监听器（随机端口，不依赖外网）。
#![allow(non_snake_case)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::thread;
use std::time::{Duration, Instant};

// macOS 允许 SO_REUSEADDR 下复用刚释放的端口；测试并行时竞态会让请求落到别的测试服务端。
// 用进程内递增的非临时端口段分配测试监听器（失败则顺延），避免随机端口复用碰撞。
static NEXT_TEST_PORT: AtomicU16 = AtomicU16::new(20000);

fn bind_test_listener() -> TcpListener {
    loop {
        let port = NEXT_TEST_PORT.fetch_add(1, Ordering::SeqCst);
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
            return listener;
        }
    }
}

fn lx(args: &[&str]) -> (String, String, i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx");
    (
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

fn write_script(name: &str, src: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("lx-net-{}-{name}", std::process::id()));
    std::fs::write(&p, src).unwrap();
    p
}

fn run_script(name: &str, src: &str, args: &[&str]) -> (String, String, i32) {
    let p = write_script(name, src);
    let mut argv = vec!["run", p.to_str().unwrap(), "--"];
    argv.extend_from_slice(args);
    lx(&argv)
}

fn echo_server() -> (u16, thread::JoinHandle<()>) {
    let listener = bind_test_listener();
    let port = listener.local_addr().unwrap().port();
    let h = thread::spawn(move || {
        let (mut c, _) = listener.accept().unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 256];
        loop {
            let n = c.read(&mut tmp).unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if buf.contains(&b'\n') {
                break;
            }
        }
        let text = String::from_utf8_lossy(&buf).to_uppercase();
        let _ = c.write_all(text.as_bytes());
        let _ = c.flush();
    });
    (port, h)
}

#[test]
fn tcp_echo_roundtrip_and_close() {
    let (port, server) = echo_server();
    let port_s = port.to_string();
    let (out, err, rc) = run_script(
        "tcp_echo.lx",
        r#"fn main(): Result<(), str> {
    let port = args()[0].to_i32().unwrap_or(0)
    let mut s = core::net::TcpStream::connect("127.0.0.1", port)?
    defer s.close()
    let msg = "ping\n".to_bytes()
    s.send(&msg[..])?
    s.shutdown()?
    let mut all: Vec<u8> = Vec::new()
    loop {
        let chunk = s.recv(4096)?
        if chunk.len() == 0 {
            break
        }
        all.extend(chunk)
    }
    let mut cs: Vec<char> = Vec::new()
    let mut i: i64 = 0
    while i < (all.len() as i64) {
        cs.push(all[i as usize] as char)
        i = i + 1
    }
    println(str::from_chars(cs))
    s.close()?
    match s.close() {
        Result::Ok(_) => println("idempotent"),
        Result::Err(e) => println(e),
    }
    println(s.is_closed())
    Result::Ok(())
}
"#,
        &[&port_s],
    );
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有告警/错误：{err}");
    assert_eq!(out, "PING\n\nidempotent\ntrue\n");
}

#[test]
fn tcp_connect_refused_propagates_through_main() {
    // 先占一个端口再释放，保证连接被拒；验证 `let _ = connect(...)?` 可在 main 使用，
    // 且 `main(): Result<(), str>` 的 Err 打印到 stderr 并返回退出码 1。
    let listener = bind_test_listener();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let port_s = port.to_string();
    let (out, err, rc) = run_script(
        "tcp_refused.lx",
        r#"fn main(): Result<(), str> {
    let port = args()[0].to_i32().unwrap_or(0)
    let _ = core::net::TcpStream::connect("127.0.0.1", port)?
    println("unexpected")
    Result::Ok(())
}
"#,
        &[&port_s],
    );
    assert_eq!(rc, 1, "stdout: {out}\nstderr: {err}");
    assert_eq!(out, "", "stderr: {err}");
    assert!(
        err.contains("error:") && err.contains("connect"),
        "stderr: {err}"
    );
}

#[test]
fn tcp_recv_timeout() {
    let listener = bind_test_listener();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (c, _) = listener.accept().unwrap();
        thread::sleep(Duration::from_millis(500));
        drop(c);
    });
    let port_s = port.to_string();
    let (out, err, rc) = run_script(
        "tcp_timeout.lx",
        r#"fn main(): Result<(), str> {
    let port = args()[0].to_i32().unwrap_or(0)
    let mut s = core::net::TcpStream::connect("127.0.0.1", port)?
    defer s.close()
    s.set_timeout(150)?
    match s.recv(16) {
        Result::Ok(v) => println(`ok ${v.len()}`),
        Result::Err(e) => println(e),
    }
    Result::Ok(())
}
"#,
        &[&port_s],
    );
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out, "timeout\n", "stderr: {err}");
}

fn http_server(port_slot: Arc<AtomicBool>, stop: Arc<AtomicBool>) -> (u16, thread::JoinHandle<()>) {
    let listener = bind_test_listener();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let h = thread::spawn(move || {
        // 上限只防测试异常时线程悬挂；正常由 handled==4 或 stop 退出，避免并行负载下过早超时后端口被复用。
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut handled = 0;
        while handled < 4 && !stop.load(Ordering::SeqCst) && Instant::now() < deadline {
            match listener.accept() {
                Ok((mut c, _)) => {
                    c.set_nonblocking(false).unwrap();
                    handled += 1;
                    c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    let mut data = Vec::new();
                    let mut tmp = [0u8; 1024];
                    while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = match c.read(&mut tmp) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        data.extend_from_slice(&tmp[..n]);
                    }
                    let head_end = data
                        .windows(4)
                        .position(|w| w == b"\r\n\r\n")
                        .map(|i| i + 4)
                        .unwrap_or(data.len());
                    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
                    let mut lines = head.lines();
                    let first = lines.next().unwrap_or("");
                    let parts: Vec<&str> = first.split_whitespace().collect();
                    let method = parts.first().copied().unwrap_or("");
                    let path = parts.get(1).copied().unwrap_or("/");
                    let mut content_length = 0usize;
                    for l in lines {
                        if let Some((k, v)) = l.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                content_length = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    let mut body = data[head_end..].to_vec();
                    while body.len() < content_length {
                        let n = match c.read(&mut tmp) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        body.extend_from_slice(&tmp[..n]);
                    }
                    let resp: Vec<u8> = match path {
                        "/hello" => b"HTTP/1.1 200 OK\r\nX-Test: AbC\r\nContent-Length: 11\r\n\r\nhello world".to_vec(),
                        "/chunked" => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;ext=1\r\nHello\r\n6\r\n world\r\n0\r\n\r\n".to_vec(),
                        "/close" => b"HTTP/1.1 404 Not Found\r\n\r\nno length".to_vec(),
                        "/echo" => {
                            let mut payload = format!("{}:", method).into_bytes();
                            payload.extend_from_slice(&body);
                            let mut r = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                                payload.len()
                            )
                            .into_bytes();
                            r.extend_from_slice(&payload);
                            r
                        }
                        _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec(),
                    };
                    let _ = c.write_all(&resp);
                    let _ = c.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
        port_slot.store(handled >= 4, Ordering::SeqCst);
    });
    (port, h)
}

#[test]
fn http_get_post_framing_and_errors() {
    let ok = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let (port, server) = http_server(ok.clone(), stop.clone());
    let base = format!("http://127.0.0.1:{port}");
    let script = format!(
        r#"use core::http::HttpResponse;
use core::http::get;
use core::http::post;

fn show(label: str, r: Result<HttpResponse, str>) {{
    match r {{
        Result::Ok(res) => {{
            println(`${{label}} ${{res.status}} ${{res.header("x-test").unwrap_or("none")}} ${{res.text()}}`)
        }}
        Result::Err(e) => println(`${{label}} ERR ${{e}}`),
    }}
}}

fn main() {{
    show("hello", get("{base}/hello"))
    show("chunked", get("{base}/chunked"))
    show("close", get("{base}/close"))
    show("post", post("{base}/echo", "text/plain", "abc"))
    show("https", get("https://"))
    show("bad", get("ftp://x"))
}}
"#
    );
    let (out, err, rc) = run_script("http_client.lx", &script, &[]);
    stop.store(true, Ordering::SeqCst);
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "hello 200 AbC hello world\n\
         chunked 200 none Hello world\n\
         close 404 none no length\n\
         post 200 none POST:abc\n\
         https ERR HTTP: URL 缺少主机\n\
         bad ERR HTTP: 仅支持 http:// 或 https:// URL\n"
    );
    assert!(ok.load(Ordering::SeqCst));
}

#[test]
fn async_main_fetches_via_spawn_blocking() {
    // 单请求服务器：复用 http_server 但只要求一个连接时直接用其四请求循环会阻塞到 deadline；
    // 这里定制一个只处理 /hello 的监听器。
    let listener = bind_test_listener();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((mut c, _)) => {
                    c.set_nonblocking(false).unwrap();
                    c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    let mut data = Vec::new();
                    let mut tmp = [0u8; 1024];
                    while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = match c.read(&mut tmp) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        data.extend_from_slice(&tmp[..n]);
                    }
                    let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nasync");
                    let _ = c.flush();
                    return;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });
    let script = format!(
        r#"use core::http::HttpResponse;
use core::http::get;

async fn fetch(url: str): Result<HttpResponse, str> {{
    let h = spawn_blocking {{ get(url) }}
    return h.await
}}

async fn main(): Result<(), str> {{
    let res = fetch("http://127.0.0.1:{port}/hello").await?
    println(`async ${{res.status}} ${{res.text()}}`)
    Result::Ok(())
}}
"#
    );
    let (out, err, rc) = run_script("http_async.lx", &script, &[]);
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "async 200 async\n");
}

#[test]
fn async_main_result_err_prints_stderr_and_exits_1() {
    let (out, err, rc) = run_script(
        "async_main_err.lx",
        r#"async fn main(): Result<(), str> {
    yield_now().await
    Result::Err("async boom")
}
"#,
        &[],
    );
    assert_eq!(rc, 1, "stdout: {out}\nstderr: {err}");
    assert_eq!(out, "");
    assert!(err.contains("error: async boom"), "stderr: {err}");
}

fn run_script_env(
    name: &str,
    src: &str,
    args: &[&str],
    envs: &[(&str, &str)],
) -> (String, String, i32) {
    let p = write_script(name, src);
    let mut argv = vec!["run", p.to_str().unwrap(), "--"];
    argv.extend_from_slice(args);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.args(&argv);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("启动 lx");
    (
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

#[test]
fn async_tcp_connect_hostname_uses_resolver_pool() {
    // 非 IP 字面量走异步 resolver 线程池；localhost 可能先返回 ::1 再返回 127.0.0.1，
    // 服务端只监听 IPv4 时由候选地址回退完成连接。
    let (out, err, rc) = run_script_env(
        "async_dns_hostname.lx",
        r#"async fn main(): Result<(), str> {
    let b = core::net::TcpListener::bind("127.0.0.1", 0)
    let mut listener = b?
    defer listener.close()
    let port = listener.local_port()?
    let c = core::net::AsyncTcpStream::connect("localhost", port).await
    let mut client = c?
    defer client.close()
    let a = listener.accept()
    let mut server = a?
    defer server.close()
    let msg = "ok\n".to_bytes()
    let sr = client.send(&msg[..]).await
    sr?
    let got = server.recv(16)?
    println(got.len() as i64)
    let q = client.quiesce().await
    q?
    client.close()?
    Result::Ok(())
}
"#,
        &[],
        &[("LX_DNS_THREADS", "2")],
    );
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "3\n");
}

#[test]
fn async_tcp_connect_dns_timeout_is_non_blocking_and_retryable() {
    // 放大解析耗时 3000ms：40ms 超时必须按 deadline 触发且不能被 getaddrinfo 阻塞，
    // 被取消的解析 job 丢弃后，后续 connect 仍可正常解析并建立连接。
    let (out, err, rc) = run_script_env(
        "async_dns_timeout.lx",
        r#"async fn main(): Result<(), str> {
    let b = core::net::TcpListener::bind("127.0.0.1", 0)
    let mut listener = b?
    defer listener.close()
    let port = listener.local_port()?
    let t0 = monotonic_ms()
    let r = with_timeout(deadline_in(40), core::net::AsyncTcpStream::connect("localhost", port)).await
    let dt = monotonic_ms() - t0
    let timed_out = match r {
        Result::Err(_) => true,
        Result::Ok(_) => false,
    }
    println(timed_out)
    println(dt < 2000)
    let c = core::net::AsyncTcpStream::connect("localhost", port).await
    let mut client = c?
    defer client.close()
    let a = listener.accept()
    let mut server = a?
    defer server.close()
    let q = client.quiesce().await
    q?
    client.close()?
    Result::Ok(())
}
"#,
        &[],
        &[("LX_DNS_TEST_DELAY_MS", "3000"), ("LX_DNS_THREADS", "2")],
    );
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "true\ntrue\n");
}

/// `tests/core/net.lx`：离线确定性错误路径（端口校验）。
#[test]
fn core_net_offline_errors() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/core/net.lx");
    let (out, err, rc) = lx(&["run", entry.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "connect: 端口必须在 1..65535\nconnect: 端口必须在 1..65535\nlisten: 端口必须在 0..65535\nlisten: 主机为空\nset_timeout: 毫秒数不能为负\nlisten_timeout_ok true\nTcpListener: 已关闭\n"
    );
}

/// `tests/core/http.lx`：离线确定性错误路径（协议/URL 校验）。
#[test]
fn core_http_offline_errors() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/core/http.lx");
    let (out, err, rc) = lx(&["run", entry.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "HTTP: URL 缺少主机\nHTTP: 仅支持 http:// 或 https:// URL\nHTTP: URL 端口必须在 1..65535\nHTTP: URL 缺少主机\nHTTP: URL 缺少主机\nHTTP: 请求头名称非法\nHTTP: 请求头值包含非法换行\nHTTP: 不允许自定义托管请求头 Host\nHTTP: 超时不能为负\nHTTP: 重定向次数必须在 0..10\nHTTP: 请求方法非法\nchunked_end 15\nchunked_ext 29\nchunked_part -1\nchunked_bad -2\nidem true false true\nkeep true\nkeep_close false\nkeep_10 false\npool 0\n"
    );
}

/// `core::net::TcpStream` 声明了 `close()`，属于 `MustClose`：忘记 close 应告警 W0101。
#[test]
fn tcp_missing_close_warns_w0101() {
    let p = write_script(
        "tcp_must_close.lx",
        r#"use core::net::TcpStream

fn main(): Result<(), str> {
    let s = TcpStream::connect("127.0.0.1", 0)?
    println(s.is_closed())
    Result::Ok(())
}
"#,
    );
    let (_out, err, rc) = lx(&["check", p.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.contains("W0101"), "stderr: {err}");
    assert!(err.contains("core::net::TcpStream"), "stderr: {err}");
}

#[test]
fn tcp_listener_accept_roundtrip_and_local_port() {
    // 先在 lx 里绑定临时端口并读取 local_port，再由 Rust 客户端连上完成收发。
    let probe = write_script(
        "tcp_listener_port.lx",
        r#"fn main(): Result<(), str> {
    let mut l = core::net::TcpListener::bind("127.0.0.1", 0)?
    defer l.close()
    let p = l.local_port()?
    if p > 0 {
        println("positive")
    }
    println(p)
    Result::Ok(())
}
"#,
    );
    let (out, err, rc) = lx(&["run", probe.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有告警/错误：{err}");
    let mut lines = out.lines();
    assert_eq!(lines.next(), Some("positive"));
    let port: u16 = lines.next().expect("端口行").parse().expect("端口数字");

    // 用同端口启动服务端脚本，等它 accept 后回显客户端发来的内容。
    let script = write_script(
        "tcp_listener_echo.lx",
        r#"fn main(): Result<(), str> {
    let port = args()[0].to_i32().unwrap_or(0)
    let mut l = core::net::TcpListener::bind("127.0.0.1", port)?
    defer l.close()
    println("ready")
    let mut c = l.accept()?
    defer c.close()
    let data = c.recv(64)?
    c.send(&data[..])?
    c.shutdown()?
    println(c.local_port()? > 0)
    Result::Ok(())
}
"#,
    );
    let port_s = port.to_string();
    let child = Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(["run", script.to_str().unwrap(), "--", &port_s])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("启动 lx 服务端");
    let mut stream = None;
    for _ in 0..500 {
        if let Ok(s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
            stream = Some(s);
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let mut stream = stream.expect("连上 lx 监听端口");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(b"hello\n").unwrap();
    stream.flush().unwrap();
    let mut back = Vec::new();
    stream.read_to_end(&mut back).unwrap();
    assert_eq!(back, b"hello\n");
    let out = child.wait_with_output().expect("等待 lx 服务端");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    assert!(stderr.is_empty(), "不应有告警/错误：{stderr}");
    assert_eq!(stdout, "ready\ntrue\n");
}

#[test]
fn tcp_listener_missing_close_warns_w0101() {
    let p = write_script(
        "tcp_listener_must_close.lx",
        r#"use core::net::TcpListener

fn main(): Result<(), str> {
    let l = TcpListener::bind("127.0.0.1", 0)?
    println(l.local_port()? > 0)
    Result::Ok(())
}
"#,
    );
    let (_out, err, rc) = lx(&["check", p.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.contains("W0101"), "stderr: {err}");
    assert!(err.contains("TcpListener"), "stderr: {err}");
}

#[test]
fn http_request_builder_headers_redirects_and_timeout() {
    // 脚本化 HTTP 服务端：按路径返回固定响应，处理 12 个请求。
    let listener = bind_test_listener();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut handled = 0;
        while handled < 14 && Instant::now() < deadline {
            match listener.accept() {
                Ok((mut c, _)) => {
                    c.set_nonblocking(false).unwrap();
                    handled += 1;
                    c.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
                    let mut data = Vec::new();
                    let mut tmp = [0u8; 1024];
                    while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = match c.read(&mut tmp) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        data.extend_from_slice(&tmp[..n]);
                    }
                    let head_end = data
                        .windows(4)
                        .position(|w| w == b"\r\n\r\n")
                        .map(|i| i + 4)
                        .unwrap_or(data.len());
                    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
                    let mut lines = head.lines();
                    let first = lines.next().unwrap_or("");
                    let parts: Vec<&str> = first.split_whitespace().collect();
                    let method = parts.first().copied().unwrap_or("");
                    let path = parts.get(1).copied().unwrap_or("/");
                    let mut content_length = 0usize;
                    let mut x_custom = String::new();
                    for l in lines {
                        if let Some((k, v)) = l.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                content_length = v.trim().parse().unwrap_or(0);
                            }
                            if k.trim().eq_ignore_ascii_case("x-custom") {
                                x_custom = v.trim().to_string();
                            }
                        }
                    }
                    let mut body = data[head_end..].to_vec();
                    while body.len() < content_length {
                        let n = match c.read(&mut tmp) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        body.extend_from_slice(&tmp[..n]);
                    }
                    let body_s = String::from_utf8_lossy(&body).to_string();
                    let resp: Vec<u8> = match path {
                        "/custom" => {
                            let payload = format!("{method} {body_s} {x_custom}");
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                payload.len(),
                                payload
                            )
                            .into_bytes()
                        }
                        "/start" => b"HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                        "/final" => b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nfinal".to_vec(),
                        "/post-start" => b"HTTP/1.1 307 Temporary Redirect\r\nLocation: /next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                        "/next" => {
                            let payload = format!("POST:{body_s}");
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                payload.len(),
                                payload
                            )
                            .into_bytes()
                        }
                        "/see-other" => b"HTTP/1.1 303 See Other\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                        "/dir/start" => b"HTTP/1.1 302 Found\r\nLocation: next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                        "/dir/next" => b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nrel".to_vec(),
                        "/loop" => b"HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                        "/missing" => b"HTTP/1.1 302 Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                        "/slow" => {
                            thread::sleep(Duration::from_millis(400));
                            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nslow".to_vec()
                        }
                        _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    };
                    let _ = c.write_all(&resp);
                    let _ = c.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });
    let base = format!("http://127.0.0.1:{port}");
    let script = format!(
        r#"use core::http::HttpRequest;
use core::http::HttpResponse;

fn show(label: str, r: Result<HttpResponse, str>) {{
    match r {{
        Result::Ok(res) => println(`${{label}} ${{res.status}} ${{res.text()}}`),
        Result::Err(e) => println(`${{label}} ERR ${{e}}`),
    }}
}}

fn main() {{
    let mut req = HttpRequest::new("PUT", "{base}/custom")
    match req.set_header("X-Custom", "AbC") {{
        Result::Ok(_) => {{}},
        Result::Err(e) => println(e),
    }}
    req.set_body_str("text/plain", "xyz")
    show("custom", req.send())

    let mut redir = HttpRequest::get("{base}/start")
    let _ = redir.set_follow_redirects(3)
    show("redirect", redir.send())

    let mut post307 = HttpRequest::post("{base}/post-start")
    post307.set_body_str("text/plain", "xx")
    let _ = post307.set_follow_redirects(3)
    show("307", post307.send())

    let mut post303 = HttpRequest::post("{base}/see-other")
    post303.set_body_str("text/plain", "yy")
    let _ = post303.set_follow_redirects(2)
    show("303", post303.send())

    let mut rel = HttpRequest::get("{base}/dir/start")
    let _ = rel.set_follow_redirects(2)
    show("rel", rel.send())

    let mut loop_req = HttpRequest::get("{base}/loop")
    let _ = loop_req.set_follow_redirects(2)
    show("loop", loop_req.send())

    let mut missing = HttpRequest::get("{base}/missing")
    let _ = missing.set_follow_redirects(1)
    show("missing", missing.send())

    let mut badh = HttpRequest::get("{base}/custom")
    match badh.set_header("Bad Name", "v") {{
        Result::Ok(_) => println("badhdr ok?"),
        Result::Err(e) => println(`badhdr ERR ${{e}}`),
    }}
    let mut badv = HttpRequest::get("{base}/custom")
    match badv.set_header("X-Test", "a\nb") {{
        Result::Ok(_) => println("badval ok?"),
        Result::Err(e) => println(`badval ERR ${{e}}`),
    }}
    let mut hosth = HttpRequest::get("{base}/custom")
    match hosth.set_header("Host", "evil") {{
        Result::Ok(_) => println("host ok?"),
        Result::Err(e) => println(`host ERR ${{e}}`),
    }}
    let mut neg = HttpRequest::get("{base}/custom")
    match neg.set_timeout_ms(-1) {{
        Result::Ok(_) => println("neg ok?"),
        Result::Err(e) => println(`neg ERR ${{e}}`),
    }}
    let mut many = HttpRequest::get("{base}/custom")
    match many.set_follow_redirects(11) {{
        Result::Ok(_) => println("redir ok?"),
        Result::Err(e) => println(`redir ERR ${{e}}`),
    }}
    let mut slow = HttpRequest::get("{base}/slow")
    let _ = slow.set_timeout_ms(100)
    show("timeout", slow.send())
}}
"#
    );
    let (out, err, rc) = run_script("http_builder.lx", &script, &[]);
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "custom 200 PUT xyz AbC\n\
         redirect 200 final\n\
         307 200 POST:xx\n\
         303 200 final\n\
         rel 200 rel\n\
         loop ERR HTTP: 重定向次数超过上限\n\
         missing ERR HTTP: 重定向响应缺少 Location\n\
         badhdr ERR HTTP: 请求头名称非法\n\
         badval ERR HTTP: 请求头值包含非法换行\n\
         host ERR HTTP: 不允许自定义托管请求头 Host\n\
         neg ERR HTTP: 超时不能为负\n\
         redir ERR HTTP: 重定向次数必须在 0..10\n\
         timeout ERR timeout\n"
    );
}

#[test]
fn async_tcp_stream_roundtrip_and_two_phase_close() {
    // 异步客户端走 runtime fd waiter poller：echo 服务端延迟回复，验证 recv 真等待；
    // 未 quiesce 时 close 返回 Err，quiesce 后 close 幂等成功。
    let listener = bind_test_listener();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut c, _) = listener.accept().unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 64];
        loop {
            let n = c.read(&mut tmp).unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if buf.contains(&b'\n') {
                break;
            }
        }
        thread::sleep(Duration::from_millis(80));
        let text = String::from_utf8_lossy(&buf).to_uppercase();
        let _ = c.write_all(text.as_bytes());
        let _ = c.flush();
    });
    let port_s = port.to_string();
    let (out, err, rc) = run_script(
        "async_tcp_echo.lx",
        r#"async fn main(): Result<(), str> {
    let port = args()[0].to_i32().unwrap_or(0)
    let c = core::net::AsyncTcpStream::connect("127.0.0.1", port).await
    let mut s = c?
    let msg = "ping\n".to_bytes()
    let sr = s.send(&msg[..]).await
    sr?
    let cr = s.recv(64).await
    let got = cr?
    let mut cs: Vec<char> = Vec::new()
    let mut i: i64 = 0
    while i < (got.len() as i64) {
        cs.push(got[i as usize] as char)
        i = i + 1
    }
    println("reply:" + str::from_chars(cs))
    match s.close() {
        Result::Ok(_) => println("early-ok?"),
        Result::Err(_) => println("early-err"),
    }
    let q = s.quiesce().await
    q?
    let q2 = s.quiesce().await
    match q2 {
        Result::Ok(_) => println("quiesce-idempotent"),
        Result::Err(_) => println("quiesce-twice-err?"),
    }
    let cl = s.close()
    cl?
    let cl2 = s.close()
    cl2?
    println("closed-idempotent")
    println(s.is_closed())
    let q3 = s.quiesce().await
    match q3 {
        Result::Ok(_) => println("after-close-ok?"),
        Result::Err(_) => println("after-close-err"),
    }
    Result::Ok(())
}
"#,
        &[&port_s],
    );
    let _ = server.join();
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "reply:PING\n\nearly-err\nquiesce-idempotent\nclosed-idempotent\ntrue\nafter-close-err\n"
    );
}

#[test]
fn async_tcp_poller_multiplexes_concurrent_sockets() {
    // 两个 AsyncTcpStream 同时在全局 fd waiter poller 上等待 recv：
    // 服务端收齐两路请求后统一延迟回复，验证单个 poller 线程同时看多个 fd
    // 且唤醒通道在挂起/恢复时正常工作；输出按任务句柄顺序稳定。
    let listener = bind_test_listener();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut c1, _) = listener.accept().unwrap();
        let (mut c2, _) = listener.accept().unwrap();
        c1.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c2.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut b1 = [0u8; 3];
        let mut b2 = [0u8; 3];
        c1.read_exact(&mut b1).unwrap();
        c2.read_exact(&mut b2).unwrap();
        thread::sleep(Duration::from_millis(80));
        let r1 = String::from_utf8_lossy(&b1).to_uppercase();
        let r2 = String::from_utf8_lossy(&b2).to_uppercase();
        let _ = c1.write_all(r1.as_bytes());
        let _ = c1.flush();
        let _ = c2.write_all(r2.as_bytes());
        let _ = c2.flush();
    });
    let port_s = port.to_string();
    let (out, err, rc) = run_script(
        "async_tcp_poller_multi.lx",
        r#"async fn worker(tag: str): Result<str, str> {
    let port = args()[0].to_i32().unwrap_or(0)
    let c = core::net::AsyncTcpStream::connect("127.0.0.1", port).await
    let mut s = c?
    defer s.close()
    let msg = tag.to_bytes()
    let sr = s.send(&msg[..]).await
    sr?
    let rr = s.recv(32).await
    let got = rr?
    let mut cs: Vec<char> = Vec::new()
    let mut i: i64 = 0
    while i < (got.len() as i64) {
        cs.push(got[i as usize] as char)
        i = i + 1
    }
    Result::Ok(str::from_chars(cs))
}
async fn main(): Result<(), str> {
    let port = args()[0].to_i32().unwrap_or(0)
    task_group {
        let h1 = spawn worker("one").await
        let h2 = spawn worker("two").await
        let v1: Result<str, str> = h1.await
        let v2: Result<str, str> = h2.await
        let r1 = v1?
        let r2 = v2?
        println(r1)
        println(r2)
    }
    Result::Ok(())
}
"#,
        &[&port_s],
    );
    let _ = server.join();
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "ONE\nTWO\n");
}

#[test]
fn async_tcp_stream_connect_refused_and_drop_releases() {
    let listener = bind_test_listener();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let port_s = port.to_string();
    let (out, err, rc) = run_script(
        "async_tcp_refused.lx",
        r#"async fn main(): Result<(), str> {
    let port = args()[0].to_i32().unwrap_or(0)
    let c = core::net::AsyncTcpStream::connect("127.0.0.1", port).await
    match c {
        Result::Ok(_) => println("unexpected"),
        Result::Err(e) => {
            if e.len() > 0 {
                println("refused")
            } else {
                println("empty-err")
            }
        }
    }
    Result::Ok(())
}
"#,
        &[&port_s],
    );
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "refused\n");
}

#[test]
fn async_tcp_recv_timeout_cancels_state_machine() {
    // with_timeout 超时要向下取消 AsyncTcpStream::recv 状态机 future 当前挂起
    // 的内层 net_async_recv（注销 fd waiter），之后 quiesce/close 正常收尾。
    let listener = bind_test_listener();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut c, _) = listener.accept().unwrap();
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut tmp = [0u8; 16];
        let _ = c.read(&mut tmp);
        thread::sleep(Duration::from_millis(250));
    });
    let port_s = port.to_string();
    let (out, err, rc) = run_script(
        "async_tcp_recv_timeout.lx",
        r#"async fn recvTimeout(): Result<i64, str> {
    let port = args()[0].to_i32().unwrap_or(0)
    let c = core::net::AsyncTcpStream::connect("127.0.0.1", port).await
    let mut s = c?
    let r = with_timeout(deadline_in(40), s.recv(64)).await
    let timed_out = match r {
        Result::Ok(_) => false,
        Result::Err(_) => true,
    }
    let n = pending_timers()
    let q = s.quiesce().await
    q?
    let cl = s.close()
    cl?
    if timed_out && n == 0 {
        Result::Ok(1)
    } else {
        Result::Ok(0)
    }
}
fn main() {
    task_group {
        let h = spawn recvTimeout().await
        let r: Result<i64, str> = h.await
        match r {
            Result::Ok(v) => println(v),
            Result::Err(e) => println(e),
        }
    }
}
"#,
        &[&port_s],
    );
    let _ = server.join();
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "1\n");
}

#[test]
fn core_async_tcp_listener_case_runs() {
    let entry = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core/async_tcp_listener.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    assert_eq!(
        stdout,
        "server got:\n5\nclient got:\n4\nlistener closed before:\nfalse\nlistener closed after:\ntrue\n"
    );
}

#[test]
fn async_tcp_listener_accept_timeout_keeps_listener_and_retries() {
    // with_timeout 取消 AsyncTcpListener::accept 只摘 fd waiter，不关闭监听 fd；
    // 之后可以继续 accept；关闭后 local_port/accept 返回 Err，close 幂等。
    let (out, err, rc) = run_script(
        "async_tcp_listener_cancel.lx",
        r#"fn clientOnce(port: i32): Result<i64, str> {
    let c = core::net::TcpStream::connect("127.0.0.1", port)
    let mut s = c?
    let msg = "z".to_bytes()
    let sr = s.send(&msg[..])
    sr?
    let cl = s.close()
    cl?
    Result::Ok(1)
}

fn startClient(port: i32): JoinHandle<Result<i64, str>> {
    spawn_thread { clientOnce(port) }
}

async fn main(): Result<(), str> {
    let bad = core::net::AsyncTcpListener::bind("127.0.0.1", 70000).await
    let bad_ok = match bad { Result::Ok(_) => false, Result::Err(_) => true }
    println(bad_ok)

    let b = core::net::AsyncTcpListener::bind("127.0.0.1", 0).await
    let mut listener = b?
    defer listener.close()
    let lp = listener.local_port()
    let port = lp?

    let r = with_timeout(deadline_in(40), listener.accept()).await
    let timed_out = match r { Result::Ok(_) => false, Result::Err(_) => true }
    println(timed_out)
    println(pending_timers())
    println(listener.is_closed())

    let h = startClient(port)
    let a = listener.accept().await
    let mut s = a?
    defer s.close()
    let rr = s.recv(16).await
    let got = rr?
    println(got.len() as i64)
    let q = s.quiesce().await
    q?
    let cl = s.close()
    cl?
    let res = h.await
    let n = res?
    println(n)

    let cl2 = listener.close()
    cl2?
    let cl3 = listener.close()
    cl3?
    println(listener.is_closed())
    let lp2 = listener.local_port()
    let lp2_err = match lp2 { Result::Ok(_) => false, Result::Err(_) => true }
    println(lp2_err)
    let a2 = listener.accept().await
    let a2_err = match a2 { Result::Ok(_) => false, Result::Err(_) => true }
    println(a2_err)
    Result::Ok(())
}
"#,
        &[],
    );
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "true\ntrue\n0\nfalse\n1\n1\ntrue\ntrue\ntrue\n");
}

#[test]
fn core_async_tcp_stream_case_runs() {
    let entry = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core/async_tcp_stream.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    assert_eq!(
        stdout,
        "server got:\n5\nclient got:\n1\nquiesce twice ok:\ntrue\nclient closed:\ntrue\nquiesce after close:\nerr\n"
    );
}

fn async_http_server(stop: Arc<AtomicBool>) -> (u16, thread::JoinHandle<()>) {
    let listener = bind_test_listener();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let h = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !stop.load(Ordering::SeqCst) && Instant::now() < deadline {
            match listener.accept() {
                Ok((mut c, _)) => {
                    c.set_nonblocking(false).unwrap();
                    c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    let mut data = Vec::new();
                    let mut tmp = [0u8; 1024];
                    while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = match c.read(&mut tmp) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        data.extend_from_slice(&tmp[..n]);
                    }
                    let head_end = data
                        .windows(4)
                        .position(|w| w == b"\r\n\r\n")
                        .map(|i| i + 4)
                        .unwrap_or(data.len());
                    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
                    let mut lines = head.lines();
                    let first = lines.next().unwrap_or("");
                    let parts: Vec<&str> = first.split_whitespace().collect();
                    let method = parts.first().copied().unwrap_or("");
                    let path = parts.get(1).copied().unwrap_or("/");
                    let mut content_length = 0usize;
                    for l in lines {
                        if let Some((k, v)) = l.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                content_length = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    let mut body = data[head_end..].to_vec();
                    while body.len() < content_length {
                        let n = match c.read(&mut tmp) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        body.extend_from_slice(&tmp[..n]);
                    }
                    let body = &body[..body.len().min(content_length)];
                    match path {
                        "/slow" => {
                            thread::sleep(Duration::from_millis(250));
                            let _ =
                                c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nslow");
                        }
                        "/slowbody" => {
                            let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n");
                            let _ = c.flush();
                            thread::sleep(Duration::from_millis(250));
                            let _ = c.write_all(b"late!");
                        }
                        "/redirect" => {
                            let _ = c.write_all(
                                b"HTTP/1.1 302 Found\r\nLocation: /hello\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                        "/r303" => {
                            let _ = c.write_all(
                                b"HTTP/1.1 303 See Other\r\nLocation: /echo\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                        "/r307" => {
                            let _ = c.write_all(
                                b"HTTP/1.1 307 Temporary Redirect\r\nLocation: /echo\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                        "/loop" => {
                            let _ = c.write_all(
                                b"HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                        "/noloc" => {
                            let _ = c.write_all(
                                b"HTTP/1.1 302 Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                        "/hello" => {
                            let _ = c.write_all(
                                b"HTTP/1.1 200 OK\r\nX-Test: AbC\r\nContent-Length: 11\r\nConnection: close\r\n\r\nhello world",
                            );
                        }
                        "/chunked" => {
                            let _ = c.write_all(
                                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nHello\r\n6\r\n world\r\n0\r\n\r\n",
                            );
                        }
                        "/close" => {
                            let _ = c.write_all(
                                b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\nno length",
                            );
                        }
                        "/echo" => {
                            let mut payload = format!("{}:", method).into_bytes();
                            payload.extend_from_slice(body);
                            let mut r = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                payload.len()
                            )
                            .into_bytes();
                            r.extend_from_slice(&payload);
                            let _ = c.write_all(&r);
                        }
                        _ => {
                            let _ = c.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                    }
                    let _ = c.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(3));
                }
                Err(_) => break,
            }
        }
    });
    (port, h)
}

#[test]
fn async_http_client_get_post_redirect_and_timeout() {
    let stop = Arc::new(AtomicBool::new(false));
    let (port, server) = async_http_server(stop.clone());
    let port_s = port.to_string();
    let script = r#"use core::http::HttpResponse;
use core::http_async::get;
use core::http_async::post;
use core::http_async::post_bytes;
use core::http_async::request;

fn show(label: str, r: Result<HttpResponse, str>) {
    match r {
        Result::Ok(res) => {
            println(`${label} ${res.status} ${res.header("x-test").unwrap_or("none")} ${res.text()}`)
        }
        Result::Err(e) => println(`${label} ERR ${e}`),
    }
}

async fn main(): Result<(), str> {
    let base = "http://127.0.0.1:" + args()[0]
    let r_hello = get(base + "/hello").await
    show("hello", r_hello)
    let r_chunked = get(base + "/chunked").await
    show("chunked", r_chunked)
    let r_close = get(base + "/close").await
    show("close", r_close)
    let r_post = post(base + "/echo", "text/plain", "abc").await
    show("post", r_post)
    let bb = "xyz".to_bytes()
    let r_postb = post_bytes(base + "/echo", "application/octet-stream", &bb[..]).await
    show("postb", r_postb)
    let hs: Vec<(str, str)> = Vec::new()
    let empty: Vec<u8> = Vec::new()
    let r_redirect = request("GET", base + "/redirect", &hs, "", &empty[..], false, 3).await
    show("redirect", r_redirect)
    let r_loop = request("GET", base + "/loop", &hs, "", &empty[..], false, 2).await
    show("loop", r_loop)
    let r_noloc = request("GET", base + "/noloc", &hs, "", &empty[..], false, 2).await
    show("noloc", r_noloc)
    let pbody = "abc".to_bytes()
    let r_303 = request("POST", base + "/r303", &hs, "text/plain", &pbody[..], true, 1).await
    show("r303", r_303)
    let r_307 = request("POST", base + "/r307", &hs, "text/plain", &pbody[..], true, 1).await
    show("r307", r_307)

    let t0 = monotonic_ms()
    let tr = with_timeout(deadline_in(40), get(base + "/slow")).await
    let timed_out = match tr {
        Result::Err(_) => true,
        Result::Ok(_) => false,
    }
    let dt = monotonic_ms() - t0
    println(`timeout ${timed_out} ${dt < 1000} ${pending_timers()}`)

    let t1 = monotonic_ms()
    let tr2 = with_timeout(deadline_in(40), get(base + "/slowbody")).await
    let timed_out2 = match tr2 {
        Result::Err(_) => true,
        Result::Ok(_) => false,
    }
    let dt2 = monotonic_ms() - t1
    println(`timeout_body ${timed_out2} ${dt2 < 1000} ${pending_timers()}`)

    let r_after = get(base + "/hello").await
    show("after", r_after)
    Result::Ok(())
}
"#;
    let (out, err, rc) = run_script("async_http_client.lx", script, &[&port_s]);
    stop.store(true, Ordering::SeqCst);
    let _ = server.join();
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "hello 200 AbC hello world\n\
         chunked 200 none Hello world\n\
         close 404 none no length\n\
         post 200 none POST:abc\n\
         postb 200 none POST:xyz\n\
         redirect 200 AbC hello world\n\
         loop ERR HTTP: 重定向次数超过上限\n\
         noloc ERR HTTP: 重定向响应缺少 Location\n\
         r303 200 none GET:\n\
         r307 200 none POST:abc\n\
         timeout true true 0\n\
         timeout_body true true 0\n\
         after 200 AbC hello world\n"
    );
}

#[test]
fn core_async_http_case_runs() {
    let entry = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core/async_http.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    assert_eq!(
        stdout,
        "hello: 200 AbC hello world\npost: 200 none POST:abc\nredirect: 200 none hello world\nhttps: ERR HTTP: URL 缺少主机\n"
    );
}
