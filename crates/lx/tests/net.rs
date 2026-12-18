// 同步网络首批集成测试：core::net::TcpStream + core::http + 入口 Result/async main。
// 全部走真实 `lx run`，测试用本地 std::net 监听器（随机端口，不依赖外网）。
#![allow(non_snake_case)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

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
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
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
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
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
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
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

fn http_server(port_slot: Arc<AtomicBool>) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let h = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut handled = 0;
        while handled < 4 && Instant::now() < deadline {
            match listener.accept() {
                Ok((mut c, _)) => {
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
    let (port, server) = http_server(ok.clone());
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
    show("https", get("https://example.com/"))
    show("bad", get("ftp://x"))
}}
"#
    );
    let (out, err, rc) = run_script("http_client.lx", &script, &[]);
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "hello 200 AbC hello world\n\
         chunked 200 none Hello world\n\
         close 404 none no length\n\
         post 200 none POST:abc\n\
         https ERR TLS 未支持\n\
         bad ERR HTTP: 仅支持 http:// URL\n"
    );
    assert!(ok.load(Ordering::SeqCst));
}

#[test]
fn async_main_fetches_via_spawn_blocking() {
    // 单请求服务器：复用 http_server 但只要求一个连接时直接用其四请求循环会阻塞到 deadline；
    // 这里定制一个只处理 /hello 的监听器。
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((mut c, _)) => {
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

/// `tests/core/net.lx`：离线确定性错误路径（端口校验）。
#[test]
fn core_net_offline_errors() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/core/net.lx");
    let (out, err, rc) = lx(&["run", entry.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "connect: 端口必须在 1..65535\nconnect: 端口必须在 1..65535\n"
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
        "TLS 未支持\nHTTP: 仅支持 http:// URL\nHTTP: URL 端口必须在 1..65535\nHTTP: URL 缺少主机\nTLS 未支持\n"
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
