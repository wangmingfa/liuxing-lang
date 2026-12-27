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
        r#"fn report<T>(ok_msg: str, r: T?) {
    if r.is_some() { println(ok_msg) }
}

fn main(): () raise str {
    let port = args()[0].to_i32().unwrap_or(0)
    let mut s = core::net::TcpStream::connect("127.0.0.1", port)
    defer s.close()
    let msg = "ping\n".to_bytes()
    s.send(&msg[..])
    s.shutdown()
    let mut all: Vec<u8> = Vec::new()
    loop {
        let chunk = s.recv(4096)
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
    s.close()
    report("idempotent", s.close() or { println(e); None })
    println(s.is_closed())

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
        r#"fn main(): () raise str {
    let port = args()[0].to_i32().unwrap_or(0)
    let _ = core::net::TcpStream::connect("127.0.0.1", port)
    println("unexpected")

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
        r#"fn main(): () raise str {
    let port = args()[0].to_i32().unwrap_or(0)
    let mut s = core::net::TcpStream::connect("127.0.0.1", port)
    defer s.close()
    s.set_timeout(150)
    let r: Vec<u8>? = s.recv(16) or { println(e); let n: Vec<u8>? = None; n }
    match r {
        Some(v) => println(`ok ${v.len()}`),
        None => {},
    }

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

fn show(label: str, r: HttpResponse?) {{
    match r {{
        Some(res) => {{
            println(`${{label}} ${{res.status}} ${{res.header("x-test").unwrap_or("none")}} ${{res.text()}}`)
        }}
        None => {{}},
    }}
}}

fn main() {{
    let rr: HttpResponse? = get("{base}/hello") or {{ println("hello ERR " + e); let n: HttpResponse? = None; n }}
    show("hello", rr)
    let rr: HttpResponse? = get("{base}/chunked") or {{ println("chunked ERR " + e); let n: HttpResponse? = None; n }}
    show("chunked", rr)
    let rr: HttpResponse? = get("{base}/close") or {{ println("close ERR " + e); let n: HttpResponse? = None; n }}
    show("close", rr)
    let rr: HttpResponse? = post("{base}/echo", "text/plain", "abc") or {{ println("post ERR " + e); let n: HttpResponse? = None; n }}
    show("post", rr)
    let rr: HttpResponse? = get("https://") or {{ println("https ERR " + e); let n: HttpResponse? = None; n }}
    show("https", rr)
    let rr: HttpResponse? = get("ftp://x") or {{ println("bad ERR " + e); let n: HttpResponse? = None; n }}
    show("bad", rr)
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

fn fetch_sync() {{
    let rr: HttpResponse? = get("http://127.0.0.1:{port}/hello") or {{ println(e); let n: HttpResponse? = None; n }}
    match rr {{
        Some(res) => println(`async ${{res.status}} ${{res.text()}}`),
        None => {{}},
    }}
}}
async fn fetch(): i64 {{
    let h = spawn_blocking {{ fetch_sync() }}
    h.await
    0
}}

async fn main(): () raise str {{
    let x = fetch().await
    if x != 0 {{ println("bad") }}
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
        r#"async fn main(): () raise str {
    yield_now().await
    raise "async boom"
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
        r#"async fn main(): () raise str {
    let b = core::net::TcpListener::bind("127.0.0.1", 0)
    let mut listener = b
    defer listener.close()
    let port = listener.local_port()
    let c = core::net::AsyncTcpStream::connect("localhost", port).await
    let mut client = c
    defer client.close()
    let a = listener.accept()
    let mut server = a
    defer server.close()
    let msg = "ok\n".to_bytes()
    let sr = client.send(&msg[..]).await
    sr
    let got = server.recv(16)
    println(got.len() as i64)
    let q = client.quiesce().await
    q
    client.close()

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
        r#"fn is_err<T>(r: T?): bool { r.is_none() }

async fn connect_opt(host: str, port: i32): core::net::AsyncTcpStream? {
    core::net::AsyncTcpStream::connect(host, port).await or { let _ = e; let n: core::net::AsyncTcpStream? = None; n }
}
async fn main(): () raise str {
    let b = core::net::TcpListener::bind("127.0.0.1", 0)
    let mut listener = b
    defer listener.close()
    let port = listener.local_port()
    let t0 = monotonic_ms()
    let r: core::net::AsyncTcpStream? = with_timeout(deadline_in(40), connect_opt("localhost", port)).await or { let _ = e; let n: core::net::AsyncTcpStream? = None; n }
    let dt = monotonic_ms() - t0
    let timed_out = is_err(r)
    println(timed_out)
    println(dt < 2000)
    let c = core::net::AsyncTcpStream::connect("localhost", port).await
    let mut client = c
    defer client.close()
    let a = listener.accept()
    let mut server = a
    defer server.close()
    let q = client.quiesce().await
    q
    client.close()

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

fn main(): () raise str {
    let s = TcpStream::connect("127.0.0.1", 0)
    println(s.is_closed())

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
        r#"fn main(): () raise str {
    let mut l = core::net::TcpListener::bind("127.0.0.1", 0)
    defer l.close()
    let p = l.local_port()
    if p > 0 {
        println("positive")
    }
    println(p)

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
        r#"fn main(): () raise str {
    let port = args()[0].to_i32().unwrap_or(0)
    let mut l = core::net::TcpListener::bind("127.0.0.1", port)
    defer l.close()
    println("ready")
    let mut c = l.accept()
    defer c.close()
    let data = c.recv(64)
    c.send(&data[..])
    c.shutdown()
    println(c.local_port() > 0)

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

fn main(): () raise str {
    let l = TcpListener::bind("127.0.0.1", 0)
    println(l.local_port() > 0)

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

fn report<T>(ok_msg: str, r: T?) {{
    if r.is_some() {{ println(ok_msg) }}
}}

fn show(label: str, r: HttpResponse?) {{
    match r {{
        Some(res) => println(`${{label}} ${{res.status}} ${{res.text()}}`),
        None => {{}},
    }}
}}

fn main() {{
    let mut req = HttpRequest::new("PUT", "{base}/custom")
    req.set_header("X-Custom", "AbC") or {{ println(e) }}
    req.set_body_str("text/plain", "xyz")
    let rr: HttpResponse? = req.send() or {{ println("custom ERR " + e); let n: HttpResponse? = None; n }}
    show("custom", rr)

    let mut redir = HttpRequest::get("{base}/start")
    redir.set_follow_redirects(3) or {{ let _ = e }}
    let rr: HttpResponse? = redir.send() or {{ println("redirect ERR " + e); let n: HttpResponse? = None; n }}
    show("redirect", rr)

    let mut post307 = HttpRequest::post("{base}/post-start")
    post307.set_body_str("text/plain", "xx")
    post307.set_follow_redirects(3) or {{ let _ = e }}
    let rr: HttpResponse? = post307.send() or {{ println("307 ERR " + e); let n: HttpResponse? = None; n }}
    show("307", rr)

    let mut post303 = HttpRequest::post("{base}/see-other")
    post303.set_body_str("text/plain", "yy")
    post303.set_follow_redirects(2) or {{ let _ = e }}
    let rr: HttpResponse? = post303.send() or {{ println("303 ERR " + e); let n: HttpResponse? = None; n }}
    show("303", rr)

    let mut rel = HttpRequest::get("{base}/dir/start")
    rel.set_follow_redirects(2) or {{ let _ = e }}
    let rr: HttpResponse? = rel.send() or {{ println("rel ERR " + e); let n: HttpResponse? = None; n }}
    show("rel", rr)

    let mut loop_req = HttpRequest::get("{base}/loop")
    loop_req.set_follow_redirects(2) or {{ let _ = e }}
    let rr: HttpResponse? = loop_req.send() or {{ println("loop ERR " + e); let n: HttpResponse? = None; n }}
    show("loop", rr)

    let mut missing = HttpRequest::get("{base}/missing")
    missing.set_follow_redirects(1) or {{ let _ = e }}
    let rr: HttpResponse? = missing.send() or {{ println("missing ERR " + e); let n: HttpResponse? = None; n }}
    show("missing", rr)

    let mut badh = HttpRequest::get("{base}/custom")
    report("badhdr ok", badh.set_header("Bad Name", "v") or {{ println(`badhdr ERR ${{e}}`); None }})
    let mut badv = HttpRequest::get("{base}/custom")
    report("badval ok", badv.set_header("X-Test", "a\nb") or {{ println(`badval ERR ${{e}}`); None }})
    let mut hosth = HttpRequest::get("{base}/custom")
    report("host ok", hosth.set_header("Host", "evil") or {{ println(`host ERR ${{e}}`); None }})
    let mut neg = HttpRequest::get("{base}/custom")
    report("neg ok", neg.set_timeout_ms(-1) or {{ println(`neg ERR ${{e}}`); None }})
    let mut many = HttpRequest::get("{base}/custom")
    report("redir ok", many.set_follow_redirects(11) or {{ println(`redir ERR ${{e}}`); None }})
    let mut slow = HttpRequest::get("{base}/slow")
    slow.set_timeout_ms(100) or {{ let _ = e }}
    let rr: HttpResponse? = slow.send() or {{ println("timeout ERR " + e); let n: HttpResponse? = None; n }}
    show("timeout", rr)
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
        r#"fn report<T>(ok_msg: str, r: T?) {
    if r.is_some() { println(ok_msg) }
}

async fn main(): () raise str {
    let port = args()[0].to_i32().unwrap_or(0)
    let c = core::net::AsyncTcpStream::connect("127.0.0.1", port).await
    let mut s = c
    let msg = "ping\n".to_bytes()
    let sr = s.send(&msg[..]).await
    sr
    let cr = s.recv(64).await
    let got = cr
    let mut cs: Vec<char> = Vec::new()
    let mut i: i64 = 0
    while i < (got.len() as i64) {
        cs.push(got[i as usize] as char)
        i = i + 1
    }
    println("reply:" + str::from_chars(cs))
    report("early-ok", s.close() or { let _ = e; println("early-err"); None })
    let q = s.quiesce().await
    q
    let _chk1: ()? = s.quiesce().await or { let _ = e; println("quiesce-twice-err"); None }
    report("quiesce-idempotent", _chk1)
    let cl = s.close()
    cl
    let cl2 = s.close()
    cl2
    println("closed-idempotent")
    println(s.is_closed())
    let _chk2: ()? = s.quiesce().await or { let _ = e; println("after-close-err"); None }
    report("after-close-ok", _chk2)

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
        r#"async fn worker(tag: str): str {
    let port = args()[0].to_i32().unwrap_or(0)
    let c = core::net::AsyncTcpStream::connect("127.0.0.1", port).await or { let _ = e; return "" }
    let mut s = c
    defer s.close()
    let msg = tag.to_bytes()
    let sr: () = s.send(&msg[..]).await or { let _ = e; return "" }
    sr
    let rr: Vec<u8> = s.recv(32).await or { let _ = e; return "" }
    let got = rr
    let mut cs: Vec<char> = Vec::new()
    let mut i: i64 = 0
    while i < (got.len() as i64) {
        cs.push(got[i as usize] as char)
        i = i + 1
    }
    str::from_chars(cs)
}
async fn main(): () raise str {
    let port = args()[0].to_i32().unwrap_or(0)
    task_group {
        let h1 = spawn worker("one").await
        let h2 = spawn worker("two").await
        let v1: str = h1.await
        let v2: str = h2.await
        let r1 = v1
        let r2 = v2
        println(r1)
        println(r2)
    }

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
        r#"fn check<T>(r: T?) {
    if r.is_some() { println("unexpected") }
}

async fn main(): () raise str {
    let port = args()[0].to_i32().unwrap_or(0)
    let c: core::net::AsyncTcpStream? = core::net::AsyncTcpStream::connect("127.0.0.1", port).await or { if e.len() > 0 {
                println("refused")
            } else {
                println("empty-err")
            }; let n: core::net::AsyncTcpStream? = None; n }
    check(c)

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
        r#"fn is_err<T>(r: T?): bool { r.is_none() }

async fn recv_opt(s: &mut core::net::AsyncTcpStream): Vec<u8>? {
    s.recv(64).await or { let _ = e; let n: Vec<u8>? = None; n }
}
async fn recvTimeout(): i64 raise str {
    let port = args()[0].to_i32().unwrap_or(0)
    let c = core::net::AsyncTcpStream::connect("127.0.0.1", port).await
    let mut s = c
    let r: Vec<u8>? = with_timeout(deadline_in(40), recv_opt(&mut s)).await or { let _ = e; let n: Vec<u8>? = None; n }
    let timed_out = is_err(r)
    let n = pending_timers()
    let q = s.quiesce().await
    q
    let cl = s.close()
    cl
    if timed_out && n == 0 {
        1
    } else {
        0
    }
}
async fn recv_timeout_opt(): i64 {
    recvTimeout().await or { println(e); -1i64 }
}
fn main() {
    task_group {
        let h = spawn recv_timeout_opt().await
        println(h.await)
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
        r#"fn is_err<T>(r: T?): bool { r.is_none() }

fn clientOnce(port: i32): i64 raise str {
    let c = core::net::TcpStream::connect("127.0.0.1", port)
    let mut s = c
    let msg = "z".to_bytes()
    let sr = s.send(&msg[..])
    sr
    let cl = s.close()
    cl
    1
}

fn startClient(port: i32): JoinHandle<i64> {
    spawn_thread { clientOnce(port) or { let _ = e; -1i64 } }
}

async fn accept_opt(l: &mut core::net::AsyncTcpListener): core::net::AsyncTcpStream? {
    l.accept().await or { let _ = e; let n: core::net::AsyncTcpStream? = None; n }
}
async fn main(): () raise str {
    let bad: core::net::AsyncTcpListener? = core::net::AsyncTcpListener::bind("127.0.0.1", 70000).await or { let _ = e; let n: core::net::AsyncTcpListener? = None; n }
    let bad_ok = is_err(bad)
    println(bad_ok)

    let b = core::net::AsyncTcpListener::bind("127.0.0.1", 0).await
    let mut listener = b
    defer listener.close()
    let lp = listener.local_port()
    let port = lp

    let r: core::net::AsyncTcpStream? = with_timeout(deadline_in(40), accept_opt(&mut listener)).await or { let _ = e; let n: core::net::AsyncTcpStream? = None; n }
    let timed_out = is_err(r)
    println(timed_out)
    println(pending_timers())
    println(listener.is_closed())

    let h = startClient(port)
    let a = listener.accept().await
    let mut s = a
    defer s.close()
    let rr = s.recv(16).await
    let got = rr
    println(got.len() as i64)
    let q = s.quiesce().await
    q
    let cl = s.close()
    cl
    let res = h.await
    let n = res
    println(n)

    let cl2 = listener.close()
    cl2
    let cl3 = listener.close()
    cl3
    println(listener.is_closed())
    let lp2: i32? = listener.local_port() or { let _ = e; let n: i32? = None; n }
    let lp2_err = is_err(lp2)
    println(lp2_err)
    let a2: core::net::AsyncTcpStream? = listener.accept().await or { let _ = e; let n: core::net::AsyncTcpStream? = None; n }
    let a2_err = is_err(a2)
    println(a2_err)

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

fn is_err<T>(r: T?): bool { r.is_none() }

fn show(label: str, r: HttpResponse?) {
    match r {
        Some(res) => {
            println(`${label} ${res.status} ${res.header("x-test").unwrap_or("none")} ${res.text()}`)
        }
        None => {},
    }
}

async fn get_opt(url: str): HttpResponse? {
    get(url).await or { let _ = e; let n: HttpResponse? = None; n }
}

async fn main(): () raise str {
    let base = "http://127.0.0.1:" + args()[0]
    let r_hello: HttpResponse? = get(base + "/hello").await or { println("hello ERR " + e); let n: HttpResponse? = None; n }
    show("hello", r_hello)
    let r_chunked: HttpResponse? = get(base + "/chunked").await or { println("chunked ERR " + e); let n: HttpResponse? = None; n }
    show("chunked", r_chunked)
    let r_close: HttpResponse? = get(base + "/close").await or { println("close ERR " + e); let n: HttpResponse? = None; n }
    show("close", r_close)
    let r_post: HttpResponse? = post(base + "/echo", "text/plain", "abc").await or { println("post ERR " + e); let n: HttpResponse? = None; n }
    show("post", r_post)
    let bb = "xyz".to_bytes()
    let r_postb: HttpResponse? = post_bytes(base + "/echo", "application/octet-stream", &bb[..]).await or { println("postb ERR " + e); let n: HttpResponse? = None; n }
    show("postb", r_postb)
    let hs: Vec<(str, str)> = Vec::new()
    let empty: Vec<u8> = Vec::new()
    let r_redirect: HttpResponse? = request("GET", base + "/redirect", &hs, "", &empty[..], false, 3).await or { println("redirect ERR " + e); let n: HttpResponse? = None; n }
    show("redirect", r_redirect)
    let r_loop: HttpResponse? = request("GET", base + "/loop", &hs, "", &empty[..], false, 2).await or { println("loop ERR " + e); let n: HttpResponse? = None; n }
    show("loop", r_loop)
    let r_noloc: HttpResponse? = request("GET", base + "/noloc", &hs, "", &empty[..], false, 2).await or { println("noloc ERR " + e); let n: HttpResponse? = None; n }
    show("noloc", r_noloc)
    let pbody = "abc".to_bytes()
    let r_303: HttpResponse? = request("POST", base + "/r303", &hs, "text/plain", &pbody[..], true, 1).await or { println("r303 ERR " + e); let n: HttpResponse? = None; n }
    show("r303", r_303)
    let r_307: HttpResponse? = request("POST", base + "/r307", &hs, "text/plain", &pbody[..], true, 1).await or { println("r307 ERR " + e); let n: HttpResponse? = None; n }
    show("r307", r_307)

    let t0 = monotonic_ms()
    let tr: HttpResponse? = with_timeout(deadline_in(40), get_opt(base + "/slow")).await or { let _ = e; let n: HttpResponse? = None; n }
    let timed_out = is_err(tr)
    let dt = monotonic_ms() - t0
    println(`timeout ${timed_out} ${dt < 1000} ${pending_timers()}`)

    let t1 = monotonic_ms()
    let tr2: HttpResponse? = with_timeout(deadline_in(40), get_opt(base + "/slowbody")).await or { let _ = e; let n: HttpResponse? = None; n }
    let timed_out2 = is_err(tr2)
    let dt2 = monotonic_ms() - t1
    println(`timeout_body ${timed_out2} ${dt2 < 1000} ${pending_timers()}`)

    let r_after: HttpResponse? = get(base + "/hello").await or { println("after ERR " + e); let n: HttpResponse? = None; n }
    show("after", r_after)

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
